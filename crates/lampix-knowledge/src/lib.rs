//! What Djinio's public pipeline publishes every day, as static files: the
//! versions and support dates of software products (from endoflife.date), and a
//! curated catalog of open-weight GGUF models.
//!
//! Models are frozen at their training cutoff: the versions file lets them check a
//! release or an end-of-life date offline instead of guessing. The catalog gives
//! the hub a short list of models worth trying, with what they can do.
//!
//! Both files are listed in a small `manifest.json` with their size and SHA-256. A
//! file is used only once it matches both, and replaces the previous one in a
//! single rename: an interrupted or tampered download never leaves a half-written
//! file in use, and the previous version stays until the new one is verified.

mod catalog;
mod fetch;
#[cfg(test)]
mod flows;
mod manifest;
mod store;
#[cfg(test)]
mod testutil;
mod versions;

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, RwLock},
    time::Duration,
};


use lampix_core::{Cancel, Progress};
use lampix_i18n::tr;
use serde::Serialize;
use url::Url;

pub use catalog::{Capabilities, Catalog, CatalogLicense, CatalogModel};
/// The day a status is computed for (re-exported so callers need no chrono of their own).
pub use chrono::NaiveDate;
pub use manifest::{FileEntry, Manifest, ManifestFiles, SourceInfo};
pub use versions::{Cycle, ProductRef, ProductVersions, Release, Status, VersionsFile, VersionsProduct};

/// Where the project's pipeline publishes the files (GitHub Pages). Mirrors and
/// self-hosted copies replace it in the app's settings.
pub const DEFAULT_BASE_URL: &str = "https://liljoker06.github.io/LampixIA/data/v1/";

/// The format of the manifest and its files this version reads.
pub const SCHEMA: u32 = 1;

/// The largest versions file accepted (today's is well under a megabyte).
const MAX_VERSIONS_BYTES: u64 = 32 * 1024 * 1024;
/// The largest catalog accepted.
const MAX_CATALOG_BYTES: u64 = 16 * 1024 * 1024;
/// The manifest is a few hundred bytes.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// For the whole manifest request.
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(20);
/// A download fails after this long without receiving anything.
const STALL: Duration = Duration::from_secs(30);

/// Errors are shown to the user, in the language of the moment they are displayed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The network failed: DNS, connection, TLS, a body cut short…
    Http(#[from] reqwest::Error),
    Status { url: String, status: u16 },
    /// Nothing arrived for [`STALL`].
    Stalled,
    /// The manifest or a file uses a format this version cannot read.
    Schema { found: u32 },
    /// Unreadable JSON, a missing field, a path that leaves the base address…
    Invalid { what: &'static str, reason: String },
    /// The manifest lists no such file.
    Missing { what: &'static str },
    /// The file is not the one the manifest describes.
    Integrity { what: &'static str },
    TooLarge { what: &'static str },
    NotInstalled,
    /// Another download of the same file is running.
    Busy,
    Cancelled,
    Io { path: PathBuf, source: std::io::Error },
}

/// Which file an error is about, in words.
fn what_name(what: &str) -> String {
    match what {
        "manifest" => tr!("the manifest", "le manifeste", "el manifiesto"),
        "versions" => tr!("the versions file", "le fichier des versions", "el archivo de versiones"),
        "catalog" => tr!("the model catalog", "le catalogue de modèles", "el catálogo de modelos"),
        other => other.to_owned(),
    }
}

/// "of the versions file", with the contraction French and Spanish make ("du", "del").
fn of_name(what: &str) -> String {
    match what {
        "manifest" => tr!("of the manifest", "du manifeste", "del manifiesto"),
        "versions" => tr!("of the versions file", "du fichier des versions", "del archivo de versiones"),
        "catalog" => tr!("of the model catalog", "du catalogue de modèles", "del catálogo de modelos"),
        other => other.to_owned(),
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Http(error) => tr!(
                "Couldn't reach the Djinio data server: {error}",
                "Impossible de joindre le serveur de données de Djinio : {error}",
                "No se puede conectar con el servidor de datos de Djinio: {error}",
            ),
            Self::Status { url, status } => tr!(
                "{url} answered {status}.",
                "{url} a répondu {status}.",
                "{url} respondió {status}.",
            ),
            Self::Stalled => tr!(
                "The download stopped receiving data: try again later.",
                "Le téléchargement ne reçoit plus rien : réessayez plus tard.",
                "La descarga dejó de recibir datos: vuelve a intentarlo más tarde.",
            ),
            Self::Schema { found } => tr!(
                "The published data uses format {found}, which this version of Djinio can't read: update Djinio.",
                "Les données publiées utilisent le format {found}, que cette version de Djinio ne sait pas lire : mettez Djinio à jour.",
                "Los datos publicados usan el formato {found}, que esta versión de Djinio no sabe leer: actualiza Djinio.",
            ),
            Self::Invalid { what, reason } => {
                let what = what_name(what);
                tr!(
                    "Can't read {what}: {reason}",
                    "Impossible de lire {what} : {reason}",
                    "No se puede leer {what}: {reason}",
                )
            }
            Self::Missing { what } => {
                let what = what_name(what);
                tr!(
                    "The manifest doesn't list {what}.",
                    "Le manifeste ne mentionne pas {what}.",
                    "El manifiesto no incluye {what}.",
                )
            }
            Self::Integrity { what } => {
                let of = of_name(what);
                tr!(
                    "The download {of} is damaged (its size or SHA-256 doesn't match the manifest): it was discarded, and the copy already installed is kept.",
                    "Le téléchargement {of} est abîmé (sa taille ou son SHA-256 ne correspond pas au manifeste) : il a été écarté, et la copie déjà installée est conservée.",
                    "La descarga {of} está dañada (su tamaño o su SHA-256 no coincide con el manifiesto): se descartó y se conserva la copia ya instalada.",
                )
            }
            Self::TooLarge { what } => {
                let what = what_name(what);
                tr!(
                    "{what} is larger than expected: it was not downloaded.",
                    "{what} est plus gros que prévu : il n'a pas été téléchargé.",
                    "{what} es más grande de lo previsto: no se descargó.",
                )
            }
            Self::NotInstalled => tr!(
                "The software versions aren't installed: download them in Settings.",
                "Les versions des logiciels ne sont pas installées : téléchargez-les dans les Paramètres.",
                "Las versiones de software no están instaladas: descárgalas en Ajustes.",
            ),
            Self::Busy => tr!(
                "A download of this data is already running.",
                "Un téléchargement de ces données est déjà en cours.",
                "Ya hay una descarga de estos datos en curso.",
            ),
            Self::Cancelled => tr!("Cancelled.", "Annulé.", "Cancelado."),
            Self::Io { path, source } => {
                let path = path.display();
                tr!(
                    "Couldn't write {path}: {source}",
                    "Impossible d'écrire {path} : {source}",
                    "No se pudo escribir {path}: {source}",
                )
            }
        };
        // A sentence that starts with a file's name ("the model catalog is…") starts upper-case.
        let mut chars = text.chars();
        match chars.next() {
            Some(first) => write!(f, "{}{}", first.to_uppercase(), chars.as_str()),
            None => Ok(()),
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io { path: path.to_owned(), source }
}

/// The base address of the published files, with the trailing slash that makes
/// relative paths land inside it. `custom` (a mirror, from the settings) must be an
/// `http` or `https` address.
pub fn base_url(custom: Option<&str>) -> Result<Url> {
    let text = custom.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(DEFAULT_BASE_URL);
    let invalid = |reason: String| Error::Invalid { what: "manifest", reason };
    let mut url = Url::parse(text).map_err(|error| invalid(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid(tr!(
            "the address must start with http:// or https://",
            "l'adresse doit commencer par http:// ou https://",
            "la dirección debe empezar por http:// o https://",
        )));
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// The installed versions file, as Settings shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// The published version, such as "2026-12-21".
    pub version: String,
    /// When the pipeline built it (RFC 3339).
    pub generated_at: String,
    /// When this computer installed it, in ms since the epoch.
    pub installed_at: u64,
    /// Bytes on disk.
    pub size: u64,
    pub products: usize,
    /// Where the data comes from, with its license (from the manifest).
    pub sources: Vec<SourceInfo>,
}

struct Loaded {
    info: Installed,
    data: versions::Index,
}

/// The versions file and the catalog on this computer, and how to update them.
/// Cheap to clone: clones share everything.
#[derive(Clone)]
pub struct Knowledge {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    client: reqwest::Client,
    versions: RwLock<Option<Arc<Loaded>>>,
    /// `None` until read from disk (on first use), then the cached catalog if any.
    catalog: RwLock<Option<Option<Arc<catalog::Cached>>>>,
    /// The last manifest read.
    latest: Mutex<Option<Manifest>>,
    /// One install of the versions file at a time; same for the catalog.
    versions_busy: tokio::sync::Mutex<()>,
    catalog_busy: tokio::sync::Mutex<()>,
}

impl fmt::Debug for Knowledge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Knowledge").field("dir", &self.inner.dir).finish_non_exhaustive()
    }
}

impl Knowledge {
    /// Opens the data kept in `dir` (created when first needed). `user_agent` names
    /// Djinio honestly to the server. A damaged installed file is ignored (and
    /// can be downloaded again), never an error: the app starts without it.
    pub fn open(dir: impl Into<PathBuf>, user_agent: &str) -> Result<Self> {
        let dir = dir.into();
        let client = reqwest::Client::builder().user_agent(user_agent).connect_timeout(CONNECT_TIMEOUT).build()?;
        let loaded = match store::load_installed(&dir) {
            Ok(loaded) => loaded.map(|(info, data)| Arc::new(Loaded { info, data })),
            Err(error) => {
                eprintln!("lampix: installed software versions ignored: {error}");
                None
            }
        };
        store::clean(&dir, loaded.as_ref().map(|l| l.info.version.as_str()));
        Ok(Self {
            inner: Arc::new(Inner {
                dir,
                client,
                versions: RwLock::new(loaded),
                catalog: RwLock::new(None),
                latest: Mutex::new(None),
                versions_busy: tokio::sync::Mutex::new(()),
                catalog_busy: tokio::sync::Mutex::new(()),
            }),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.inner.dir
    }

    fn loaded(&self) -> Option<Arc<Loaded>> {
        self.inner.versions.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The installed versions file, if any.
    pub fn installed(&self) -> Option<Installed> {
        self.loaded().map(|l| l.info.clone())
    }

    /// The last manifest read in this session, if any.
    pub fn latest(&self) -> Option<Manifest> {
        lock(&self.inner.latest).clone()
    }

    /// Whether a download of the versions file is running.
    pub fn is_updating(&self) -> bool {
        self.inner.versions_busy.try_lock().is_err()
    }

    /// Reads the manifest at `base` (see [`base_url`]) and remembers it.
    pub async fn manifest(&self, base: &Url) -> Result<Manifest> {
        let manifest = fetch::manifest(&self.inner.client, base).await?;
        *lock(&self.inner.latest) = Some(manifest.clone());
        Ok(manifest)
    }

    /// Whether `manifest` offers a newer versions file than the one installed (any,
    /// when none is). Versions are ISO dates: a server that went back to an older
    /// one is not followed.
    pub fn has_update(&self, manifest: &Manifest) -> bool {
        manifest.files.versions.is_some()
            && self.installed().is_none_or(|installed| manifest.version.as_str() > installed.version.as_str())
    }

    /// Downloads the versions file `manifest` lists, verifies it and puts it in
    /// place of the installed one. On any failure the installed one stays.
    pub async fn install(
        &self,
        base: &Url,
        manifest: &Manifest,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<Installed> {
        let _busy = self.inner.versions_busy.try_lock().map_err(|_| Error::Busy)?;
        let entry = manifest.files.versions.as_ref().ok_or(Error::Missing { what: "versions" })?;
        let url = manifest::file_url(base, &entry.path, "versions")?;
        if entry.size > MAX_VERSIONS_BYTES {
            return Err(Error::TooLarge { what: "versions" });
        }
        let message = tr!(
            "Downloading the software versions…",
            "Téléchargement des versions des logiciels…",
            "Descargando las versiones de software…",
        );
        let bytes = fetch::file(&self.inner.client, &url, entry, "versions", &message, progress, cancel).await?;
        progress(Progress::step(tr!("Checking…", "Vérification…", "Comprobando…")));
        let file: VersionsFile = versions::parse(&bytes)?;
        let data = versions::Index::new(file);
        let previous = self.installed().map(|i| i.version);
        let info = store::put_versions(&self.inner.dir, manifest, &bytes, data.len())?;
        *self.inner.versions.write().unwrap_or_else(|e| e.into_inner()) =
            Some(Arc::new(Loaded { info: info.clone(), data }));
        // The new file is in use: the previous one can go (or at the next start, if it can't now).
        store::clean(&self.inner.dir, Some(&info.version));
        if let Some(previous) = previous.filter(|p| *p != info.version) {
            eprintln!("lampix: software versions updated from {previous} to {}", info.version);
        }
        Ok(info)
    }

    /// Reads the manifest and installs its versions file when it is newer than the
    /// installed one. `None`: already up to date.
    pub async fn update(
        &self,
        base: &Url,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<Option<Installed>> {
        let manifest = self.manifest(base).await?;
        if !self.has_update(&manifest) {
            return Ok(None);
        }
        self.install(base, &manifest, progress, cancel).await.map(Some)
    }

    /// Deletes the installed versions file. The catalog stays.
    pub fn remove(&self) -> Result<()> {
        let _busy = self.inner.versions_busy.try_lock().map_err(|_| Error::Busy)?;
        store::remove_versions(&self.inner.dir)?;
        *self.inner.versions.write().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }

    /// The release cycles of `product` (its id, name or an alias, in any case),
    /// newest first, with their support and end-of-life status on `today`.
    /// `Ok(None)`: no such product (see [`Knowledge::suggestions`]).
    pub fn versions(&self, product: &str, today: NaiveDate) -> Result<Option<ProductVersions>> {
        let loaded = self.loaded().ok_or(Error::NotInstalled)?;
        Ok(loaded.data.find(product).map(|p| ProductVersions::of(p, today)))
    }

    /// Products whose name is close to `product`, best first.
    pub fn suggestions(&self, product: &str, limit: usize) -> Result<Vec<ProductRef>> {
        let loaded = self.loaded().ok_or(Error::NotInstalled)?;
        Ok(loaded.data.suggest(product, limit))
    }

    /// The catalog kept on this computer (the last one downloaded), if any.
    pub fn catalog(&self) -> Option<Arc<Catalog>> {
        self.cached_catalog().map(|cached| cached.catalog.clone())
    }

    fn cached_catalog(&self) -> Option<Arc<catalog::Cached>> {
        if let Some(cached) = self.inner.catalog.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return cached.clone();
        }
        let mut slot = self.inner.catalog.write().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert_with(|| match store::load_catalog(&self.inner.dir) {
            Ok(cached) => cached.map(Arc::new),
            Err(error) => {
                eprintln!("lampix: cached model catalog ignored: {error}");
                None
            }
        })
        .clone()
    }

    /// Reads the manifest and downloads the catalog it lists, unless the one kept
    /// here is the same file. Returns the catalog and whether it changed.
    pub async fn refresh_catalog(&self, base: &Url) -> Result<(Arc<Catalog>, bool)> {
        let _busy = self.inner.catalog_busy.lock().await;
        let manifest = self.manifest(base).await?;
        let entry = manifest.files.catalog.as_ref().ok_or(Error::Missing { what: "catalog" })?;
        if let Some(cached) = self.cached_catalog()
            && cached.sha256.eq_ignore_ascii_case(entry.sha256.trim())
        {
            return Ok((cached.catalog.clone(), false));
        }
        if entry.size > MAX_CATALOG_BYTES {
            return Err(Error::TooLarge { what: "catalog" });
        }
        let url = manifest::file_url(base, &entry.path, "catalog")?;
        let bytes = fetch::file(&self.inner.client, &url, entry, "catalog", "", &|_| {}, &Cancel::default()).await?;
        let catalog = Arc::new(catalog::parse(&bytes)?);
        store::put_catalog(&self.inner.dir, &bytes)?;
        let cached = catalog::Cached { sha256: entry.sha256.trim().to_ascii_lowercase(), catalog: catalog.clone() };
        *self.inner.catalog.write().unwrap_or_else(|e| e.into_inner()) = Some(Some(Arc::new(cached)));
        Ok((catalog, true))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use lampix_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn the_base_address_keeps_its_trailing_slash() {
        assert_eq!(base_url(None).unwrap().as_str(), DEFAULT_BASE_URL);
        assert_eq!(base_url(Some("  ")).unwrap().as_str(), DEFAULT_BASE_URL);
        assert_eq!(base_url(Some("https://mirror.example/lampix")).unwrap().as_str(), "https://mirror.example/lampix/");
        assert_eq!(base_url(Some("http://127.0.0.1:8080/v1/?x#y")).unwrap().as_str(), "http://127.0.0.1:8080/v1/");
        assert!(base_url(Some("ftp://mirror.example/")).is_err());
        assert!(base_url(Some("not an address")).is_err());
    }

    #[test]
    fn errors_read_well_in_every_language() {
        let integrity = Error::Integrity { what: "versions" };
        assert!(integrity.to_string().starts_with("The download of the versions file is damaged"), "{integrity}");
        let fr = with_lang(Lang::Fr, || integrity.to_string());
        assert!(fr.starts_with("Le téléchargement du fichier des versions est abîmé"), "{fr}");
        let missing = with_lang(Lang::Es, || Error::Missing { what: "catalog" }.to_string());
        assert_eq!(missing, "El manifiesto no incluye el catálogo de modelos.");
        let large = Error::TooLarge { what: "catalog" }.to_string();
        assert!(large.starts_with("The model catalog is larger"), "{large}");
        let schema = with_lang(Lang::Fr, || Error::Schema { found: 2 }.to_string());
        assert!(schema.ends_with("mettez Djinio à jour."), "{schema}");
    }
}
