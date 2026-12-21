//! Runs `llama-server` on a local model: an OpenAI-compatible API on 127.0.0.1.
//! The process belongs to the `LlamaServer` value and dies with it.

use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use djinio_hardware::Device;
use djinio_i18n::tr;
use djinio_shell::Tree;

use crate::{Error, InstalledBuild, Result, creating, io_err, llamacpp::NAME};

/// Time to get any HTTP answer: a server that never listens is broken.
const STARTUP: Duration = Duration::from_secs(120);
/// Time to finish loading once it answers "loading" (big models from a slow disk).
const LOADING: Duration = Duration::from_secs(600);
/// All layers: llama.cpp caps it at the model's layer count.
const ALL_LAYERS: u32 = 999;

#[derive(Debug, Clone, PartialEq)]
pub struct ServerOptions {
    /// The GGUF file (the first part of a split model).
    pub model_path: PathBuf,
    /// Model name in the API (`"model"` of the requests).
    pub alias: String,
    /// Context size in tokens.
    pub context: u32,
    pub device: Device,
    /// Layers on the GPU (`Fit::gpu_layers`); `None` = all. Ignored for `Device::Cpu`.
    pub gpu_layers: Option<u32>,
    /// CPU threads; `None` lets llama.cpp choose (the physical cores).
    pub threads: Option<u32>,
    /// What the model looks at pictures with.
    pub eyes: Option<Eyes>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Eyes {
    /// The "mmproj" file.
    pub path: PathBuf,
    /// Else on the CPU: slower to read a picture, but the GPU keeps its memory for the model.
    /// Ignored for `Device::Cpu`.
    pub on_gpu: bool,
}

/// Flags of the installed `llama-server`, read once from `--help`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Caps {
    /// `--device none` disables offloading entirely.
    pub device_flag: bool,
    pub no_webui: bool,
    pub no_kv_offload: bool,
    pub no_op_offload: bool,
    /// `-lv`: level 4 logs where each layer and buffer went (CPU or which GPU).
    pub verbosity: bool,
    /// It can read pictures, with the model's projector.
    pub mmproj: bool,
}

impl Caps {
    fn from_help(help: &str) -> Self {
        Self {
            device_flag: help.contains("--device"),
            no_webui: help.contains("--no-webui"),
            no_kv_offload: help.contains("--no-kv-offload"),
            no_op_offload: help.contains("--no-op-offload"),
            verbosity: help.contains("--log-verbosity"),
            mmproj: help.contains("--mmproj ") && help.contains("--no-mmproj-offload"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Launch {
    pub args: Vec<OsString>,
    pub env: Vec<(&'static str, String)>,
    pub gpu_layers: u32,
    pub sees: bool,
}

/// The command line for `opts`. `Device::Cpu` (or a CPU-only build) never touches the
/// GPU: no layer, no KV cache and no operation offloaded, and the GPUs hidden.
pub(crate) fn launch(opts: &ServerOptions, backend: &str, port: u16, caps: Caps) -> Launch {
    let gpu_build = backend != "cpu";
    let cpu_only = opts.device == Device::Cpu || !gpu_build;
    let gpu_layers = if cpu_only { 0 } else { opts.gpu_layers.unwrap_or(ALL_LAYERS) };

    let mut args: Vec<OsString> = vec!["-m".into(), opts.model_path.clone().into_os_string()];
    let eyes = opts.eyes.as_ref().filter(|_| caps.mmproj);
    if let Some(eyes) = eyes {
        args.extend(["--mmproj".into(), eyes.path.clone().into_os_string()]);
        if cpu_only || !eyes.on_gpu {
            args.push("--no-mmproj-offload".into());
        }
    }
    let mut push = |items: &[&str]| args.extend(items.iter().map(OsString::from));
    let port = port.to_string();
    let context = opts.context.to_string();
    let layers = gpu_layers.to_string();
    push(&["--host", "127.0.0.1", "--port", &port, "-c", &context, "--alias", &opts.alias, "--jinja"]);
    push(&["-ngl", &layers]);
    if let Some(threads) = opts.threads {
        push(&["-t", &threads.to_string()]);
    }
    if caps.no_webui {
        push(&["--no-webui"]);
    }
    if caps.verbosity {
        push(&["-lv", "4"]);
    }

    let mut env = Vec::new();
    if cpu_only && gpu_build {
        if caps.device_flag {
            push(&["--device", "none"]);
        }
        if caps.no_kv_offload {
            push(&["--no-kv-offload"]);
        }
        if caps.no_op_offload {
            push(&["--no-op-offload"]);
        }
        for var in ["CUDA_VISIBLE_DEVICES", "HIP_VISIBLE_DEVICES"] {
            env.push((var, "-1".to_owned()));
        }
    }
    Launch { args, env, gpu_layers, sees: eyes.is_some() }
}

/// The process of a server. It ends with the app even when the app crashes or is killed: on
/// Windows, where the system sees to it.
pub(crate) struct Engine {
    child: tokio::process::Child,
    _tree: Option<Tree>,
}

impl Engine {
    /// How it ended, if it did.
    pub fn ended(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Tells it to end, without waiting.
    pub fn kill(&mut self) {
        let _ = self.child.start_kill();
    }

    pub async fn end(mut self, name: &str) -> Result<()> {
        self.kill();
        match tokio::time::timeout(Duration::from_secs(10), self.child.wait()).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => {
                let context = tr!(
                    "stopping the {name} server",
                    "arrêt du serveur {name}",
                    "al detener el servidor de {name}",
                );
                Err(Error::Io { context, source: e })
            }
            Err(_) => Err(Error::Invalid(tr!(
                "the {name} server does not stop",
                "le serveur {name} ne s'arrête pas",
                "el servidor de {name} no se detiene",
            ))),
        }
    }
}

pub struct LlamaServer {
    engine: Engine,
    port: u16,
    options: ServerOptions,
    gpu_layers: u32,
    sees: bool,
    log_path: PathBuf,
}

impl LlamaServer {
    /// Starts the server and waits until the model is loaded and answers.
    pub async fn start(build: &InstalledBuild, options: ServerOptions, log_path: &Path) -> Result<LlamaServer> {
        if !options.model_path.is_file() {
            let path = options.model_path.display();
            return Err(Error::Invalid(tr!(
                "model not found: {path}",
                "modèle introuvable : {path}",
                "modelo no encontrado: {path}",
            )));
        }
        let caps = caps(&build.server).await;
        let port = free_port()?;
        let plan = launch(&options, &build.backend, port, caps);

        let engine = spawn(build, &plan.args, &plan.env, log_path)?;
        let Launch { gpu_layers, sees, .. } = plan;
        let mut server = LlamaServer { engine, port, options, gpu_layers, sees, log_path: log_path.to_owned() };
        server.wait_ready().await?;
        Ok(server)
    }

    async fn wait_ready(&mut self) -> Result<()> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(Error::Http)?;
        let url = format!("http://127.0.0.1:{}/health", self.port);
        let started = Instant::now();
        let mut answered = false;
        loop {
            if let Some(status) = self.engine.ended() {
                let log = log_tail(&self.log_path);
                return Err(match unknown_architecture(&log) {
                    Some(name) => Error::UnknownArchitecture(name.to_owned()),
                    None => Error::ServerExited { engine: NAME, status: status.to_string(), log },
                });
            }
            match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => return Ok(()),
                Ok(_) => answered = true, // 503 while the model loads
                Err(_) => {}
            }
            let limit = if answered { LOADING } else { STARTUP };
            if started.elapsed() > limit {
                self.engine.kill();
                return Err(Error::ServerTimeout { engine: NAME, seconds: limit.as_secs(), log: log_tail(&self.log_path) });
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// OpenAI-compatible base URL.
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    pub fn options(&self) -> &ServerOptions {
        &self.options
    }

    /// What was passed to `-ngl` (0 on the CPU).
    pub fn gpu_layers(&self) -> u32 {
        self.gpu_layers
    }

    /// Whether it can look at pictures.
    pub fn sees(&self) -> bool {
        self.sees
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    pub fn is_alive(&mut self) -> bool {
        self.engine.is_alive()
    }

    pub async fn stop(self) -> Result<()> {
        self.engine.end(NAME).await
    }
}

/// Starts the server of a build, its output going to the file `log_path`.
pub(crate) fn spawn(
    build: &InstalledBuild,
    args: &[OsString],
    env: &[(&'static str, String)],
    log_path: &Path,
) -> Result<Engine> {
    spawn_in(&build.dir, build, args, env, log_path)
}

/// The same, from the folder `dir`.
pub(crate) fn spawn_in(
    dir: &Path,
    build: &InstalledBuild,
    args: &[OsString],
    env: &[(&'static str, String)],
    log_path: &Path,
) -> Result<Engine> {
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(io_err(creating(parent)))?;
    }
    let log = std::fs::File::create(log_path).map_err(io_err(creating(log_path)))?;
    let log_err = log.try_clone().map_err(io_err(tr!("server log", "journal du serveur", "registro del servidor")))?;

    let mut command = tokio::process::Command::new(&build.server);
    command
        .args(args)
        .envs(env.iter().map(|(k, v)| (*k, v)))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .kill_on_drop(true);
    #[cfg(target_os = "linux")]
    {
        let mut paths =
            std::env::split_paths(&std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default()).collect::<Vec<_>>();
        if let Some(dir) = build.server.parent() {
            paths.insert(0, dir.to_path_buf());
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            command.env("LD_LIBRARY_PATH", joined);
        }
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    command.process_group(0);
    let exe = build.server.display();
    let child = command.spawn().map_err(io_err(tr!("starting {exe}", "lancement de {exe}", "al iniciar {exe}")))?;
    // Not held, it still works, and ends when the app closes as it should.
    let _tree = Tree::hold(&child).ok();
    Ok(Engine { child, _tree })
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn free_port() -> Result<u16> {
    let context = || tr!("looking for a free port", "recherche d'un port libre", "al buscar un puerto libre");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(io_err(context()))?;
    listener.local_addr().map(|a| a.port()).map_err(io_err(context()))
}

/// Reads `--help` once per executable (a GPU build takes a moment to load its backend).
async fn caps(server: &Path) -> Caps {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Caps>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(caps) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(server) {
        return *caps;
    }
    let mut command = tokio::process::Command::new(server);
    command.arg("--help").stdin(Stdio::null()).kill_on_drop(true);
    if let Some(dir) = server.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let caps = match tokio::time::timeout(Duration::from_secs(30), command.output()).await {
        Ok(Ok(output)) => {
            let mut help = String::from_utf8_lossy(&output.stdout).into_owned();
            help.push_str(&String::from_utf8_lossy(&output.stderr));
            Caps::from_help(&help)
        }
        _ => Caps::default(),
    };
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(server.to_owned(), caps);
    caps
}

/// `error loading model: unknown model architecture: 'qwen_image21'`
fn unknown_architecture(log: &str) -> Option<&str> {
    let (_, rest) = log.split_once("unknown model architecture: '")?;
    rest.split_once('\'').map(|(name, _)| name)
}

/// The last lines of the server log, for error messages.
pub(crate) fn log_tail(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    let start = bytes.len().saturating_sub(4096);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(15)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(device: Device, gpu_layers: Option<u32>) -> ServerOptions {
        ServerOptions {
            model_path: PathBuf::from("models").join("tiny.gguf"),
            alias: "tiny".into(),
            context: 4096,
            device,
            gpu_layers,
            threads: None,
            eyes: None,
        }
    }

    fn args(launch: &Launch) -> Vec<String> {
        launch.args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str())
    }

    const CAPS: Caps = Caps {
        device_flag: true,
        no_webui: true,
        no_kv_offload: true,
        no_op_offload: true,
        verbosity: true,
        mmproj: true,
    };

    #[test]
    fn cpu_mode_keeps_the_gpu_out() {
        let launch = launch(&options(Device::Cpu, Some(20)), "vulkan", 8181, CAPS);
        let args = args(&launch);
        assert_eq!(launch.gpu_layers, 0);
        assert_eq!(after(&args, "-ngl"), Some("0"));
        assert_eq!(after(&args, "--device"), Some("none"));
        assert!(args.contains(&"--no-kv-offload".to_owned()) && args.contains(&"--no-op-offload".to_owned()));
        assert!(launch.env.contains(&("CUDA_VISIBLE_DEVICES", "-1".to_owned())));
        assert_eq!(after(&args, "--host"), Some("127.0.0.1"));
        assert_eq!(after(&args, "--port"), Some("8181"));
        assert_eq!(after(&args, "-c"), Some("4096"));
        assert_eq!(after(&args, "--alias"), Some("tiny"));
        assert!(args.contains(&"--no-webui".to_owned()) && args.contains(&"--jinja".to_owned()));
        assert_eq!(after(&args, "-t"), None, "llama.cpp picks the threads");
        assert_eq!(after(&args, "-lv"), Some("4"));
    }

    #[test]
    fn gpu_mode_offloads_the_layers_that_fit() {
        let launch = launch(&options(Device::Gpu, Some(20)), "cuda", 8181, CAPS);
        let args = args(&launch);
        assert_eq!(launch.gpu_layers, 20);
        assert_eq!(after(&args, "-ngl"), Some("20"));
        assert_eq!(after(&args, "--device"), None);
        assert!(launch.env.is_empty());

        let all = super::launch(&ServerOptions { threads: Some(6), ..options(Device::Auto, None) }, "vulkan", 1, CAPS);
        assert_eq!(all.gpu_layers, 999);
        assert_eq!(after(&self::args(&all), "-t"), Some("6"));
    }

    #[test]
    fn a_model_sees_with_its_projector_where_there_is_room() {
        let with = |device, on_gpu, caps| {
            let eyes = Some(Eyes { path: "mmproj.gguf".into(), on_gpu });
            let launch = launch(&ServerOptions { eyes, ..options(device, None) }, "cuda", 1, caps);
            let args = args(&launch);
            (after(&args, "--mmproj").map(str::to_owned), args.contains(&"--no-mmproj-offload".to_owned()), launch.sees)
        };
        let file = || Some("mmproj.gguf".to_owned());
        assert_eq!(with(Device::Auto, true, CAPS), (file(), false, true));
        assert_eq!(with(Device::Auto, false, CAPS), (file(), true, true));
        assert_eq!(with(Device::Cpu, true, CAPS), (file(), true, true), "the GPU stays out");
        assert_eq!(with(Device::Auto, true, Caps::default()), (None, false, false), "a build too old to see");
        assert!(!launch(&options(Device::Auto, None), "cuda", 1, CAPS).sees);
    }

    #[test]
    fn a_cpu_build_never_claims_gpu_layers() {
        let launch = launch(&options(Device::Gpu, None), "cpu", 1, Caps::default());
        let args = args(&launch);
        assert_eq!(launch.gpu_layers, 0);
        assert_eq!(after(&args, "-ngl"), Some("0"));
        assert!(!args.contains(&"--no-webui".to_owned()), "old builds without the flag");
        assert!(!args.contains(&"--device".to_owned()));
    }

    #[test]
    fn caps_come_from_the_help_text() {
        let help = "-dev,  --device <dev1,dev2,..>  …\n--ui,  --webui, --no-ui, --no-webui  …\n\
                    -kvo,  --kv-offload, -nkvo, --no-kv-offload\n--op-offload, --no-op-offload\n\
                    -lv,   --verbosity, --log-verbosity N\n-mm,   --mmproj FILE\n\
                    --mmproj-offload, --no-mmproj-offload";
        assert_eq!(Caps::from_help(help), CAPS);
        assert_eq!(Caps::from_help("usage: llama-server"), Caps::default());
    }

    #[test]
    fn an_architecture_llama_cpp_does_not_know_is_named() {
        let log = "0.00.196.260 E llama_model_load: error loading model: unknown model architecture: 'qwen_image21'\n\
                   0.00.196.260 E llama_model_load_from_file_impl: failed to load model";
        assert_eq!(unknown_architecture(log), Some("qwen_image21"));
        assert_eq!(unknown_architecture("failed to load model"), None);
    }

    #[test]
    fn log_tail_keeps_the_last_lines() {
        let dir = crate::testutil::temp_dir("server-log");
        let path = dir.join("server.log");
        let text: String = (0..40).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, text).unwrap();
        let tail = log_tail(&path);
        assert!(tail.starts_with("line 25") && tail.ends_with("line 39"), "{tail}");
    }

    #[tokio::test]
    async fn start_fails_fast_on_a_missing_model() {
        let build = InstalledBuild {
            tag: "b1".into(),
            variant: "cpu".into(),
            backend: "cpu".into(),
            dir: ".".into(),
            server: "missing-server".into(),
        };
        let error = LlamaServer::start(&build, options(Device::Cpu, None), Path::new("unused.log"))
            .await
            .err()
            .unwrap();
        assert!(matches!(error, Error::Invalid(_)), "{error}");
    }
}
