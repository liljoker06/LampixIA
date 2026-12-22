use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use djinio_core::{RuntimeId, Store};
use djinio_hardware::{Device, Hardware};
use djinio_hub::{ModelDetail, ModelKind};
use djinio_inference::Endpoint;
use djinio_llama::{Builds, Library, LlamaCpp, LlamaServer, Painter, PictureServer, PinnedEngine};
use djinio_runtime::Engines;
use djinio_web::Web;
use serde::Serialize;
use tokio::sync::Notify;

use crate::{approvals::Approvals, background::Background, compact::Known, secrets, tasks::Tasks, voice::Voice};

/// How long a model page or the llama.cpp release list stays cached.
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// The model Djinio's built-in server is serving.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub model_id: String,
    pub alias: String,
    /// What it makes: text or pictures.
    pub kind: ModelKind,
    pub device: Device,
    /// 0 for an image model.
    pub context: u32,
    pub gpu_layers: u32,
    pub port: u16,
    /// Whether it can look at the pictures joined to a message.
    pub sees: bool,
}

/// The built-in server at work: one model at a time, whatever it makes.
pub enum Server {
    Text(LlamaServer),
    Pictures(PictureServer),
}

impl Server {
    pub fn engine(&self) -> RuntimeId {
        match self {
            Self::Text(_) => RuntimeId::LlamaCpp,
            Self::Pictures(_) => RuntimeId::StableDiffusionCpp,
        }
    }

    pub fn is_alive(&mut self) -> bool {
        match self {
            Self::Text(server) => server.is_alive(),
            Self::Pictures(server) => server.is_alive(),
        }
    }

    pub async fn stop(self) -> djinio_llama::Result<()> {
        match self {
            Self::Text(server) => server.stop().await,
            Self::Pictures(server) => server.stop().await,
        }
    }
}

/// What the built-in server serves.
pub struct Loaded {
    pub info: ServerInfo,
    pub endpoint: Endpoint,
    /// What makes the pictures, with an image model.
    pub painter: Option<Painter>,
    /// The installed models whose files it reads: the model itself, and its pieces.
    pub files_of: Vec<String>,
    /// The model came with the file to read pictures, but the engine could not use it.
    pub sight_failed: bool,
}

/// The Hugging Face token, read from the keychain once, and whose account it is.
#[derive(Default)]
pub struct HfAuth {
    pub loaded: bool,
    pub token: Option<String>,
    pub user: Option<String>,
}

/// Shared application state, managed by Tauri.
///
/// Std locks are never held across an `.await`, and never nested store-then-runs.
/// `server` is an async lock: loading a model holds it while the server starts.
pub struct AppState {
    store: Mutex<Store>,
    /// Generations in progress, by thread id. Notifying the handle stops the run.
    runs: Mutex<HashMap<String, Arc<Notify>>>,
    pub http: reqwest::Client,
    pub data_dir: PathBuf,
    hardware: Mutex<Option<Hardware>>,
    details: Mutex<HashMap<String, (Instant, ModelDetail)>>,
    builds: Mutex<Option<(Instant, Builds)>>,
    pub tasks: Tasks,
    pub engines: Engines,
    pub llama: LlamaCpp,
    /// The engine of the image models.
    pub sd: PinnedEngine,
    /// The engine that writes down what is dictated.
    pub whisper: PinnedEngine,
    pub voice: Voice,
    pub library: Library,
    pub server: tokio::sync::Mutex<Option<Server>>,
    /// What `server` serves, readable without waiting for a model to load.
    loaded: Mutex<Option<Loaded>>,
    hf: Mutex<HfAuth>,
    /// Web search and page reading for the model's tools.
    pub web: Web,
    /// Models whose server refused tools during this session, by endpoint id and name.
    no_tools: Mutex<HashSet<(String, String)>>,
    /// The same for pictures.
    blind: Mutex<HashSet<(String, String)>>,
    /// What this session learned of each model's context, by endpoint id and name.
    contexts: Mutex<HashMap<(String, String), Known>>,
    /// Changes to project files waiting for the user's decision.
    pub approvals: Approvals,
    /// The commands that go on once their answer moved on.
    pub background: Background,
}

impl AppState {
    pub fn new(store: Store, data_dir: PathBuf) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .user_agent(concat!("Djinio/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            store: Mutex::new(store),
            runs: Mutex::default(),
            engines: Engines::new(http.clone(), data_dir.clone()),
            llama: LlamaCpp::new(http.clone(), &data_dir),
            sd: PinnedEngine::pictures(http.clone(), &data_dir),
            whisper: PinnedEngine::dictation(http.clone(), &data_dir),
            voice: Voice::default(),
            library: crate::storage::library(&data_dir),
            http,
            data_dir,
            hardware: Mutex::default(),
            details: Mutex::default(),
            builds: Mutex::default(),
            tasks: Tasks::default(),
            server: tokio::sync::Mutex::default(),
            loaded: Mutex::default(),
            hf: Mutex::default(),
            // Search engines and sites see who is asking: the app, honestly named.
            web: Web::new(concat!(
                "Djinio/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/liljoker06/djinio)"
            ))?,
            no_tools: Mutex::default(),
            blind: Mutex::default(),
            contexts: Mutex::default(),
            approvals: Approvals::default(),
            background: Background::default(),
        })
    }

    /// Remembers that this model's server refused tools, so the next answers skip them.
    pub fn forget_tools(&self, endpoint_id: &str, model: &str) {
        lock(&self.no_tools).insert((endpoint_id.to_owned(), model.to_owned()));
    }

    pub fn can_use_tools(&self, endpoint_id: &str, model: &str) -> bool {
        !lock(&self.no_tools).contains(&(endpoint_id.to_owned(), model.to_owned()))
    }

    /// Remembers that this model's server refused pictures.
    pub fn forget_sight(&self, endpoint_id: &str, model: &str) {
        lock(&self.blind).insert((endpoint_id.to_owned(), model.to_owned()));
    }

    pub fn is_blind(&self, endpoint_id: &str, model: &str) -> bool {
        lock(&self.blind).contains(&(endpoint_id.to_owned(), model.to_owned()))
    }

    pub fn known_context(&self, endpoint_id: &str, model: &str) -> Known {
        lock(&self.contexts).get(&(endpoint_id.to_owned(), model.to_owned())).copied().unwrap_or_default()
    }

    pub fn learn_context(&self, endpoint_id: &str, model: &str, learn: impl FnOnce(&mut Known)) {
        learn(lock(&self.contexts).entry((endpoint_id.to_owned(), model.to_owned())).or_default());
    }

    /// The context size of the built-in server, when it is the one behind this endpoint.
    pub fn context_of(&self, endpoint_id: &str) -> Option<u32> {
        self.loaded().as_ref().filter(|loaded| loaded.endpoint.id == endpoint_id).map(|loaded| loaded.info.context)
    }

    /// A poisoned lock is recovered: the data itself is still consistent.
    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    pub fn runs(&self) -> MutexGuard<'_, HashMap<String, Arc<Notify>>> {
        lock(&self.runs)
    }

    pub fn loaded(&self) -> MutexGuard<'_, Option<Loaded>> {
        lock(&self.loaded)
    }

    pub fn hf(&self) -> MutexGuard<'_, HfAuth> {
        lock(&self.hf)
    }

    /// The Hugging Face token for gated models, read from the keychain on first use.
    /// A keychain failure means "no token": anonymous access still works.
    pub async fn hf_token(&self) -> Option<String> {
        {
            let hf = self.hf();
            if hf.loaded {
                return hf.token.clone();
            }
        }
        match tauri::async_runtime::spawn_blocking(secrets::hf_token).await {
            Ok(Ok(token)) => {
                let mut hf = self.hf();
                hf.loaded = true;
                hf.token = token.clone();
                token
            }
            Ok(Err(error)) => {
                eprintln!("djinio: keychain unavailable: {error}");
                None
            }
            Err(error) => {
                eprintln!("djinio: keychain read failed: {error}");
                None
            }
        }
    }

    /// Forgets the cached model pages: they may change with another token.
    pub fn forget_details(&self) {
        lock(&self.details).clear();
    }

    /// The machine's hardware, detected once; `refresh` measures free memory again.
    pub async fn hardware(&self, refresh: bool) -> anyhow::Result<Hardware> {
        if !refresh && let Some(hw) = lock(&self.hardware).clone() {
            return Ok(hw);
        }
        let hw = tauri::async_runtime::spawn_blocking(Hardware::detect).await?;
        *lock(&self.hardware) = Some(hw.clone());
        Ok(hw)
    }

    /// A model page from Hugging Face, cached a few minutes.
    pub async fn model_detail(&self, repo: &str) -> anyhow::Result<ModelDetail> {
        if let Some((at, detail)) = lock(&self.details).get(repo)
            && at.elapsed() < CACHE_TTL
        {
            return Ok(detail.clone());
        }
        let token = self.hf_token().await;
        let detail = djinio_hub::model_detail(&self.http, repo, token.as_deref()).await?;
        let mut details = lock(&self.details);
        details.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        details.insert(repo.to_owned(), (Instant::now(), detail.clone()));
        Ok(detail)
    }

    /// The llama.cpp builds of the latest release, cached a few minutes
    /// (the GitHub API allows 60 anonymous calls an hour).
    pub async fn llama_builds(&self, hw: &Hardware) -> anyhow::Result<Builds> {
        if let Some((at, builds)) = lock(&self.builds).as_ref()
            && at.elapsed() < CACHE_TTL
        {
            return Ok(builds.clone());
        }
        let builds = self.llama.variants(hw).await?;
        *lock(&self.builds) = Some((Instant::now(), builds.clone()));
        Ok(builds)
    }

    /// Forgets the cached release list, after an install or an update.
    pub fn forget_builds(&self) {
        *lock(&self.builds) = None;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
