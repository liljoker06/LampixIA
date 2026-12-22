//! Runs `sd-server` on an image model, and asks it for pictures: one job each, followed by
//! asking where it stands (a rough look included). The process belongs to the
//! `PictureServer` value and dies with it.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use djinio_hardware::Device;
use djinio_hub::Family;
use djinio_i18n::tr;
use serde_json::{Value, json};

use crate::{
    Error, InstalledBuild, Result, io_err,
    sdcpp::NAME,
    server::{Engine, free_port, log_tail, spawn},
    writing,
};

/// Time to read the three files, before it answers anything.
const LOADING: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(400);
/// Questions left without an answer in a row: the server is gone.
const LOST: u32 = 4;

/// The files of an image model, and where it runs.
#[derive(Debug, Clone)]
pub struct PictureSetup {
    pub model: PathBuf,
    pub encoder: PathBuf,
    /// What the encoder looks at the pictures to change with, for the families that need it.
    pub eyes: Option<PathBuf>,
    pub decoder: PathBuf,
    pub family: &'static Family,
    pub device: Device,
}

/// The command line. What fits on the graphics card, and what waits in RAM or on the disk,
/// is left to the server, which measures the memory better than we could.
fn arguments(setup: &PictureSetup, backend: &str, port: u16, key_file: &Path) -> (Vec<OsString>, Vec<(&'static str, String)>) {
    let mut args: Vec<OsString> = Vec::new();
    let files: [(&str, Option<&Path>); 5] = [
        ("--diffusion-model", Some(&setup.model)),
        ("--llm", Some(&setup.encoder)),
        ("--llm_vision", setup.eyes.as_deref()),
        ("--vae", Some(&setup.decoder)),
        ("--api-key-file", Some(key_file)),
    ];
    for (flag, path) in files {
        args.extend(path.into_iter().flat_map(|path| [flag.into(), path.into()]));
    }
    let port = port.to_string();
    args.extend(
        ["--listen-ip", "127.0.0.1", "--listen-port", &port, "--no-media-view", "--eager-load"].map(OsString::from),
    );
    let mut env = Vec::new();
    if setup.device == Device::Cpu && backend != "cpu" {
        args.extend(["--backend", "cpu"].map(OsString::from));
        for hidden in ["CUDA_VISIBLE_DEVICES", "HIP_VISIBLE_DEVICES"] {
            env.push((hidden, "-1".to_owned()));
        }
    }
    (args, env)
}

pub struct PictureServer {
    engine: Engine,
    port: u16,
    painter: Painter,
}

impl PictureServer {
    /// Starts the server and waits until the model is in memory.
    pub async fn start(build: &InstalledBuild, setup: PictureSetup, log_path: &Path) -> Result<Self> {
        for path in [&setup.model, &setup.encoder, &setup.decoder].into_iter().chain(&setup.eyes) {
            if !path.is_file() {
                let path = path.display();
                return Err(Error::Invalid(tr!(
                    "file not found: {path}",
                    "fichier introuvable : {path}",
                    "archivo no encontrado: {path}",
                )));
            }
        }
        let port = free_port()?;
        // This server also runs scripts for whoever asks: nobody else gets to. The key goes
        // through a file, where the list of processes doesn't show it.
        let key = djinio_core::new_id();
        let key_file = log_path.with_file_name(format!("sd-server-{port}.key"));
        if let Some(parent) = log_path.parent() {
            std::fs::create_dir_all(parent).map_err(io_err(crate::creating(parent)))?;
        }
        std::fs::write(&key_file, &key).map_err(io_err(writing("sd-server.key")))?;
        let (args, env) = arguments(&setup, &build.backend, port, &key_file);
        let started = async {
            let engine = spawn(build, &args, &env, log_path)?;
            let mut painter = Painter::new(format!("http://127.0.0.1:{port}"), key, setup.family, log_path)?;
            painter.edits = setup.family.edits.is_some() && (setup.family.eyes.is_none() || setup.eyes.is_some());
            let mut server = Self { engine, port, painter };
            server.wait_ready().await?;
            Ok(server)
        }
        .await;
        let _ = std::fs::remove_file(&key_file);
        started
    }

    async fn wait_ready(&mut self) -> Result<()> {
        let started = Instant::now();
        loop {
            let log = || log_tail(&self.painter.log_path);
            if let Some(status) = self.engine.ended() {
                return Err(Error::ServerExited { engine: NAME, status: status.to_string(), log: log() });
            }
            if self.painter.ask("capabilities").await.is_ok() {
                return Ok(());
            }
            if started.elapsed() > LOADING {
                let log = log();
                self.engine.kill();
                return Err(Error::ServerTimeout { engine: NAME, seconds: LOADING.as_secs(), log });
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// What asks this server for pictures, while the server itself is kept elsewhere.
    pub fn painter(&self) -> Painter {
        self.painter.clone()
    }

    pub fn is_alive(&mut self) -> bool {
        self.engine.is_alive()
    }

    /// The pictures under way end at once, with a word on why.
    pub async fn stop(self) -> Result<()> {
        self.painter.stopped.store(true, Ordering::Relaxed);
        self.engine.end(NAME).await
    }
}

/// The picture asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Gets the model ready.
    Loading,
    /// Reads the description.
    Reading,
    Drawing,
    /// Turns the result into pixels, and packs them.
    Finishing,
}

/// Where a picture stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sketch {
    pub stage: Stage,
    /// Steps done and to do, while it draws.
    pub steps: Option<(u32, u32)>,
    /// A rough look at it: a small PNG, in base 64.
    pub preview: Option<String>,
}

/// Asks a server for pictures.
#[derive(Clone)]
pub struct Painter {
    http: reqwest::Client,
    base: String,
    key: String,
    family: &'static Family,
    edits: bool,
    log_path: PathBuf,
    /// The model was unloaded: its server ends on purpose.
    stopped: Arc<AtomicBool>,
}

impl Painter {
    fn new(base: String, key: String, family: &'static Family, log_path: &Path) -> Result<Self> {
        let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(30)).build()?;
        Ok(Self { http, base, key, family, edits: false, log_path: log_path.to_owned(), stopped: Arc::default() })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/sdcpp/v1/{path}", self.base)
    }

    /// The size this model draws, the nearest to the one asked for.
    pub fn size(&self, width: u32, height: u32) -> (u32, u32) {
        (self.family.side(width), self.family.side(height))
    }

    /// Whether it can start from pictures, with the files it was loaded with.
    pub fn edits(&self) -> bool {
        self.edits
    }

    async fn ask(&self, path: &str) -> Result<Value> {
        let answer = self.http.get(self.url(path)).bearer_auth(&self.key).send().await?;
        read(answer).await
    }

    fn order(&self, prompt: &str, from: &[String], canvas: Canvas) -> Value {
        let family = self.family;
        let guidance = family.edits.filter(|_| !from.is_empty()).unwrap_or(family.guidance);
        let mut sampling = json!({
            "sample_method": "euler",
            "sample_steps": family.steps,
            "guidance": { "txt_cfg": guidance },
        });
        if !family.sigmas.is_empty() {
            sampling["custom_sigmas"] = json!(family.sigmas);
        }
        if let Some(shift) = family.flow_shift {
            sampling["flow_shift"] = json!(shift);
        }
        json!({
            "prompt": prompt,
            "ref_images": from,
            "width": canvas.width,
            "height": canvas.height,
            "seed": canvas.seed,
            "batch_count": 1,
            "sample_params": sampling,
            "preview": "proj",
            "preview_interval": 1,
            "output_format": "png",
            // The file would carry the description wherever it is sent.
            "embed_image_metadata": false,
        })
    }

    /// Makes one picture, a PNG, from words alone or by changing the pictures `from` (`data:`
    /// URLs). `show` is told whenever it moves on. Dropping the future tells the server to stop.
    pub async fn draw(
        &self,
        prompt: &str,
        from: &[String],
        canvas: Canvas,
        mut show: impl FnMut(&Sketch),
    ) -> Result<Vec<u8>> {
        let answer = self.http.post(self.url("img_gen")).bearer_auth(&self.key).json(&self.order(prompt, from, canvas));
        let job = read(answer.send().await.map_err(|error| self.gone(error))?).await?;
        let id = job["id"].as_str().filter(|id| !id.is_empty() && !id.contains('/')).ok_or_else(unexpected)?;
        let mut running = Running { painter: self, id: Some(id.to_owned()) };
        let mut last = Sketch { stage: Stage::Loading, steps: None, preview: None };
        show(&last);
        let mut unanswered = 0;
        loop {
            tokio::time::sleep(POLL).await;
            if self.stopped.load(Ordering::Relaxed) {
                running.id = None;
                return Err(unloaded());
            }
            let job = match self.ask(&format!("jobs/{id}")).await {
                Ok(job) => job,
                // Busy for a moment; or gone, and its log says why.
                Err(Error::Http(error)) => {
                    // Nobody listens there any more, or an answer that is late.
                    unanswered += if error.is_connect() { LOST / 2 } else { 1 };
                    if unanswered < LOST {
                        continue;
                    }
                    running.id = None;
                    return Err(self.gone(error));
                }
                Err(error) => return Err(error),
            };
            unanswered = 0;
            match job["status"].as_str() {
                Some("completed") => {
                    running.id = None;
                    let picture = job["result"]["images"][0]["b64_json"].as_str().ok_or_else(unexpected)?;
                    return BASE64_STANDARD.decode(picture).map_err(|_| unexpected());
                }
                Some("failed" | "cancelled") => {
                    running.id = None;
                    return Err(failure(&job["error"]));
                }
                _ => {}
            }
            let sketch = sketch(&job, &last);
            if sketch != last {
                show(&sketch);
                last = sketch;
            }
        }
    }

    /// The server no longer answers: the end of its log says more than the network does.
    fn gone(&self, error: reqwest::Error) -> Error {
        if self.stopped.load(Ordering::Relaxed) {
            return unloaded();
        }
        let log = log_tail(&self.log_path);
        if log.is_empty() {
            return Error::Http(error);
        }
        Error::Picture(tr!(
            "the engine stopped:\n{log}",
            "le moteur s'est arrêté :\n{log}",
            "el motor se detuvo:\n{log}",
        ))
    }
}

/// A job at work: told to stop if nobody waits for it any more.
struct Running<'a> {
    painter: &'a Painter,
    id: Option<String>,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let Some(id) = self.id.take() else { return };
        let painter = self.painter;
        let cancel = painter.http.post(painter.url(&format!("jobs/{id}/cancel"))).bearer_auth(&painter.key).send();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = cancel.await;
            });
        }
    }
}

/// Where the job stands, from what it was before: stages may come in an order of their own.
fn sketch(job: &Value, before: &Sketch) -> Sketch {
    let progress = &job["progress"];
    let count = |name: &str| progress[name].as_u64().and_then(|n| u32::try_from(n).ok());
    let drew = matches!(before.stage, Stage::Drawing | Stage::Finishing);
    let stage = match progress["stage"].as_str() {
        Some("conditioning") => Stage::Reading,
        Some("sampling") => Stage::Drawing,
        Some("vae_decode" | "upscaling" | "encoding") => Stage::Finishing,
        _ if drew => Stage::Finishing,
        _ => Stage::Loading,
    };
    let steps = (stage == Stage::Drawing).then(|| count("completed").zip(count("total"))).flatten();
    let preview = job["preview"]["b64_json"].as_str().map(str::to_owned).or_else(|| before.preview.clone());
    Sketch { stage, steps, preview }
}

async fn read(answer: reqwest::Response) -> Result<Value> {
    let status = answer.status();
    if status.is_success() {
        return Ok(answer.json().await?);
    }
    let body: Value = answer.json().await.unwrap_or_default();
    Err(match &body["error"] {
        Value::Null => Error::Picture(status.to_string()),
        error => failure(error),
    })
}

/// `error` is a sentence, or `{ code, message }`.
fn failure(error: &Value) -> Error {
    if error["code"] == "out_of_memory" {
        return Error::Picture(tr!(
            "not enough memory for a picture of this size. Choose a smaller one, or a lighter version of the model.",
            "mémoire insuffisante pour une image de cette taille. Choisissez-en une plus petite, ou une version plus \
             légère du modèle.",
            "no hay memoria suficiente para una imagen de este tamaño. Elige una más pequeña o una versión más ligera \
             del modelo.",
        ));
    }
    match error.as_str().or_else(|| error["message"].as_str()).map(str::trim) {
        Some(message) if !message.is_empty() => Error::Picture(message.to_owned()),
        _ => unexpected(),
    }
}

fn unloaded() -> Error {
    Error::Picture(tr!(
        "the model was unloaded before the end",
        "le modèle a été déchargé avant la fin",
        "el modelo se descargó de la memoria antes del final",
    ))
}

fn unexpected() -> Error {
    Error::Picture(tr!("unexpected answer from the engine", "réponse inattendue du moteur", "respuesta inesperada del motor"))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    fn family(repo: &str) -> &'static Family {
        Family::of("", repo, None).unwrap()
    }

    fn setup(device: Device) -> PictureSetup {
        PictureSetup {
            model: "model.gguf".into(),
            encoder: "encoder.gguf".into(),
            eyes: None,
            decoder: "vae.safetensors".into(),
            family: family("Z-Image-Turbo"),
            device,
        }
    }

    #[test]
    fn the_command_line_names_the_three_files_and_keeps_the_key_out() {
        let line = |device, backend| {
            let (args, env) = arguments(&setup(device), backend, 4242, Path::new("a.key"));
            (args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" "), env.len())
        };
        let (auto, env) = line(Device::Auto, "cuda");
        assert_eq!(
            auto,
            "--diffusion-model model.gguf --llm encoder.gguf --vae vae.safetensors --api-key-file a.key \
             --listen-ip 127.0.0.1 --listen-port 4242 --no-media-view --eager-load"
        );
        assert_eq!(env, 0);
        let (cpu, env) = line(Device::Cpu, "cuda");
        assert!(cpu.ends_with("--backend cpu") && env == 2, "{cpu}");
        assert_eq!(line(Device::Cpu, "cpu").1, 0, "a build for the CPU alone needs no more");
        let sees = PictureSetup { eyes: Some("eyes.gguf".into()), ..setup(Device::Auto) };
        let (args, _) = arguments(&sees, "cuda", 4242, Path::new("a.key"));
        assert_eq!(&args[2..6], ["--llm", "encoder.gguf", "--llm_vision", "eyes.gguf"]);
    }

    /// Answers the requests with these bodies, in order, and tells what was asked.
    async fn script(answers: Vec<(u16, Value)>) -> (Painter, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            let mut answers = answers.into_iter();
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    request.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        if n == 0 { break } else { continue }
                    };
                    let length = head
                        .lines()
                        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok())
                        .unwrap_or(0);
                    if body.len() >= length || n == 0 {
                        break;
                    }
                }
                seen.lock().unwrap().push(String::from_utf8_lossy(&request).into_owned());
                let (status, body) = answers.next().unwrap_or((200, json!({ "status": "generating" })));
                let body = body.to_string();
                let _ = stream
                    .write_all(
                        format!(
                            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                             Connection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            }
        });
        let painter = Painter::new(base, "secret".into(), family("Qwen-Image-2.1-Turbo"), Path::new("no.log")).unwrap();
        (painter, asked)
    }

    const CANVAS: Canvas = Canvas { width: 1024, height: 768, seed: 7 };

    #[tokio::test]
    async fn a_picture_is_followed_to_its_end() {
        let at = |stage: &str, completed: Value, total: Value| {
            json!({ "status": "generating", "progress": { "stage": stage, "completed": completed, "total": total } })
        };
        let mut drawing = at("sampling", json!(3), json!(8));
        drawing["preview"] = json!({ "b64_json": "cm91Z2g=" });
        let (painter, asked) = script(vec![
            (202, json!({ "id": "job_1", "status": "queued" })),
            (200, at("conditioning", Value::Null, Value::Null)),
            (200, drawing),
            (200, at("vae_decode", Value::Null, Value::Null)),
            (200, json!({ "status": "completed", "result": { "images": [{ "b64_json": "cGljdHVyZQ==" }] } })),
        ])
        .await;
        let mut seen = Vec::new();
        let from = ["data:image/png;base64,QQ==".to_owned()];
        let picture = painter.draw("a lighthouse", &from, CANVAS, |s| seen.push(s.clone())).await.unwrap();
        assert_eq!(picture, b"picture");
        let stages: Vec<_> = seen.iter().map(|s| (s.stage, s.steps, s.preview.is_some())).collect();
        assert_eq!(
            stages,
            [
                (Stage::Loading, None, false),
                (Stage::Reading, None, false),
                (Stage::Drawing, Some((3, 8)), true),
                (Stage::Finishing, None, true),
            ]
        );
        let asked = asked.lock().unwrap();
        let (head, body) = asked[0].split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /sdcpp/v1/img_gen") && head.to_lowercase().contains("authorization: bearer secret"));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!((&body["prompt"], &body["seed"], &body["height"]), (&json!("a lighthouse"), &json!(7), &json!(768)));
        assert_eq!(body["sample_params"]["sample_steps"], 8);
        assert_eq!(body["sample_params"]["custom_sigmas"].as_array().unwrap().len(), 9);
        assert_eq!((&body["embed_image_metadata"], &body["ref_images"]), (&json!(false), &json!(from)));
        assert!(asked[1].starts_with("GET /sdcpp/v1/jobs/job_1 "));
        assert_eq!(asked.len(), 5, "a finished picture isn't cancelled");
    }

    #[test]
    fn a_change_has_a_guidance_of_its_own() {
        let family = Family::of("", "Qwen-Image-2.1", None).unwrap();
        let painter = Painter::new(String::new(), String::new(), family, Path::new("sd.log")).unwrap();
        let guidance = |from: &[String]| {
            painter.order("make it night", from, CANVAS)["sample_params"]["guidance"]["txt_cfg"].as_f64()
        };
        assert_eq!((guidance(&[]), guidance(&["data:".into()])), (Some(5.0), Some(2.5)));
    }

    #[tokio::test]
    async fn failures_say_why() {
        let started = || (202, json!({ "id": "job_1" }));
        let failed = |error: Value| (200, json!({ "status": "failed", "error": error }));
        for (answers, said) in [
            (vec![(400, json!({ "error": "width must be a multiple of 32" }))], "width must be a multiple of 32"),
            (vec![started(), failed(json!({ "code": "x", "message": "bad weights" }))], "bad weights"),
            (vec![started(), failed(json!({ "code": "out_of_memory", "message": "…" }))], "not enough memory"),
            (vec![started(), failed(Value::Null)], "unexpected answer"),
            (vec![(200, json!({}))], "unexpected answer"),
        ] {
            let (painter, _) = script(answers).await;
            let error = painter.draw("a lighthouse", &[], CANVAS, |_| {}).await.unwrap_err().to_string();
            assert!(error.contains(said), "{error}");
        }
    }

    #[tokio::test]
    async fn unloading_the_model_ends_its_picture() {
        let (painter, asked) = script(vec![(202, json!({ "id": "job_3" }))]).await;
        let stopped = painter.stopped.clone();
        let unload = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            stopped.store(true, Ordering::Relaxed);
        };
        let (error, ()) = tokio::join!(painter.draw("a lighthouse", &[], CANVAS, |_| {}), unload);
        assert!(error.unwrap_err().to_string().contains("unloaded before the end"));
        assert!(!asked.lock().unwrap().iter().any(|request| request.contains("/cancel")), "nobody left to tell");
    }

    #[tokio::test]
    async fn giving_up_stops_the_server() {
        let (painter, asked) = script(vec![(202, json!({ "id": "job_9" }))]).await;
        let drawing = painter.draw("a lighthouse", &[], CANVAS, |_| {});
        assert!(tokio::time::timeout(Duration::from_millis(900), drawing).await.is_err());
        for _ in 0..100 {
            if asked.lock().unwrap().iter().any(|r| r.starts_with("POST /sdcpp/v1/jobs/job_9/cancel ")) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("not told to stop: {:?}", asked.lock().unwrap());
    }
}
