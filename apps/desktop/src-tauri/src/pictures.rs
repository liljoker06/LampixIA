//! Pictures: what an answer is when an image model makes it. Each message is a description
//! of its own (these models don't read the conversation), and its pictures are made one
//! after the other, each kept as soon as it is ready in `images/<thread>/` of the app's
//! data folder. They go away with the thread.
//!
//! [`SCHEME`] serves them to the app, by thread and name, and nothing else: names are
//! checked, never a path. A page written by a model can't reach it (see the CSP in
//! `artifacts.rs`).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow};
use djinio_core::{Message, ModelRef, Picture, PictureOptions, ThreadStatus};
use djinio_i18n::{pick, tr};
use djinio_llama::{Canvas, Painter, Sketch, Stage};
use tauri::{
    AppHandle, Manager, Runtime, State, UriSchemeContext, UriSchemeResponder,
    http::{Method, Request, Response, StatusCode, header},
    ipc,
};
use tokio::sync::Notify;

use crate::{
    commands::SendResult,
    error::CmdResult,
    events::{self, DrawingProgress, DrawingStage, ThreadEvent},
    models::IMAGES_ENDPOINT,
    runner,
    state::AppState,
    worktrees,
};

/// `http://picture.localhost/<thread>/<file>` on Windows, `picture://localhost/…` elsewhere
/// (`convertFileSrc("<thread>/<file>", "picture")`).
pub const SCHEME: &str = "picture";

const MAX_COUNT: u32 = 8;

/// An answer an image model makes.
struct Drawing {
    thread_id: String,
    message_id: String,
    prompt: String,
    options: PictureOptions,
    /// The first picture's; the next ones follow.
    seed: u32,
    painter: Painter,
}

/// Adds the description to the thread and starts its pictures in the background.
pub fn launch(
    app: &AppHandle,
    thread_id: String,
    prompt: String,
    options: Option<PictureOptions>,
) -> anyhow::Result<SendResult> {
    let state = app.state::<AppState>();
    let (painter, model) = {
        let loaded = state.loaded();
        let loaded = loaded.as_ref().and_then(|loaded| Some((loaded.painter.clone()?, &loaded.info)));
        let (painter, info) = loaded.ok_or_else(|| {
            anyhow!(pick(
                "No image model is loaded: load one from the Runtimes page.",
                "Aucun modèle d'images n'est chargé : chargez-en un depuis la page Moteurs.",
                "No hay ningún modelo de imágenes cargado: carga uno desde la página Motores.",
            ))
        })?;
        (painter, ModelRef { endpoint_id: IMAGES_ENDPOINT.into(), model: info.alias.clone() })
    };
    let asked = options.unwrap_or(PictureOptions { width: 1024, height: 1024, count: 1 });
    let (width, height) = painter.size(asked.width, asked.height);
    let options = PictureOptions { width, height, count: asked.count.clamp(1, MAX_COUNT) };
    let _claim = worktrees::claim_for_answer(&thread_id)?;

    let mut runs = state.runs();
    if runs.contains_key(&thread_id) {
        return Err(anyhow!(runner::already_running()));
    }
    let (user_message, assistant_message, summary) = {
        let mut store = state.store();
        let thread = store.thread_mut(&thread_id)?;
        thread.title_from(&prompt);
        let user_message = Message::user(prompt.clone());
        let mut assistant_message = Message::assistant(model.clone());
        assistant_message.drawing = Some(options);
        thread.messages.extend([user_message.clone(), assistant_message.clone()]);
        thread.model = Some(model.clone());
        thread.status = ThreadStatus::Working;
        thread.touch();
        let summary = thread.summary();
        store.set_last_model(model);
        store.save()?;
        (user_message, assistant_message, summary)
    };
    let cancel = Arc::new(Notify::new());
    runs.insert(thread_id.clone(), cancel.clone());
    drop(runs);

    let drawing =
        Drawing { thread_id, message_id: assistant_message.id.clone(), prompt, options, seed: seed(), painter };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        // Dropping the work on stop tells the server to stop too; the pictures made stay.
        let outcome = tokio::select! {
            result = draw(&handle, &drawing) => result.map(|()| ThreadStatus::Done),
            () = cancel.notified() => Ok(ThreadStatus::Stopped),
        };
        finish(&handle, &drawing, outcome, started.elapsed());
    });
    events::emit(app, ThreadEvent::Updated { thread: summary.clone() });
    Ok(SendResult { user_message, assistant_message, thread: summary })
}

/// A number the engine takes, at random: a new id is.
fn seed() -> u32 {
    let id = djinio_core::new_id();
    u32::from_str_radix(&id[..7], 16).unwrap_or(1)
}

async fn draw(app: &AppHandle, drawing: &Drawing) -> anyhow::Result<()> {
    let state = app.state::<AppState>();
    let mut pictures = Vec::new();
    let show = |pictures: &[Picture], number: u32, sketch: &Sketch| {
        events::emit(
            app,
            ThreadEvent::Drawing {
                thread_id: drawing.thread_id.clone(),
                message_id: drawing.message_id.clone(),
                pictures: pictures.to_vec(),
                progress: Some(progress(number, sketch)),
            },
        );
    };
    let PictureOptions { width, height, count } = drawing.options;
    for number in 1..=count {
        let canvas = Canvas { width, height, seed: drawing.seed.wrapping_add(number - 1) };
        let png = drawing.painter.draw(&drawing.prompt, canvas, |sketch| show(&pictures, number, sketch)).await?;
        let file = format!("{}-{number}.png", drawing.message_id);
        let folder = folder(&state.data_dir, &drawing.thread_id)?;
        let path = folder.join(&file);
        tauri::async_runtime::spawn_blocking(move || keep(&path, &png)).await??;
        pictures.push(Picture { file, width, height, seed: canvas.seed });

        // The thread may have been deleted meanwhile: nothing stays behind.
        let mut store = state.store();
        let Ok(thread) = store.thread_mut(&drawing.thread_id) else {
            let _ = fs::remove_dir_all(&folder);
            return Ok(());
        };
        if let Some(message) = thread.message_mut(&drawing.message_id) {
            message.pictures.clone_from(&pictures);
        }
        if let Err(error) = store.save() {
            eprintln!("djinio: state not saved: {error}");
        }
        drop(store);
        events::emit(
            app,
            ThreadEvent::Drawing {
                thread_id: drawing.thread_id.clone(),
                message_id: drawing.message_id.clone(),
                pictures: pictures.clone(),
                progress: None,
            },
        );
    }
    Ok(())
}

fn progress(number: u32, sketch: &Sketch) -> DrawingProgress {
    DrawingProgress {
        number,
        stage: match sketch.stage {
            Stage::Loading => DrawingStage::Loading,
            Stage::Reading => DrawingStage::Reading,
            Stage::Drawing => DrawingStage::Drawing,
            Stage::Finishing => DrawingStage::Finishing,
        },
        step: sketch.steps.map(|(step, _)| step),
        steps: sketch.steps.map(|(_, steps)| steps),
        preview: sketch.preview.as_ref().map(|png| format!("data:image/png;base64,{png}")),
    }
}

fn finish(app: &AppHandle, drawing: &Drawing, outcome: anyhow::Result<ThreadStatus>, elapsed: Duration) {
    let state = app.state::<AppState>();
    let (status, error) = match outcome {
        Ok(status) => (status, None),
        Err(error) => (ThreadStatus::Error, Some(sentence(&format!("{error:#}")))),
    };
    let updated = {
        let mut store = state.store();
        let updated = store.thread_mut(&drawing.thread_id).ok().map(|thread| {
            let message = thread.message_mut(&drawing.message_id).map(|message| {
                message.duration_ms = Some(elapsed.as_millis() as u64);
                message.error = error;
                message.clone()
            });
            thread.status = status;
            thread.touch();
            (message, thread.summary())
        });
        // `None`: the thread was deleted meanwhile.
        if updated.is_some()
            && let Err(error) = store.save()
        {
            eprintln!("djinio: state not saved: {error}");
        }
        updated
    };
    state.runs().remove(&drawing.thread_id);
    let Some((message, summary)) = updated else {
        // The last picture may have been written after the others were deleted.
        return forget(&state, std::slice::from_ref(&drawing.thread_id));
    };
    if let Some(message) = message {
        events::emit(app, ThreadEvent::MessageDone { thread_id: drawing.thread_id.clone(), message });
    }
    events::emit(app, ThreadEvent::Updated { thread: summary });
}

/// With a capital: it stands alone in the thread.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

// ------------------------------------------------------------------ files

/// Letters, digits and dashes: what ids are made of, and no path.
fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn missing() -> anyhow::Error {
    anyhow!(pick(
        "This picture is no longer there.",
        "Cette image n'est plus là.",
        "Esta imagen ya no está.",
    ))
}

fn folder(data_dir: &Path, thread_id: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(is_plain(thread_id), missing());
    Ok(data_dir.join("images").join(thread_id))
}

fn file(data_dir: &Path, thread_id: &str, name: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(name.strip_suffix(".png").is_some_and(is_plain), missing());
    Ok(folder(data_dir, thread_id)?.join(name))
}

fn keep(path: &Path, png: &[u8]) -> anyhow::Result<()> {
    let write = || {
        fs::create_dir_all(path.parent().unwrap_or(path))?;
        fs::write(path, png)
    };
    write().with_context(|| {
        let path = path.display();
        tr!("Could not save the picture in {path}", "Impossible d'enregistrer l'image dans {path}", "No se pudo guardar la imagen en {path}")
    })
}

/// Deletes the pictures of these threads, which are gone.
pub fn forget(state: &AppState, threads: &[String]) {
    for folder in threads.iter().filter_map(|id| folder(&state.data_dir, id).ok()) {
        if let Err(error) = fs::remove_dir_all(&folder)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("djinio: pictures not deleted: {error}");
        }
    }
}

/// Writes a picture where the user chose.
#[tauri::command]
pub async fn picture_save(state: State<'_, AppState>, thread_id: String, file: String, path: PathBuf) -> CmdResult<()> {
    let from = self::file(&state.data_dir, &thread_id, &file)?;
    if !from.is_file() {
        return Err(missing().into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        fs::read(&from).map_err(anyhow::Error::from).and_then(|png| keep(&path, &png))
    })
    .await??;
    Ok(())
}

/// The picture itself, for the clipboard.
#[tauri::command]
pub async fn picture_bytes(state: State<'_, AppState>, thread_id: String, file: String) -> CmdResult<ipc::Response> {
    let path = self::file(&state.data_dir, &thread_id, &file)?;
    let png = tauri::async_runtime::spawn_blocking(move || fs::read(path)).await?.map_err(|_| missing())?;
    Ok(ipc::Response::new(png))
}

/// Answers a request on [`SCHEME`]. The webview writes the `/` between the thread and the
/// file as `%2F`.
fn respond(data_dir: &Path, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let path = request.uri().path().trim_start_matches('/').replace("%2F", "/").replace("%2f", "/");
    let read = || {
        let (thread, name) = path.split_once('/')?;
        fs::read(file(data_dir, thread, name).ok()?).ok()
    };
    let (status, body) = match request.method() == Method::GET {
        false => (StatusCode::METHOD_NOT_ALLOWED, None),
        true => read().map_or((StatusCode::NOT_FOUND, None), |png| (StatusCode::OK, Some(png))),
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, if body.is_some() { "image/png" } else { "text/plain" })
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        // Not kept by the webview: a deleted picture is gone.
        .header(header::CACHE_CONTROL, "no-store")
        .body(body.unwrap_or_default())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// The protocol handler registered in `main.rs`.
pub fn protocol<R: Runtime>(ctx: UriSchemeContext<'_, R>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let data_dir = ctx.app_handle().try_state::<AppState>().map(|state| state.data_dir.clone()).unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || responder.respond(respond(&data_dir, &request)));
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREAD: &str = "0b6a3c1e-0000-4000-8000-000000000001";
    const FILE: &str = "0b6a3c1e-0000-4000-8000-000000000002-1.png";

    #[test]
    fn only_pictures_of_threads_are_served() {
        let data = std::env::temp_dir().join(format!("djinio-pictures-{}", djinio_core::new_id()));
        keep(&file(&data, THREAD, FILE).unwrap(), b"png").unwrap();
        fs::write(data.join("state.json"), "secret").unwrap();
        fs::write(data.join("images").join(THREAD).join("notes.txt"), "secret").unwrap();

        let ask = |method: Method, path: &str| {
            let uri = format!("http://picture.localhost/{path}");
            let response = respond(&data, &Request::builder().method(method).uri(uri).body(Vec::new()).unwrap());
            (response.status().as_u16(), response.into_body())
        };
        assert_eq!(ask(Method::GET, &format!("{THREAD}%2F{FILE}")), (200, b"png".to_vec()));
        assert_eq!(ask(Method::GET, &format!("{THREAD}/{FILE}")), (200, b"png".to_vec()));
        assert_eq!(ask(Method::POST, &format!("{THREAD}/{FILE}")).0, 405);
        for path in [
            "",
            THREAD,
            "..%2Fstate.json",
            "../state.json",
            &format!("{THREAD}%2F..%2F..%2Fstate.json"),
            &format!("{THREAD}%2F..%5C..%5Cstate.json"),
            &format!("{THREAD}/notes.txt"),
            &format!("{THREAD}/other.png"),
            &format!("{THREAD}/C:evil.png"),
        ] {
            let (status, body) = ask(Method::GET, path);
            assert_eq!((status, body.len()), (404, 0), "{path}");
        }
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn progress_is_told_as_the_app_shows_it() {
        let sketch = Sketch { stage: Stage::Drawing, steps: Some((3, 8)), preview: Some("cm91Z2g=".into()) };
        let told = serde_json::to_value(progress(2, &sketch)).unwrap();
        assert_eq!(
            told,
            serde_json::json!({
                "number": 2, "stage": "drawing", "step": 3, "steps": 8, "preview": "data:image/png;base64,cm91Z2g="
            })
        );
        assert!(seed() < 1 << 28);
        assert_eq!((sentence("échec : a"), sentence("")), ("Échec : a".into(), String::new()));
    }
}
