//! Artifacts: a web page or a picture that a model wrote in a code block, run in
//! a panel beside the thread, opened in the browser or saved in the project.
//!
//! The code is the model's, so it runs with no access to the app:
//! - the UI shows it in an `<iframe sandbox="allow-scripts allow-forms allow-modals">`:
//!   an opaque origin, no popups, no navigation of the app window;
//! - [`SCHEME`] serves it with a CSP of its own, whose `sandbox` directive keeps the
//!   document sandboxed however it is loaded, and whose `connect-src https:` keeps it
//!   from reaching the IPC endpoint (`http://ipc.localhost`);
//! - Tauri takes IPC only from local origins, and a sandboxed document's origin is
//!   opaque (`Origin: null`), never this scheme's.
//!
//! Documents live in memory, the last [`KEEP`] only: the thread itself keeps the code.

use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anyhow::{Context, anyhow, bail};
use djinio_core::new_id;
use djinio_i18n::{pick, tr};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Manager, Runtime, State, UriSchemeContext, UriSchemeResponder, Url,
    http::{Method, Request, Response, StatusCode, header},
};
use tauri_plugin_opener::OpenerExt;

use crate::{error::CmdResult, state::AppState};

/// The URI scheme the documents are served on: `http://artifact.localhost/<id>` on
/// Windows, `artifact://localhost/<id>` elsewhere (`convertFileSrc(id, "artifact")`).
pub const SCHEME: &str = "artifact";

/// Documents kept for the panel; older ones are forgotten (the UI puts them again).
const KEEP: usize = 24;
/// A model's single-file app is a few dozen kilobytes; this leaves room for inline images.
const MAX_LEN: usize = 8 << 20;
/// Pages written for the browser, kept in the cache folder.
const KEEP_FILES: usize = 20;
/// Longest file name accepted for "Save to project".
const MAX_NAME: usize = 120;

/// The origins the app itself is served from, the only ones that may frame an artifact.
const APP_ORIGINS: &str = "http://tauri.localhost https://tauri.localhost tauri://localhost";

/// What a code block holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A web page, usually a complete app in one file.
    Html,
    /// An SVG picture, shown in a minimal page.
    Svg,
}

/// The documents the panel shows, most recent first.
#[derive(Default)]
pub struct Artifacts {
    docs: Mutex<VecDeque<(String, Arc<str>)>>,
}

impl Artifacts {
    fn docs(&self) -> MutexGuard<'_, VecDeque<(String, Arc<str>)>> {
        self.docs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps a document and returns its id; the same document keeps its id.
    pub fn put(&self, document: String) -> String {
        let mut docs = self.docs();
        if let Some(index) = docs.iter().position(|(_, doc)| **doc == *document)
            && let Some(entry) = docs.remove(index)
        {
            let id = entry.0.clone();
            docs.push_front(entry);
            return id;
        }
        let id = new_id();
        docs.push_front((id.clone(), document.into()));
        docs.truncate(KEEP);
        id
    }

    pub fn get(&self, id: &str) -> Option<Arc<str>> {
        self.docs().iter().find(|(key, _)| key == id).map(|(_, doc)| doc.clone())
    }
}

/// The page that shows an SVG picture, centered on a light background.
fn svg_page(svg: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <style>html,body{{margin:0;height:100%}}\
         body{{display:flex;align-items:center;justify-content:center;background:#fff}}\
         body>svg{{max-width:100%;max-height:100vh}}</style>\n</head>\n<body>\n{svg}\n</body>\n</html>\n"
    )
}

/// The page to show for a code block.
pub fn document(kind: Kind, content: &str) -> String {
    match kind {
        Kind::Html => content.to_owned(),
        Kind::Svg => svg_page(content),
    }
}

/// The CSP of an artifact: what a generated app usually needs (inline code, libraries
/// and fonts from HTTPS CDNs, `data:`/`blob:` images, HTTPS requests), framed by the
/// app only, kept sandboxed, and nothing that reaches the app.
pub fn csp(dev_origin: Option<&str>) -> String {
    let mut ancestors = APP_ORIGINS.to_owned();
    if let Some(origin) = dev_origin {
        ancestors.push(' ');
        ancestors.push_str(origin);
    }
    [
        "default-src 'none'",
        "script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' https: blob:",
        "style-src 'unsafe-inline' https:",
        "img-src data: blob: https:",
        "font-src data: https:",
        "media-src data: blob: https:",
        "connect-src https:",
        "worker-src blob:",
        "frame-src https:",
        "object-src 'none'",
        "base-uri 'none'",
        "form-action 'none'",
        &format!("frame-ancestors {ancestors}"),
        "sandbox allow-scripts allow-forms allow-modals",
    ]
    .join("; ")
}

/// Answers a request on [`SCHEME`]: `/<id>` is the document of that id.
pub fn respond(artifacts: &Artifacts, request: &Request<Vec<u8>>, dev_origin: Option<&str>) -> Response<Vec<u8>> {
    let builder = Response::builder()
        .header(header::CONTENT_SECURITY_POLICY, csp(dev_origin))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CACHE_CONTROL, "no-store");
    let (status, content_type, body) = if request.method() != Method::GET {
        (StatusCode::METHOD_NOT_ALLOWED, "text/plain; charset=utf-8", Vec::new())
    } else {
        let id = request.uri().path().trim_start_matches('/');
        match artifacts.get(id) {
            Some(doc) => (StatusCode::OK, "text/html; charset=utf-8", doc.as_bytes().to_vec()),
            None => (
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                pick("Artifact not found", "Artefact introuvable", "Artefacto no encontrado").as_bytes().to_vec(),
            ),
        }
    };
    builder
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// The protocol handler registered in `main.rs`.
pub fn protocol<R: Runtime>(ctx: UriSchemeContext<'_, R>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = ctx.app_handle();
    // In development the app is served by Vite, at `devUrl`.
    let dev_origin = tauri::is_dev()
        .then(|| app.config().build.dev_url.as_ref().map(|url: &Url| url.origin().ascii_serialization()))
        .flatten();
    let response = match app.try_state::<Artifacts>() {
        Some(artifacts) => respond(&artifacts, &request, dev_origin.as_deref()),
        None => respond(&Artifacts::default(), &request, dev_origin.as_deref()),
    };
    responder.respond(response);
}

fn check_len(content: &str) -> anyhow::Result<()> {
    if content.len() > MAX_LEN {
        let size = content.len() >> 20;
        bail!(tr!(
            "This code is too large to preview ({size} MB)",
            "Ce code est trop volumineux pour être affiché ({size} Mo)",
            "Este código es demasiado grande para mostrarlo ({size} MB)",
        ));
    }
    Ok(())
}

/// Keeps a code block's page for the panel; the UI loads it from [`SCHEME`] with the id.
#[tauri::command]
pub fn artifact_put(artifacts: State<'_, Artifacts>, kind: Kind, content: String) -> CmdResult<String> {
    check_len(&content)?;
    Ok(artifacts.put(document(kind, &content)))
}

/// Opens a code block's page in the default browser, from a file in the cache folder.
#[tauri::command]
pub async fn artifact_open_external(app: AppHandle, kind: Kind, content: String) -> CmdResult<()> {
    check_len(&content)?;
    let dir = app.path().app_cache_dir()?.join("artifacts");
    let path = tauri::async_runtime::spawn_blocking(move || write_for_browser(&dir, &document(kind, &content)))
        .await??;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).context(pick(
        "Could not open the browser",
        "Impossible d'ouvrir le navigateur",
        "No se pudo abrir el navegador",
    ))?;
    Ok(())
}

fn write_for_browser(dir: &Path, document: &str) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    prune(dir, KEEP_FILES.saturating_sub(1));
    let path = dir.join(format!("{}.html", new_id()));
    fs::write(&path, document)?;
    Ok(path)
}

/// Removes the oldest pages written for the browser, keeping `keep` of them.
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "html"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in files.into_iter().skip(keep) {
        let _ = fs::remove_file(path);
    }
}

/// The result of "Save to project": an existing file is only replaced once the user agrees.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum SaveOutcome {
    Saved { path: String },
    /// A file of that name is already there: ask, then save again with `overwrite`.
    Exists,
}

/// Saves a code block in a thread's project, directly in its folder.
#[tauri::command]
pub async fn artifact_save(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
    kind: Kind,
    content: String,
    overwrite: bool,
) -> CmdResult<SaveOutcome> {
    let root = state
        .store()
        .project(&project_id)
        .map(|p| p.path.clone())
        .ok_or_else(|| anyhow!(pick("Project not found", "Projet introuvable", "Proyecto no encontrado")))?;
    let outcome =
        tauri::async_runtime::spawn_blocking(move || save_in(&root, &name, kind, &content, overwrite)).await??;
    Ok(outcome)
}

/// What a saved file holds for its extension: the code itself, or an SVG in its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Html,
    Svg,
}

/// Windows refuses these names whatever the extension: `nul.html` is the null device.
fn is_reserved(stem: &str) -> bool {
    let stem = stem.trim_end_matches([' ', '.']).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

/// Checks a file name for "Save to project": a plain name, directly in the folder.
fn check_name(name: &str) -> anyhow::Result<Format> {
    if name.trim().is_empty() {
        bail!(pick("Give the file a name", "Donnez un nom au fichier", "Ponle un nombre al archivo"));
    }
    let plain = name.chars().count() <= MAX_NAME
        && !name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !name.contains("..")
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(), [Component::Normal(_)]);
    if !plain {
        bail!(tr!(
            "“{name}” is not a valid file name: the file goes directly in the project folder, so its name has no folder and none of these characters: \\ / : * ? \" < > |",
            "« {name} » n'est pas un nom de fichier valide : le fichier va directement dans le dossier du projet, son nom ne contient donc ni dossier ni aucun de ces caractères : \\ / : * ? \" < > |",
            "«{name}» no es un nombre de archivo válido: el archivo va directamente en la carpeta del proyecto, así que su nombre no lleva carpeta ni ninguno de estos caracteres: \\ / : * ? \" < > |",
        ));
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let format = match ext.to_ascii_lowercase().as_str() {
        "html" | "htm" => Format::Html,
        "svg" => Format::Svg,
        _ => bail!(pick(
            "The file name must end in .html or .svg",
            "Le nom du fichier doit se terminer par .html ou .svg",
            "El nombre del archivo debe terminar en .html o .svg",
        )),
    };
    let first = stem.split('.').next().unwrap_or(stem);
    if is_reserved(first) {
        bail!(tr!(
            "“{name}” is a name reserved by Windows: choose another one",
            "« {name} » est un nom réservé par Windows : choisissez-en un autre",
            "«{name}» es un nombre reservado por Windows: elige otro",
        ));
    }
    Ok(format)
}

/// Writes the file in `root` itself, never through a link: a new file is created
/// exclusively, an existing one is replaced by renaming a new file over it.
fn save_in(root: &Path, name: &str, kind: Kind, content: &str, overwrite: bool) -> anyhow::Result<SaveOutcome> {
    let format = check_name(name)?;
    let data = match (kind, format) {
        (Kind::Html, Format::Svg) => bail!(pick(
            "A web page is saved as a .html file",
            "Une page web s'enregistre dans un fichier .html",
            "Una página web se guarda en un archivo .html",
        )),
        (Kind::Svg, Format::Html) => svg_page(content),
        (_, _) => content.to_owned(),
    };
    if !root.is_dir() {
        let path = root.display();
        bail!(tr!(
            "The project folder no longer exists: {path}",
            "Le dossier du projet n'existe plus : {path}",
            "La carpeta del proyecto ya no existe: {path}",
        ));
    }
    let target = root.join(name);
    if target.parent() != Some(root) {
        bail!(pick("Invalid file name", "Nom de fichier invalide", "Nombre de archivo no válido"));
    }
    let not_a_file = || {
        anyhow!(tr!(
            "“{name}” already exists in the project and is not a plain file: choose another name",
            "« {name} » existe déjà dans le projet et n'est pas un simple fichier : choisissez un autre nom",
            "«{name}» ya existe en el proyecto y no es un archivo normal: elige otro nombre",
        ))
    };
    let could_not_write = || {
        tr!(
            "Could not write “{name}” in the project",
            "Impossible d'écrire « {name} » dans le projet",
            "No se pudo escribir «{name}» en el proyecto",
        )
    };

    match fs::symlink_metadata(&target) {
        Ok(meta) if !meta.file_type().is_file() => return Err(not_a_file()),
        Ok(_) if !overwrite => return Ok(SaveOutcome::Exists),
        Ok(_) => {
            // A new file renamed over the old one: a link to a file elsewhere is replaced, not followed.
            let temp = root.join(format!(".{name}.{}.tmp", new_id()));
            let written = write_new(&temp, &data).and_then(|()| fs::rename(&temp, &target));
            if written.is_err() {
                let _ = fs::remove_file(&temp);
            }
            written.with_context(could_not_write)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => match write_new(&target, &data) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(SaveOutcome::Exists),
            written => written.with_context(could_not_write)?,
        },
        Err(error) => return Err(error).with_context(could_not_write),
    }
    Ok(SaveOutcome::Saved { path: target.display().to_string() })
}

/// Creates `path`, failing if anything (a file, a link) is already there.
fn write_new(path: &Path, data: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(data.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use djinio_i18n::{Lang, with_lang};

    use super::*;

    fn get(uri: &str) -> Request<Vec<u8>> {
        Request::builder().uri(uri).body(Vec::new()).unwrap()
    }

    fn header(response: &Response<Vec<u8>>, name: header::HeaderName) -> &str {
        response.headers().get(name).unwrap().to_str().unwrap()
    }

    #[test]
    fn serves_a_document_with_its_own_csp() {
        let artifacts = Artifacts::default();
        let id = artifacts.put("<h1>Hi</h1>".into());

        let response = respond(&artifacts, &get(&format!("http://artifact.localhost/{id}")), None);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"<h1>Hi</h1>");
        assert_eq!(header(&response, header::CONTENT_TYPE), "text/html; charset=utf-8");
        let policy = header(&response, header::CONTENT_SECURITY_POLICY);
        for directive in [
            "default-src 'none'",
            "connect-src https:",
            "base-uri 'none'",
            "form-action 'none'",
            "object-src 'none'",
            "frame-ancestors http://tauri.localhost https://tauri.localhost tauri://localhost",
            "sandbox allow-scripts allow-forms allow-modals",
        ] {
            assert!(policy.split("; ").any(|d| d == directive), "missing `{directive}` in {policy}");
        }
        // Never a way back into the app: no same-origin, no popups, no top navigation.
        assert!(!policy.contains("allow-same-origin") && !policy.contains("allow-popups"));
        assert!(!policy.contains("allow-top-navigation") && !policy.contains("ipc"));

        // macOS and Linux form of the URL.
        let response = respond(&artifacts, &get(&format!("artifact://localhost/{id}")), None);
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn the_dev_server_may_frame_it_too() {
        let policy = csp(Some("http://localhost:1420"));
        assert!(policy.contains("frame-ancestors http://tauri.localhost https://tauri.localhost tauri://localhost http://localhost:1420;"));
    }

    #[test]
    fn unknown_ids_and_other_methods_are_refused_with_the_csp() {
        let artifacts = Artifacts::default();
        let id = artifacts.put("<p>x</p>".into());
        let missing = respond(&artifacts, &get("http://artifact.localhost/nope"), None);
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert!(missing.headers().contains_key(header::CONTENT_SECURITY_POLICY));

        let post = Request::builder()
            .method(Method::POST)
            .uri(format!("http://artifact.localhost/{id}"))
            .body(Vec::new())
            .unwrap();
        let response = respond(&artifacts, &post, None);
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert!(response.body().is_empty());
    }

    #[test]
    fn keeps_the_last_documents_and_reuses_ids() {
        let artifacts = Artifacts::default();
        let first = artifacts.put("first".into());
        assert_eq!(artifacts.put("first".into()), first);
        for n in 0..KEEP {
            artifacts.put(format!("doc {n}"));
        }
        assert!(artifacts.get(&first).is_none());
        assert_eq!(artifacts.docs().len(), KEEP);
    }

    #[test]
    fn svg_is_shown_in_a_page() {
        let page = document(Kind::Svg, "<svg viewBox=\"0 0 1 1\"></svg>");
        assert!(page.starts_with("<!DOCTYPE html>"));
        assert!(page.contains("<body>\n<svg viewBox=\"0 0 1 1\"></svg>\n</body>"));
        assert_eq!(document(Kind::Html, "<p>x</p>"), "<p>x</p>");
    }

    #[test]
    fn plain_names_are_accepted() {
        assert_eq!(check_name("app.html").unwrap(), Format::Html);
        assert_eq!(check_name("Todo App.HTM").unwrap(), Format::Html);
        assert_eq!(check_name("démo-v2.final.html").unwrap(), Format::Html);
        assert_eq!(check_name("logo.svg").unwrap(), Format::Svg);
        assert_eq!(check_name("console.html").unwrap(), Format::Html);
        assert_eq!(check_name("com10.html").unwrap(), Format::Html);
    }

    #[test]
    fn paths_and_odd_names_are_refused() {
        for name in [
            "",
            "   ",
            "../app.html",
            "..\\app.html",
            "sub/app.html",
            "sub\\app.html",
            "/etc/app.html",
            "C:\\app.html",
            "C:app.html",
            "\\\\server\\share\\app.html",
            "app.html:stream",
            "a..b.html",
            ".html",
            ".hidden.html",
            "app.html.",
            "app.html ",
            " app.html",
            "app\0.html",
            "app\n.html",
            "app?.html",
            "app*.html",
            "<app>.html",
            "app|x.html",
            "\"app\".html",
        ] {
            assert!(check_name(name).is_err(), "{name:?} should be refused");
        }
        assert!(check_name(&format!("{}.html", "a".repeat(MAX_NAME))).is_err());
    }

    #[test]
    fn reserved_windows_names_are_refused() {
        for name in ["con.html", "CON.html", "nul.svg", "Aux.html", "prn.htm", "com1.html", "LPT9.svg", "con.backup.html", "CONOUT$.html"] {
            assert!(check_name(name).is_err(), "{name:?} should be refused");
        }
    }

    #[test]
    fn only_html_and_svg_files() {
        for name in ["app", "app.txt", "app.js", "app.exe", "app.html.exe", "app.svgz"] {
            assert!(check_name(name).is_err(), "{name:?} should be refused");
        }
        let error = with_lang(Lang::Fr, || check_name("app.txt").unwrap_err().to_string());
        assert_eq!(error, "Le nom du fichier doit se terminer par .html ou .svg");
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djinio-artifacts-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_in_the_project_and_asks_before_replacing() {
        let root = temp_dir("save");
        let saved = save_in(&root, "app.html", Kind::Html, "<p>v1</p>", false).unwrap();
        assert_eq!(saved, SaveOutcome::Saved { path: root.join("app.html").display().to_string() });
        assert_eq!(fs::read_to_string(root.join("app.html")).unwrap(), "<p>v1</p>");

        assert_eq!(save_in(&root, "app.html", Kind::Html, "<p>v2</p>", false).unwrap(), SaveOutcome::Exists);
        assert_eq!(fs::read_to_string(root.join("app.html")).unwrap(), "<p>v1</p>");

        save_in(&root, "app.html", Kind::Html, "<p>v2</p>", true).unwrap();
        assert_eq!(fs::read_to_string(root.join("app.html")).unwrap(), "<p>v2</p>");
        // Nothing left behind but the file itself.
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn svg_is_saved_as_is_or_in_a_page() {
        let root = temp_dir("svg");
        save_in(&root, "logo.svg", Kind::Svg, "<svg></svg>", false).unwrap();
        assert_eq!(fs::read_to_string(root.join("logo.svg")).unwrap(), "<svg></svg>");
        save_in(&root, "logo.html", Kind::Svg, "<svg></svg>", false).unwrap();
        assert!(fs::read_to_string(root.join("logo.html")).unwrap().starts_with("<!DOCTYPE html>"));
        assert!(save_in(&root, "page.svg", Kind::Html, "<p>x</p>", false).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn never_writes_outside_the_folder_or_into_a_folder() {
        let root = temp_dir("outside");
        assert!(save_in(&root, "../escape.html", Kind::Html, "x", true).is_err());
        assert!(!root.parent().unwrap().join("escape.html").exists());

        fs::create_dir(root.join("dir.html")).unwrap();
        assert!(save_in(&root, "dir.html", Kind::Html, "x", true).is_err());
        assert!(root.join("dir.html").is_dir());

        assert!(save_in(&root.join("missing"), "app.html", Kind::Html, "x", false).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_refused_not_followed() {
        let root = temp_dir("link");
        let outside = temp_dir("link-target").join("target.html");
        fs::write(&outside, "keep").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("app.html")).unwrap();
        assert!(save_in(&root, "app.html", Kind::Html, "x", true).is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        fs::remove_dir_all(&root).unwrap();
        fs::remove_dir_all(outside.parent().unwrap()).unwrap();
    }

    #[test]
    fn browser_pages_are_pruned() {
        let dir = temp_dir("browser");
        for n in 0..5 {
            write_for_browser(&dir, &format!("<p>{n}</p>")).unwrap();
        }
        prune(&dir, 2);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}
