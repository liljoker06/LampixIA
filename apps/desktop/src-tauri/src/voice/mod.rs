//! Voice dictation: what the user says becomes text in the message box. A Whisper model listens
//! on this computer, run by whisper.cpp: the sound goes nowhere else and is never written down.
//! The engine stays a few minutes in memory after it was used.

mod session;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow};
use djinio_core::{Progress, RuntimeId};
use djinio_hardware::{Hardware, Vendor};
use djinio_i18n::{pick, tr};
use djinio_llama::{BuildVariant, InstalledBuild, LocalModel, Scribe, VOICE_MODELS, VoiceModel, VoiceServer, VoiceSetup};
use djinio_voice::{Microphone, MicrophoneInfo};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::{
    error::CmdResult,
    models::{self, HOMEBREW_WHISPER},
    state::AppState,
    storage,
    tasks::TaskKind,
};
use session::{Ears, Order, Said};

const VOICE_EVENT: &str = "djinio:voice";
/// How long the engine stays in memory once nobody dictates.
const KEEP: Duration = Duration::from_secs(5 * 60);
/// What the engine takes on the graphics card, besides the model itself.
const GPU_EXTRA: u64 = 750 << 20;
/// More threads than this hardly help.
const THREADS: usize = 8;
/// What Whisper is told of the text before: the end of it is enough.
const BEFORE: usize = 250;
const WORDS: usize = 400;

// ---------------------------------------------------------------- settings

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceSettings {
    /// The id of the chosen Whisper model. `None`: the best one installed.
    model: Option<String>,
    /// "app" for the language of the interface, "auto" to let Whisper find out, or a code: "fr".
    language: String,
    /// `None`: the system's default one.
    microphone: Option<String>,
    /// Names and words to expect: the model spells them right.
    words: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self { model: None, language: "app".into(), microphone: None, words: String::new() }
    }
}

impl VoiceSettings {
    /// What to tell Whisper: `None` when it has to find out.
    fn language(&self) -> Option<String> {
        match self.language.as_str() {
            "auto" => None,
            "app" => Some(djinio_i18n::lang().code().to_owned()),
            code => Some(code.to_owned()),
        }
    }

    fn tidy(mut self) -> anyhow::Result<Self> {
        let known = |code: &str| (2..=4).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase());
        anyhow::ensure!(known(&self.language), "unknown language: {}", self.language);
        self.model = self.model.filter(|id| VoiceModel::get(id).is_some());
        self.words = self.words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(WORDS).collect();
        Ok(self)
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("voice.json")
}

fn load(data_dir: &Path) -> VoiceSettings {
    fs::read_to_string(file(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save(data_dir: &Path, settings: &VoiceSettings) -> anyhow::Result<()> {
    let text = serde_json::to_string_pretty(settings)?;
    fs::create_dir_all(data_dir).and_then(|()| fs::write(file(data_dir), text)).with_context(|| {
        tr!(
            "Couldn't save the dictation settings",
            "Impossible d'enregistrer les réglages de la dictée",
            "No se pudieron guardar los ajustes del dictado",
        )
    })
}

// ---------------------------------------------------------------- what is there

/// The dictation under way, and the engine.
#[derive(Default)]
pub struct Voice {
    session: Mutex<Option<Session>>,
    server: tokio::sync::Mutex<Option<Kept>>,
}

struct Session {
    id: String,
    orders: UnboundedSender<Order>,
}

struct Kept {
    server: VoiceServer,
    model: PathBuf,
    used: Instant,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Voice {
    fn session(&self) -> MutexGuard<'_, Option<Session>> {
        lock(&self.session)
    }

    fn order(&self, order: Order) {
        if let Some(session) = self.session().as_ref() {
            let _ = session.orders.send(order);
        }
    }

    /// The app is closing: nothing outlives it.
    pub fn end(&self) {
        self.order(Order::Cancel);
        drop(self.server.blocking_lock().take());
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    /// Why it can't work on this computer.
    unsupported: Option<String>,
    engine_installed: bool,
    /// The engine there is does without the graphics card.
    on_cpu: bool,
    /// The builds of the engine to choose from: none on a Mac, where Homebrew installs it.
    variants: Vec<EngineOffer>,
    models: Vec<Offer>,
    /// The id of the model that suits this machine.
    recommended: &'static str,
    /// The id of the model that listens, once one is installed.
    model: Option<&'static str>,
    /// Everything is there.
    ready: bool,
    settings: VoiceSettings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    id: &'static str,
    name: &'static str,
    size: u64,
    installed: bool,
}

#[derive(Serialize)]
pub struct EngineOffer {
    #[serde(flatten)]
    build: BuildVariant,
    /// The id of the model that goes with it here.
    model: &'static str,
}

/// The model that listens: the chosen one, or else the most accurate of those installed.
fn chosen<'a>(settings: &VoiceSettings, installed: &'a [LocalModel]) -> Option<(&'static VoiceModel, &'a LocalModel)> {
    let wanted = settings.model.as_deref().and_then(VoiceModel::get);
    let by_accuracy = VOICE_MODELS.iter().rev();
    wanted.into_iter().chain(by_accuracy).find_map(|model| Some((model, model.find(installed)?)))
}

/// The model that follows the voice without lagging behind on this machine.
fn recommended(hw: &Hardware, backend: &str) -> &'static str {
    let room = hw.main_gpu().is_some_and(|gpu| gpu.memory_total >= 4 << 30);
    match backend {
        "cuda" if room => "large-v3-turbo",
        "metal" if hw.main_gpu().is_some_and(|gpu| gpu.vendor == Vendor::Apple) => "large-v3-turbo",
        _ if hw.cpu.cores < 6 || (hw.arch == "x86_64" && !hw.cpu.avx2) => "base",
        _ => "small",
    }
}

async fn status(state: &AppState) -> anyhow::Result<VoiceStatus> {
    let hardware = state.hardware(false).await?;
    let build = state.whisper.installed();
    let builds = state.whisper.variants(&hardware).map(|builds| builds.variants);
    let (unsupported, variants) = if HOMEBREW_WHISPER {
        let hint = if build.is_some() { None } else { state.engines.status(RuntimeId::WhisperCpp).await.install_hint };
        (hint, Vec::new())
    } else {
        match builds {
            Ok(builds) => {
                let offer = |build: BuildVariant| EngineOffer { model: recommended(&hardware, &build.backend), build };
                (None, builds.into_iter().map(offer).collect())
            }
            Err(error) => (Some(error.to_string()), Vec::new()),
        }
    };
    let backend = match &build {
        Some(build) => build.backend.clone(),
        None if HOMEBREW_WHISPER => "metal".into(),
        None => variants.iter().find(|v| v.build.recommended).map(|v| v.build.backend.clone()).unwrap_or_default(),
    };
    let installed = state.library.list()?;
    let settings = load(&state.data_dir);
    let model = chosen(&settings, &installed).map(|(model, _)| model.id);
    Ok(VoiceStatus {
        unsupported,
        engine_installed: build.is_some(),
        on_cpu: build.as_ref().is_some_and(|build| build.backend == "cpu"),
        recommended: recommended(&hardware, &backend),
        variants,
        models: VOICE_MODELS
            .iter()
            .map(|model| Offer {
                id: model.id,
                name: model.name,
                size: model.size(),
                installed: model.find(&installed).is_some(),
            })
            .collect(),
        ready: build.is_some() && model.is_some(),
        model,
        settings,
    })
}

#[tauri::command]
pub async fn voice_status(state: State<'_, AppState>) -> CmdResult<VoiceStatus> {
    Ok(status(&state).await?)
}

#[tauri::command]
pub fn voice_set_settings(state: State<'_, AppState>, settings: VoiceSettings) -> CmdResult<VoiceSettings> {
    let settings = settings.tidy()?;
    save(&state.data_dir, &settings)?;
    Ok(settings)
}

#[tauri::command]
pub async fn voice_microphones() -> CmdResult<Vec<MicrophoneInfo>> {
    Ok(tauri::async_runtime::spawn_blocking(djinio_voice::microphones).await?)
}

/// Downloads the engine (`variant` of it) unless it is there, then the model, and gets them
/// ready. It becomes the model that listens.
#[tauri::command]
pub async fn voice_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    model: String,
    variant: Option<String>,
) -> CmdResult<String> {
    let model = VoiceModel::get(&model).ok_or_else(|| anyhow!("unknown model: {model}"))?;
    let hardware = state.hardware(false).await?;
    models::ensure_idle(&state, RuntimeId::WhisperCpp)?;
    storage::refuse_while_moving(&state)?;
    let title = tr!("Installing voice dictation", "Installation de la dictée vocale", "Instalación del dictado por voz");
    // The same form as for the other models: nothing moves or deletes them in the meantime.
    let subject = format!("model:djinio:{}:{}", model.file.repo, model.label);
    let handle = app.clone();
    let task = state.tasks.spawn(&app, TaskKind::ModelInstall, title, subject, move |progress, cancel| async move {
        let state = handle.state::<AppState>();
        if state.whisper.installed().is_none() {
            if HOMEBREW_WHISPER {
                state.engines.install(RuntimeId::WhisperCpp, &*progress, &cancel).await?;
            } else {
                state.whisper.install(variant.as_deref(), &hardware, &*progress, &cancel).await?;
            }
        }
        let token = state.hf_token().await;
        state.library.install_voice(&state.http, model, token.as_deref(), &*progress, &cancel).await?;
        let settings = VoiceSettings { model: Some(model.id.into()), ..load(&state.data_dir) };
        save(&state.data_dir, &settings)?;
        progress(Progress::step(pick(
            "Getting it ready: up to a minute, this one time…",
            "Préparation : jusqu'à une minute, cette seule fois…",
            "Preparación: hasta un minuto, solo esta vez…",
        )));
        let scribe = engine(&state).await?;
        scribe.warm_up().await?;
        rest_later(&handle).await;
        Ok(())
    })?;
    Ok(task)
}

// ---------------------------------------------------------------- the engine

/// What is there to listen with: the engine, and the model.
fn installed(state: &AppState) -> anyhow::Result<(InstalledBuild, LocalModel)> {
    let missing = || {
        anyhow!(pick(
            "Voice dictation isn't installed yet (Settings → Voice dictation).",
            "La dictée vocale n'est pas encore installée (Paramètres → Dictée vocale).",
            "El dictado por voz aún no está instalado (Ajustes → Dictado por voz).",
        ))
    };
    let build = state.whisper.installed().ok_or_else(missing)?;
    let models = state.library.list()?;
    let (_, model) = chosen(&load(&state.data_dir), &models).ok_or_else(missing)?;
    Ok((build, model.clone()))
}

/// What listens, ready to be asked: started now unless it is in memory already.
async fn engine(state: &AppState) -> anyhow::Result<Scribe> {
    let (build, model) = installed(state)?;
    let mut kept = state.voice.server.lock().await;
    if let Some(running) = kept.as_mut().filter(|running| running.model == model.path)
        && running.server.is_alive()
    {
        running.used = Instant::now();
        return Ok(running.server.scribe());
    }
    put_away(&mut kept).await;
    let server = start(state, &build, &model).await?;
    let scribe = server.scribe();
    *kept = Some(Kept { server, model: model.path, used: Instant::now() });
    Ok(scribe)
}

async fn start(state: &AppState, build: &InstalledBuild, model: &LocalModel) -> anyhow::Result<VoiceServer> {
    let on_nvidia = build.backend == "cuda";
    // A model at work may have taken all of the card: measured now.
    let hardware = state.hardware(on_nvidia).await?;
    let free = hardware.main_gpu().and_then(|gpu| gpu.memory_free);
    let on_gpu = !on_nvidia || free.is_none_or(|free| free >= model.size + GPU_EXTRA);
    let threads = hardware.cpu.cores.clamp(1, THREADS);
    let mut setup = VoiceSetup { model: model.path.clone(), on_gpu, threads };
    let log = models::logs_folder(state)?.join("whisper-server.log");
    match VoiceServer::start(build, setup.clone(), &log).await {
        // Slower on the processor is better than nothing.
        Err(error @ djinio_llama::Error::ServerExited { .. }) if on_gpu && build.backend != "cpu" => {
            eprintln!("djinio: the voice engine did not start on the graphics card: {error}");
            setup.on_gpu = false;
            Ok(VoiceServer::start(build, setup, &log).await?)
        }
        result => Ok(result?),
    }
}

async fn put_away(kept: &mut Option<Kept>) {
    if let Some(old) = kept.take()
        && let Err(error) = old.server.stop().await
    {
        eprintln!("djinio: the voice engine did not stop cleanly: {error:#}");
    }
}

/// Frees the memory of the engine, unless someone is dictating.
pub async fn make_room(state: &AppState) {
    if state.voice.session().is_none() {
        put_away(&mut *state.voice.server.lock().await).await;
    }
}

/// Ends the dictation and the engine: their files are about to move or go.
pub async fn stop(state: &AppState) {
    state.voice.order(Order::Cancel);
    put_away(&mut *state.voice.server.lock().await).await;
}

/// The engine leaves the memory once it has not been used for [`KEEP`].
async fn rest_later(app: &AppHandle) {
    if let Some(kept) = app.state::<AppState>().voice.server.lock().await.as_mut() {
        kept.used = Instant::now();
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(KEEP).await;
        let state = app.state::<AppState>();
        if state.voice.session().is_some() {
            return;
        }
        let mut kept = state.voice.server.lock().await;
        if kept.as_ref().is_some_and(|kept| kept.used.elapsed() >= KEEP) {
            put_away(&mut kept).await;
        }
    });
}

// ---------------------------------------------------------------- dictating

#[derive(Clone, Serialize)]
struct VoiceEvent {
    session: String,
    #[serde(flatten)]
    said: Said,
}

/// Opens the microphone and writes what is said, told through `djinio:voice` events that carry
/// `session`. `before`: the text it will follow.
#[tauri::command]
pub async fn voice_start(app: AppHandle, state: State<'_, AppState>, session: String, before: String) -> CmdResult<()> {
    storage::refuse_while_moving(&state)?;
    // Known before the microphone opens.
    installed(&state)?;
    let settings = load(&state.data_dir);
    // One at a time: the last one asked for is the one that is wanted.
    state.voice.order(Order::Cancel);
    let id = settings.microphone.clone();
    let opened = tauri::async_runtime::spawn_blocking(move || Microphone::open(id.as_deref())).await?;
    let (microphone, sounds) = opened?;
    let (orders, ordered) = unbounded_channel();
    *state.voice.session() = Some(Session { id: session.clone(), orders });

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        let language = settings.language();
        // The last one heard, when Whisper has to find out.
        let heard = Arc::new(Mutex::new(language.clone()));
        let text_before = before.clone();
        let engine = async {
            let scribe = engine(&state).await?;
            Ok(move |job: djinio_voice::Job| {
                let (scribe, language, heard) = (scribe.clone(), language.clone(), heard.clone());
                let example = example(lock(&heard).as_deref());
                let hint = hint(example, &settings.words, &text_before, &job.after);
                async move {
                    let written = scribe.write(&job.audio, language.as_deref(), &hint).await?;
                    if written.language.is_some() {
                        *lock(&heard) = written.language;
                    }
                    Ok(written.text)
                }
            })
        };
        let tell = |said: Said| {
            // Gone before the interface hears of it: it may start another one at once.
            if matches!(said, Said::Over { .. }) {
                state.voice.session().take_if(|current| current.id == session);
            }
            if let Err(error) = handle.emit(VOICE_EVENT, VoiceEvent { session: session.clone(), said }) {
                eprintln!("djinio: voice event not delivered: {error}");
            }
        };
        let ears = Ears { microphone: Some(microphone), sounds, orders: ordered };
        session::follow(ears, &before, engine, tell).await;
        rest_later(&handle).await;
    });
    Ok(())
}

/// Closes the microphone and writes the last words.
#[tauri::command]
pub fn voice_stop(state: State<'_, AppState>) {
    state.voice.order(Order::Finish);
}

/// Closes the microphone at once.
#[tauri::command]
pub fn voice_cancel(state: State<'_, AppState>) {
    state.voice.order(Order::Cancel);
}

/// A model that hears someone read or think aloud may write without any capital or comma: it
/// writes the way the text before is written, so it gets one with everything in it. One in another
/// language than the speech does more harm than good. `language`: its code, or its name as Whisper
/// tells it.
fn example(language: Option<&str>) -> &'static str {
    match language.unwrap_or_default() {
        "en" | "english" => "Hello, how are you? Very well, thank you. Here is what I would like: a clear text, with sentences and punctuation.",
        "fr" | "french" => "Bonjour, comment allez-vous ? Très bien, merci. Voici ce que je voudrais : un texte clair, avec des phrases et de la ponctuation.",
        "es" | "spanish" => "Hola, ¿cómo está? Muy bien, gracias. Esto es lo que quiero: un texto claro, con frases y puntuación.",
        "de" | "german" => "Guten Tag, wie geht es Ihnen? Sehr gut, danke. Ich möchte Folgendes: einen klaren Text, mit Sätzen und Satzzeichen.",
        "it" | "italian" => "Buongiorno, come sta? Molto bene, grazie. Ecco che cosa vorrei: un testo chiaro, con frasi e punteggiatura.",
        "pt" | "portuguese" => "Bom dia, como vai? Muito bem, e você? Eis o que eu queria: um texto claro, com frases e pontuação.",
        "nl" | "dutch" => "Goedendag, hoe gaat het met u? Heel goed, dank u. Dit is wat ik wil: een duidelijke tekst, met zinnen en leestekens.",
        "pl" | "polish" => "Dzień dobry, co słychać? Bardzo dobrze, dziękuję. Oto, czego chcę: jasny tekst, ze zdaniami i interpunkcją.",
        "ru" | "russian" => "Здравствуйте, как дела? Очень хорошо, спасибо. Вот что мне нужно: ясный текст, с предложениями и знаками препинания.",
        "uk" | "ukrainian" => "Добрий день, як справи? Дуже добре, дякую. Ось що мені потрібно: зрозумілий текст, з реченнями та розділовими знаками.",
        "zh" | "chinese" => "您好，最近怎么样？很好，谢谢。我想要的是：一段清楚的文字，有完整的句子和标点。",
        "ja" | "japanese" => "こんにちは、お元気ですか？はい、元気です。お願いしたいのは、句読点のある、わかりやすい文章です。",
        _ => "",
    }
}

/// What Whisper should think was said just before: `example`, the words to expect, then the end of
/// the text it follows.
fn hint(example: &str, words: &str, before: &str, after: &str) -> String {
    let text = format!("{before} {after}").split_whitespace().collect::<Vec<_>>().join(" ");
    let skipped = text.chars().count().saturating_sub(BEFORE);
    let end: String = text.chars().skip(skipped).collect();
    let words = if words.is_empty() { String::new() } else { format!("{words}.") };
    [example, &words, &end].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use djinio_hardware::{Cpu, Gpu};

    use super::*;

    fn machine(cores: usize, gpu: Option<(Vendor, u64)>) -> Hardware {
        Hardware {
            os: "windows".into(),
            arch: "x86_64".into(),
            cpu: Cpu { name: "Test CPU".into(), cores, threads: 2 * cores, avx2: true, avx512: false },
            ram_total: 16 << 30,
            ram_available: 8 << 30,
            gpus: gpu
                .into_iter()
                .map(|(vendor, memory)| Gpu {
                    name: "Test GPU".into(),
                    vendor,
                    memory_total: memory << 30,
                    memory_free: None,
                    integrated: false,
                    unified: false,
                    driver: None,
                })
                .collect(),
        }
    }

    #[test]
    fn the_model_offered_follows_the_voice() {
        assert_eq!(recommended(&machine(8, Some((Vendor::Nvidia, 16))), "cuda"), "large-v3-turbo");
        assert_eq!(recommended(&machine(8, Some((Vendor::Nvidia, 2))), "cuda"), "small");
        assert_eq!(recommended(&machine(8, Some((Vendor::Amd, 16))), "cpu"), "small");
        assert_eq!(recommended(&machine(4, None), "cpu"), "base");
        assert_eq!(recommended(&machine(8, Some((Vendor::Apple, 16))), "metal"), "large-v3-turbo");
        for id in ["base", "small", "large-v3-turbo"] {
            assert!(VoiceModel::get(id).is_some());
        }
    }

    #[test]
    fn whisper_is_told_what_comes_before() {
        assert_eq!(hint("Oui.", "", "", ""), "Oui.");
        assert_eq!(hint("Oui.", "Djinio, Tauri", "", ""), "Oui. Djinio, Tauri.");
        assert_eq!(hint("Oui.", "", "Bonjour,\n\nvoici", "la suite."), "Oui. Bonjour, voici la suite.");
        assert_eq!(hint("Oui.", "Djinio", "Une phrase.", ""), "Oui. Djinio. Une phrase.");
        let long = hint("", "", &"é".repeat(3 * BEFORE), "fin");
        assert_eq!(long.chars().count(), BEFORE);
        assert!(long.ends_with("é fin"));
        assert!(example(Some("fr")).contains("Très bien"));
        assert_eq!(example(Some("french")), example(Some("fr")));
        assert_eq!((example(None), example(Some("latin"))), ("", ""), "none is better than one in another language");
    }

    #[test]
    fn settings_are_checked_and_kept() {
        let dir = std::env::temp_dir().join(format!("djinio-voice-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), VoiceSettings::default());
        let settings = VoiceSettings {
            model: Some("small".into()),
            language: "fr".into(),
            microphone: Some("wasapi:x".into()),
            words: " Djinio,\n Tauri ".into(),
        };
        let settings = settings.tidy().unwrap();
        assert_eq!(settings.words, "Djinio, Tauri");
        assert_eq!(settings.language().as_deref(), Some("fr"));
        save(&dir, &settings).unwrap();
        assert_eq!(load(&dir), settings);
        // From another version: what it doesn't know keeps its default.
        fs::write(file(&dir), r#"{"language":"auto","more":1}"#).unwrap();
        assert_eq!(load(&dir), VoiceSettings { language: "auto".into(), ..VoiceSettings::default() });
        assert_eq!(load(&dir).language(), None);
        assert!(VoiceSettings { language: "--fr".into(), ..VoiceSettings::default() }.tidy().is_err());
        let unknown = VoiceSettings { model: Some("huge".into()), ..VoiceSettings::default() };
        assert_eq!(unknown.tidy().unwrap().model, None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
