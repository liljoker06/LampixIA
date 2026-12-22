//! Testing a model on this computer: what it can really do here, in plain words.
//!
//! A model's page says what it should do; whether it writes fast enough on this machine, or can
//! change a file without breaking it in this quantization, only trying tells. The test takes a
//! minute or two (see `exercises.rs`), its result is kept with the settings it ran with, and the
//! interface shows it wherever the model is chosen.

mod exercises;

use std::{fs, path::Path, sync::PoisonError, time::Duration};

use anyhow::{Context, anyhow, bail};
use djinio_core::{Cancel, ModelRef, Progress, now_ms};
use djinio_hardware::Device;
use djinio_i18n::{pick, tr};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use exercises::{Exercise, Measures, Miss};

use crate::{
    commands, compact,
    error::CmdResult,
    knowledge::KnowledgeState,
    models,
    state::AppState,
    tasks::{TaskKind, TaskState},
};

/// Below this many tokens a second, nobody waits for the end of an answer.
const TOO_SLOW: f32 = 3.0;
const CANCEL_CHECK: Duration = Duration::from_millis(150);

/// What to test.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Candidate {
    /// An installed model, loaded for the test with these settings unless it already is.
    Library { model_id: String, device: Device, context: u32 },
    /// A model that a server already offers (Ollama, LM Studio…).
    Served { model: ModelRef },
}

impl Candidate {
    /// The interface writes it the same way (`lib/trials.ts`).
    fn subject(&self) -> String {
        match self {
            Self::Library { model_id, .. } => format!("trial:{}:{model_id}", models::DJINIO_ENDPOINT),
            Self::Served { model } => format!("trial:{}:{}", model.endpoint_id, model.model),
        }
    }
}

/// The last test of a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    /// As the model picker names it.
    pub model: ModelRef,
    /// In the library; `None` for a model of another server.
    #[serde(default)]
    pub model_id: Option<String>,
    pub tested_at: u64,
    /// What it ran on, when Djinio ran it.
    #[serde(default)]
    pub device: Option<Device>,
    #[serde(default)]
    pub context: Option<u32>,
    #[serde(flatten)]
    pub measures: Measures,
}

impl Trial {
    fn is_of(&self, model: &ModelRef, model_id: Option<&str>) -> bool {
        match (self.model_id.as_deref(), model_id) {
            (Some(mine), Some(id)) => mine == id,
            (None, None) => self.model == *model,
            _ => false,
        }
    }
}

/// What to expect of the model on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// It works on files reliably.
    Works,
    /// It managed some of it: worth watching.
    Helps,
    /// Good for a conversation, not for files.
    Talks,
    TooSlow,
    /// It doesn't even answer properly.
    Fails,
}

/// Computed when read, not kept: a better rule applies to the tests already done.
fn verdict(measures: &Measures) -> Verdict {
    let passed = |exercise| measures.scores.iter().any(|score| score.exercise == exercise && score.miss.is_none());
    let on_files = [Exercise::Read, Exercise::Edit, Exercise::Find].into_iter().filter(|&e| passed(e)).count();
    if measures.pace.is_some_and(|pace| pace < TOO_SLOW) {
        return Verdict::TooSlow;
    }
    match on_files {
        3 => Verdict::Works,
        1 | 2 => Verdict::Helps,
        _ if passed(Exercise::Talk) => Verdict::Talks,
        _ => match measures.scores.iter().find(|score| score.exercise == Exercise::Talk).and_then(|score| score.miss) {
            Some(Miss::TooSlow) => Verdict::TooSlow,
            _ => Verdict::Fails,
        },
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialView {
    #[serde(flatten)]
    trial: Trial,
    verdict: Verdict,
}

// ---------------------------------------------------------------- kept results

/// One writer at a time: a test may end while a model is deleted.
static FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The tests done. A file that can't be read is the same as none: testing again is quick.
fn load(data_dir: &Path) -> Vec<Trial> {
    fs::read_to_string(data_dir.join("trials.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn update(data_dir: &Path, change: impl FnOnce(&mut Vec<Trial>)) -> anyhow::Result<()> {
    let _writing = FILE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut trials = load(data_dir);
    change(&mut trials);
    let file = data_dir.join("trials.json");
    let draft = data_dir.join("trials.json.tmp");
    fs::create_dir_all(data_dir)
        .and_then(|()| fs::write(&draft, serde_json::to_vec_pretty(&trials)?))
        .and_then(|()| fs::rename(&draft, &file))
        .context(pick(
            "Couldn't keep the result of the test",
            "Impossible de garder le résultat du test",
            "No se pudo guardar el resultado de la prueba",
        ))
}

fn keep(data_dir: &Path, trial: Trial) -> anyhow::Result<()> {
    update(data_dir, |trials| {
        trials.retain(|old| !old.is_of(&trial.model, trial.model_id.as_deref()));
        trials.push(trial);
    })
}

/// A deleted model leaves no result behind: another one may take its name.
pub fn forget(data_dir: &Path, gone: impl Fn(&Trial) -> bool) {
    if load(data_dir).iter().any(&gone)
        && let Err(error) = update(data_dir, |trials| trials.retain(|trial| !gone(trial)))
    {
        eprintln!("djinio: {error:#}");
    }
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub fn trials_list(state: State<'_, AppState>) -> Vec<TrialView> {
    load(&state.data_dir).into_iter().map(|trial| TrialView { verdict: verdict(&trial.measures), trial }).collect()
}

/// Tests a model in the background and returns the task. The model stays loaded afterwards: the
/// user most likely wants to use it.
#[tauri::command]
pub async fn trial_start(app: AppHandle, state: State<'_, AppState>, candidate: Candidate) -> CmdResult<String> {
    refuse_while_testing(&state)?;
    let (name, endpoint_id) = match &candidate {
        Candidate::Library { model_id, .. } => (models::library_name(&state, model_id)?, models::DJINIO_ENDPOINT),
        Candidate::Served { model } => {
            // Known now, or the user hears of it at once.
            commands::find_endpoint(&state, &model.endpoint_id)?;
            (model.model.clone(), model.endpoint_id.as_str())
        }
    };
    if models::is_answering(&state, endpoint_id) {
        return Err(anyhow!(pick(
            "An answer is in progress: wait for its end, or stop it, then test the model.",
            "Une réponse est en cours : attendez sa fin, ou arrêtez-la, puis testez le modèle.",
            "Hay una respuesta en curso: espera a que termine, o detenla, y luego prueba el modelo.",
        ))
        .into());
    }
    let of_name = models::of(&name);
    let title = tr!("Testing {name}", "Test {of_name}", "Prueba de {name}");
    let subject = candidate.subject();
    let task = state.tasks.spawn(&app.clone(), TaskKind::ModelTrial, title, subject, move |progress, cancel| async move {
        let step = |text: String| progress(Progress::step(text));
        tokio::select! {
            result = test(&app, candidate, &step) => result,
            () = cancelled(&cancel) => bail!("cancelled"),
        }
    })?;
    Ok(task)
}

/// One test at a time, and nothing else loaded meanwhile: they would measure each other.
pub fn refuse_while_testing(state: &AppState) -> anyhow::Result<()> {
    if state.tasks.list().iter().any(|task| task.kind == TaskKind::ModelTrial && task.state == TaskState::Running) {
        bail!(pick(
            "A model is being tested: wait for the end of the test, or cancel it.",
            "Un modèle est en cours de test : attendez la fin du test, ou annulez-le.",
            "Se está probando un modelo: espera a que termine la prueba, o cancélala.",
        ));
    }
    Ok(())
}

async fn cancelled(cancel: &Cancel) {
    while !cancel.is_cancelled() {
        tokio::time::sleep(CANCEL_CHECK).await;
    }
}

async fn test(app: &AppHandle, candidate: Candidate, step: &(impl Fn(String) + Sync)) -> anyhow::Result<()> {
    let state = app.state::<AppState>();
    let (model, model_id, device, context) = match candidate {
        Candidate::Served { model } => (model, None, None, None),
        Candidate::Library { model_id, device, context } => {
            step(tr!("Loading the model…", "Chargement du modèle…", "Cargando el modelo…"));
            let info = models::load_for_test(&state, &model_id, device, context).await?;
            let model = ModelRef { endpoint_id: models::DJINIO_ENDPOINT.into(), model: info.alias };
            (model, Some(model_id), Some(info.device), Some(info.context))
        }
    };
    let endpoint = commands::find_endpoint(&state, &model.endpoint_id)?;
    let knowledge = app.state::<KnowledgeState>();
    let lab = exercises::Lab {
        http: &state.http,
        endpoint: &endpoint,
        model: &model.model,
        window: compact::window(&state, &endpoint, &model.model, 0).await,
        web: &state.web,
        knowledge: &knowledge.data,
    };
    let measures = exercises::run(&lab, step).await?;
    if measures.scores.iter().any(|score| score.miss == Some(Miss::NoTools)) {
        state.forget_tools(&endpoint.id, &model.model);
    }
    keep(&state.data_dir, Trial { model, model_id, tested_at: now_ms(), device, context, measures })
}

#[cfg(test)]
mod tests {
    use super::{exercises::Score, *};

    fn measures(pace: f32, misses: [Option<Miss>; 5]) -> Measures {
        let exercises = [Exercise::Talk, Exercise::Read, Exercise::Edit, Exercise::Find, Exercise::Restraint];
        let scores = exercises.into_iter().zip(misses).map(|(exercise, miss)| Score { exercise, miss }).collect();
        Measures { pace: Some(pace), wait_ms: Some(800), scores }
    }

    #[test]
    fn the_verdict_says_what_to_expect() {
        let wrong = Some(Miss::Wrong);
        let refused = Some(Miss::NoTools);
        assert_eq!(verdict(&measures(40.0, [None; 5])), Verdict::Works);
        // Using a tool too many is no reason to leave a model that works.
        assert_eq!(verdict(&measures(40.0, [None, None, None, None, Some(Miss::NeedlessCall)])), Verdict::Works);
        assert_eq!(verdict(&measures(40.0, [None, None, None, wrong, None])), Verdict::Helps);
        assert_eq!(verdict(&measures(40.0, [None, refused, refused, refused, refused])), Verdict::Talks);
        assert_eq!(verdict(&measures(40.0, [wrong; 5])), Verdict::Fails);
        assert_eq!(verdict(&measures(1.2, [None; 5])), Verdict::TooSlow);
        assert_eq!(verdict(&Measures { pace: None, ..measures(0.0, [Some(Miss::TooSlow); 5]) }), Verdict::TooSlow);
        assert_eq!(verdict(&Measures::default()), Verdict::Fails);
    }

    #[test]
    fn keeps_the_last_test_of_each_model() {
        let dir = std::env::temp_dir().join(format!("djinio-trials-{}", djinio_core::new_id()));
        let trial = |id: Option<&str>, name: &str, pace| Trial {
            model: ModelRef { endpoint_id: if id.is_some() { "djinio" } else { "ollama" }.into(), model: name.into() },
            model_id: id.map(Into::into),
            tested_at: 1,
            device: None,
            context: None,
            measures: measures(pace, [None; 5]),
        };
        assert!(load(&dir).is_empty());
        keep(&dir, trial(Some("a"), "same:Q4", 10.0)).unwrap();
        keep(&dir, trial(Some("b"), "same:Q4", 20.0)).unwrap();
        keep(&dir, trial(None, "same:Q4", 30.0)).unwrap();
        keep(&dir, trial(Some("a"), "same:Q4", 40.0)).unwrap();
        let paces: Vec<_> = load(&dir).iter().map(|trial| trial.measures.pace.unwrap()).collect();
        assert_eq!(paces, [20.0, 30.0, 40.0]);

        forget(&dir, |trial| trial.model_id.as_deref() == Some("a"));
        assert_eq!(load(&dir).len(), 2);
        fs::write(dir.join("trials.json"), "not json").unwrap();
        assert!(load(&dir).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_ui_and_the_backend_write_things_the_same_way() {
        let json = r#"{ "kind": "library", "modelId": "a--b", "device": "auto", "context": 8192 }"#;
        let candidate: Candidate = serde_json::from_str(json).unwrap();
        assert_eq!(candidate.subject(), "trial:djinio:a--b");
        let json = r#"{ "kind": "served", "model": { "endpointId": "ollama", "model": "qwen3:8b" } }"#;
        assert_eq!(serde_json::from_str::<Candidate>(json).unwrap().subject(), "trial:ollama:qwen3:8b");

        let trial = Trial {
            model: ModelRef { endpoint_id: "djinio".into(), model: "m".into() },
            model_id: Some("a--b".into()),
            tested_at: 1,
            device: Some(Device::Auto),
            context: Some(8192),
            measures: measures(40.0, [None, None, Some(Miss::BadCall), None, None]),
        };
        let shown = serde_json::to_value(TrialView { verdict: verdict(&trial.measures), trial }).unwrap();
        assert_eq!(shown["verdict"], "helps");
        assert_eq!(shown["waitMs"], 800);
        assert_eq!(shown["scores"][2], serde_json::json!({ "exercise": "edit", "miss": "badCall" }));
    }
}
