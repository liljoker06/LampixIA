//! Pictures: what an answer is when an image model makes it. Each message is a description
//! of its own (these models don't read the conversation), or says what to change in the
//! pictures joined to it. Its pictures are made one after the other, each kept as soon as it
//! is ready in `images/<thread>/` of the app's data folder. They go away with the thread.
//!
//! The pictures the user joins to a message are kept there too, for the models that can look
//! at them or change them.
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
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use djinio_core::{Attachment, Message, ModelRef, Picture, PictureOptions, ThreadStatus};
use djinio_i18n::{pick, tr};
use djinio_inference::ChatPicture;
use djinio_llama::{Canvas, Painter, Sketch, Stage};
use serde::Deserialize;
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
/// Pictures one message may have.
const MAX_JOINED: usize = 8;
/// The app shrinks what the user joins: a picture is a megabyte or two.
const MAX_BYTES: usize = 12 << 20;

/// An answer an image model makes.
struct Drawing {
    thread_id: String,
    message_id: String,
    prompt: String,
    /// The pictures to change; none: it is made from the words alone.
    from: Vec<Attachment>,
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
    from: Vec<Attachment>,
    options: Option<PictureOptions>,
) -> anyhow::Result<SendResult> {
    if prompt.is_empty() {
        return Err(anyhow!(pick(
            "Say in a few words what to change in the picture.",
            "Dites en quelques mots ce qu'il faut changer dans l'image.",
            "Di en pocas palabras qué hay que cambiar en la imagen.",
        )));
    }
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
    if !from.is_empty() && !painter.edits() {
        return Err(anyhow!(pick(
            "This model makes pictures from words: it can't change yours.",
            "Ce modèle crée des images à partir de mots : il ne peut pas modifier les vôtres.",
            "Este modelo crea imágenes a partir de palabras: no puede modificar las tuyas.",
        )));
    }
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
        let user_message = Message { attachments: from.clone(), ..Message::user(prompt.clone()) };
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

    let message_id = assistant_message.id.clone();
    let drawing = Drawing { thread_id, message_id, prompt, from, options, seed: seed(), painter };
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
    let (data_dir, thread_id, from) = (state.data_dir.clone(), drawing.thread_id.clone(), drawing.from.clone());
    let from = tauri::async_runtime::spawn_blocking(move || {
        let read = |picture| shown(&data_dir, &thread_id, picture).map(|picture| picture.url.to_string());
        from.iter().map(read).collect::<Option<Vec<_>>>().ok_or_else(missing)
    })
    .await??;
    let PictureOptions { width, height, count } = drawing.options;
    for number in 1..=count {
        let canvas = Canvas { width, height, seed: drawing.seed.wrapping_add(number - 1) };
        let show = |sketch: &Sketch| show(&pictures, number, sketch);
        let png = drawing.painter.draw(&drawing.prompt, &from, canvas, show).await?;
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

// ------------------------------------------------------------------ joined to a message

/// A picture the user joins to their message, as the app sends it.
#[derive(Deserialize)]
pub struct Joined {
    /// A PNG or a JPEG, in base64.
    data: String,
    width: u32,
    height: u32,
}

/// Keeps the pictures of a message about to be sent.
pub fn join(data_dir: &Path, thread_id: &str, joined: Vec<Joined>) -> anyhow::Result<Vec<Attachment>> {
    if joined.len() > MAX_JOINED {
        return Err(anyhow!(tr!(
            "A message can have {MAX_JOINED} pictures at most.",
            "Un message peut avoir {MAX_JOINED} images au maximum.",
            "Un mensaje puede tener {MAX_JOINED} imágenes como máximo.",
        )));
    }
    let mut kept = Vec::new();
    for picture in joined {
        match join_one(data_dir, thread_id, &picture) {
            Ok(attachment) => kept.push(attachment),
            Err(error) => {
                leave(data_dir, thread_id, &kept);
                return Err(error);
            }
        }
    }
    Ok(kept)
}

fn join_one(data_dir: &Path, thread_id: &str, picture: &Joined) -> anyhow::Result<Attachment> {
    let bytes = BASE64.decode(&picture.data).ok().filter(|bytes| bytes.len() <= MAX_BYTES);
    let (bytes, extension) = bytes.and_then(|bytes| extension(&bytes).map(|kind| (bytes, kind))).ok_or_else(|| {
        anyhow!(pick(
            "This picture can't be joined: it is too big, or not a PNG or a JPEG.",
            "Cette image ne peut pas être jointe : elle est trop lourde, ou n'est ni un PNG ni un JPEG.",
            "Esta imagen no se puede adjuntar: pesa demasiado, o no es un PNG ni un JPEG.",
        ))
    })?;
    let name = format!("{}.{extension}", djinio_core::new_id());
    keep(&file(data_dir, thread_id, &name)?, &bytes)?;
    Ok(Attachment { file: name, width: picture.width.max(1), height: picture.height.max(1) })
}

fn extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else {
        None
    }
}

/// Deletes the pictures of a message that was not sent after all.
pub fn leave(data_dir: &Path, thread_id: &str, attachments: &[Attachment]) {
    for path in attachments.iter().filter_map(|a| file(data_dir, thread_id, &a.file).ok()) {
        let _ = fs::remove_file(path);
    }
}

/// The picture as a model gets it. `None`: its file is no longer there.
pub fn shown(data_dir: &Path, thread_id: &str, attachment: &Attachment) -> Option<ChatPicture> {
    let bytes = fs::read(file(data_dir, thread_id, &attachment.file).ok()?).ok()?;
    let url = format!("data:{};base64,{}", content_type(&attachment.file), BASE64.encode(bytes));
    Some(ChatPicture { url: url.into(), tokens: tokens(attachment) })
}

/// What it takes in the model's context, without reading it.
pub fn weight(attachment: &Attachment) -> ChatPicture {
    ChatPicture { url: "".into(), tokens: tokens(attachment) }
}

/// Most models that see cut a picture in squares of 28 pixels or so, a token each.
pub fn tokens(attachment: &Attachment) -> u32 {
    (attachment.width.saturating_mul(attachment.height) / (28 * 28)).clamp(64, 4_096)
}

// ------------------------------------------------------------------ files

/// Letters, digits and dashes: what ids are made of, and no path.
pub fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn missing() -> anyhow::Error {
    anyhow!(pick(
        "This picture is no longer there.",
        "Cette image n'est plus là.",
        "Esta imagen ya no está.",
    ))
}

pub fn folder(data_dir: &Path, thread_id: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(is_plain(thread_id), missing());
    Ok(data_dir.join("images").join(thread_id))
}

fn file(data_dir: &Path, thread_id: &str, name: &str) -> anyhow::Result<PathBuf> {
    let stem = name.strip_suffix(".png").or_else(|| name.strip_suffix(".jpg"));
    anyhow::ensure!(stem.is_some_and(is_plain), missing());
    Ok(folder(data_dir, thread_id)?.join(name))
}

fn content_type(name: &str) -> &'static str {
    if name.ends_with(".jpg") { "image/jpeg" } else { "image/png" }
}

pub fn keep(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let write = || {
        fs::create_dir_all(path.parent().unwrap_or(path))?;
        fs::write(path, bytes)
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
        fs::read(&from).map_err(anyhow::Error::from).and_then(|bytes| keep(&path, &bytes))
    })
    .await??;
    Ok(())
}

/// The picture itself, for the clipboard.
#[tauri::command]
pub async fn picture_bytes(state: State<'_, AppState>, thread_id: String, file: String) -> CmdResult<ipc::Response> {
    let path = self::file(&state.data_dir, &thread_id, &file)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || fs::read(path)).await?.map_err(|_| missing())?;
    Ok(ipc::Response::new(bytes))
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
        true => read().map_or((StatusCode::NOT_FOUND, None), |bytes| (StatusCode::OK, Some(bytes))),
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, if body.is_some() { content_type(&path) } else { "text/plain" })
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
    fn what_the_user_joins_is_kept_for_the_model_and_the_app() {
        let data = std::env::temp_dir().join(format!("djinio-joined-{}", djinio_core::new_id()));
        let picture = |bytes: &[u8]| Joined { data: BASE64.encode(bytes), width: 560, height: 280 };
        let (png, jpg) = (b"\x89PNG\r\n\x1a\nrest".as_slice(), b"\xff\xd8\xff\xe0rest".as_slice());

        let joined = join(&data, THREAD, vec![picture(png), picture(jpg)]).unwrap();
        assert!(joined[0].file.ends_with(".png") && joined[1].file.ends_with(".jpg"));
        let seen = shown(&data, THREAD, &joined[1]).unwrap();
        assert_eq!((&*seen.url, seen.tokens), (&*format!("data:image/jpeg;base64,{}", BASE64.encode(jpg)), 200));
        assert_eq!(weight(&joined[1]).tokens, 200);
        let uri = format!("http://picture.localhost/{THREAD}%2F{}", joined[1].file);
        let response = respond(&data, &Request::builder().uri(uri).body(Vec::new()).unwrap());
        assert_eq!((response.headers()[header::CONTENT_TYPE].to_str().unwrap(), &**response.body()), ("image/jpeg", jpg));

        let files = || fs::read_dir(data.join("images").join(THREAD)).unwrap().count();
        assert!(join(&data, THREAD, vec![picture(png), picture(b"<svg/>")]).is_err());
        assert!(join(&data, THREAD, (0..9).map(|_| picture(png)).collect()).is_err());
        assert!(join(&data, "../elsewhere", vec![picture(png)]).is_err());
        assert_eq!(files(), 2, "nothing stays of a message that was refused");
        leave(&data, THREAD, &joined);
        assert_eq!((files(), shown(&data, THREAD, &joined[0])), (0, None));
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_picture_weighs_what_its_size_says() {
        let tokens = |width, height| tokens(&Attachment { file: "a.png".into(), width, height });
        assert_eq!((tokens(10, 10), tokens(1568, 882)), (64, 1_764));
        assert_eq!(tokens(u32::MAX, u32::MAX), 4_096);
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
