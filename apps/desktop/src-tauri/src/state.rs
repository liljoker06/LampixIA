use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use lampix_core::Store;
use tokio::sync::Notify;

/// Shared application state, managed by Tauri.
///
/// Locks are never held across an `.await`, and never nested store-then-runs.
pub struct AppState {
    store: Mutex<Store>,
    /// Generations in progress, by thread id. Notifying the handle stops the run.
    runs: Mutex<HashMap<String, Arc<Notify>>>,
    pub http: reqwest::Client,
}

impl AppState {
    pub fn new(store: Store) -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .user_agent(concat!("LampixIA/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self { store: Mutex::new(store), runs: Mutex::default(), http })
    }

    /// A poisoned lock is recovered: the data itself is still consistent.
    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn runs(&self) -> MutexGuard<'_, HashMap<String, Arc<Notify>>> {
        self.runs.lock().unwrap_or_else(|e| e.into_inner())
    }
}
