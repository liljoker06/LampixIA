//! The local model library: one folder per model and quantization in the models
//! folder (`data_dir/models` unless the user chose another, see `storage.rs`),
//! holding the GGUF files (repository paths kept, so split models load from their
//! first part) and a `djinio.json` manifest written last. A folder without a valid
//! manifest is not listed: an unfinished download when Djinio made it, or something
//! of the user's, left alone (`is_ours` in `storage.rs`).

use std::{
    collections::HashMap,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, RwLock},
};

use djinio_core::{Cancel, Progress};
use djinio_hub::{
    Family, GgufMeta, ModelKind, ModelSummary, Part, PartRole, RemoteFile, Variant, file_url, file_url_at, is_encoder,
    parse_metadata,
};
use djinio_i18n::tr;
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result, creating,
    download::{self, FileSpec, Meter},
    installer::write_atomic,
    io_err,
    storage::{MARKER, MARKER_TEXT},
    whisper::{PinnedFile, VoiceModel},
};

pub(crate) const MANIFEST: &str = "djinio.json";
/// The manifest's name up to version 0.1.4, when the app was called LampixIA.
const OLD_MANIFEST: &str = "lampix.json";
const MANIFEST_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModel {
    pub id: String,
    /// Hugging Face repository, "org/name".
    pub repo: String,
    pub quant: String,
    pub size: u64,
    /// What `-m` gets: the first (or only) GGUF file.
    pub path: PathBuf,
    /// Repository paths of the files, first part first.
    pub files: Vec<String>,
    pub meta: Option<GgufMeta>,
    /// What it makes.
    pub kind: ModelKind,
    pub params: Option<u64>,
    /// The original model it comes from, "org/name".
    pub base_model: Option<String>,
    /// What it looks at pictures with, when it was downloaded too.
    pub projector: Option<Projector>,
    /// Milliseconds since the Unix epoch.
    pub installed_at: u64,
}

/// The file that lets a model look at pictures ("mmproj").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Projector {
    pub path: PathBuf,
    pub size: u64,
}

impl LocalModel {
    /// The family of an image model: the pieces it needs. `None`: Djinio can't run it.
    pub fn family(&self) -> Option<&'static Family> {
        let architecture = self.meta.as_ref().and_then(|meta| meta.architecture.as_deref());
        if self.kind != ModelKind::Image || is_encoder(architecture) {
            return None;
        }
        Family::of(self.files.first()?, &self.repo, self.base_model.as_deref())
    }

    /// Whether this is the piece `part`: its very file, or, for one that reads the
    /// description, another version of the same model.
    pub fn is_part(&self, part: &Part) -> bool {
        self.repo == part.repo
            && match part.role {
                PartRole::Encoder => self.kind == ModelKind::Text,
                PartRole::Decoder => self.files.iter().any(|file| file == part.path),
            }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    id: String,
    repo: String,
    quant: String,
    size: u64,
    files: Vec<ManifestFile>,
    meta: Option<Meta>,
    /// Absent from the models installed before version 0.1.7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<ModelKind>,
    params: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projector: Option<ManifestFile>,
    installed_at: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestFile {
    path: String,
    size: u64,
    sha256: Option<String>,
}

/// `GgufMeta` as stored in the manifest (the hub type is serialize-only).
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Meta {
    architecture: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    size_label: Option<String>,
    block_count: Option<u32>,
    context_length: Option<u64>,
    embedding_length: Option<u64>,
    head_count: Option<u32>,
    head_count_kv: Option<u32>,
    key_length: Option<u32>,
    value_length: Option<u32>,
    expert_count: Option<u32>,
    expert_used_count: Option<u32>,
    attention_layers: Option<u32>,
}

impl From<&GgufMeta> for Meta {
    fn from(m: &GgufMeta) -> Self {
        Self {
            architecture: m.architecture.clone(),
            kind: m.kind.clone(),
            name: m.name.clone(),
            size_label: m.size_label.clone(),
            block_count: m.block_count,
            context_length: m.context_length,
            embedding_length: m.embedding_length,
            head_count: m.head_count,
            head_count_kv: m.head_count_kv,
            key_length: m.key_length,
            value_length: m.value_length,
            expert_count: m.expert_count,
            expert_used_count: m.expert_used_count,
            attention_layers: m.attention_layers,
        }
    }
}

impl From<Meta> for GgufMeta {
    fn from(m: Meta) -> Self {
        Self {
            architecture: m.architecture,
            kind: m.kind,
            name: m.name,
            size_label: m.size_label,
            block_count: m.block_count,
            context_length: m.context_length,
            embedding_length: m.embedding_length,
            head_count: m.head_count,
            head_count_kv: m.head_count_kv,
            key_length: m.key_length,
            value_length: m.value_length,
            expert_count: m.expert_count,
            expert_used_count: m.expert_used_count,
            attention_layers: m.attention_layers,
        }
    }
}

/// The one of `models` that can be the piece `part`: the version Djinio downloads, if it is
/// there.
pub fn find_part<'a>(models: &'a [LocalModel], part: &Part) -> Option<&'a LocalModel> {
    models.iter().filter(|model| model.is_part(part)).min_by_key(|model| model.quant != part.label)
}

/// What the text encoder of `family` looks at the pictures to change with, if it is there.
pub fn find_eyes<'a>(models: &'a [LocalModel], family: &Family) -> Option<&'a Projector> {
    family.eyes.and(find_part(models, family.encoder)?.projector.as_ref())
}

fn gone(model: &str) -> Error {
    Error::Invalid(tr!("model not found: {model}", "modèle introuvable : {model}", "modelo no encontrado: {model}"))
}

/// Clones share the models folder: moving it moves it for all of them.
#[derive(Clone)]
pub struct Library {
    root: Arc<RwLock<PathBuf>>,
    /// One download at a time in each folder: image models share their pieces.
    downloads: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    /// Where the tests download from, instead of Hugging Face.
    #[cfg(test)]
    origin: Option<String>,
}

impl Library {
    /// The library in the default folder, `data_dir/models`.
    pub fn new(data_dir: &Path) -> Self {
        Self::at(Self::default_root(data_dir))
    }

    /// The library in `root`, a folder the user chose.
    pub fn at(root: PathBuf) -> Self {
        Self {
            root: Arc::new(RwLock::new(root)),
            downloads: Arc::default(),
            #[cfg(test)]
            origin: None,
        }
    }

    pub fn default_root(data_dir: &Path) -> PathBuf {
        data_dir.join("models")
    }

    /// The models folder now.
    pub fn root(&self) -> PathBuf {
        self.root.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set_root(&self, root: PathBuf) {
        *self.root.write().unwrap_or_else(PoisonError::into_inner) = root;
    }

    /// Installed models, most recent first.
    pub fn list(&self) -> Result<Vec<LocalModel>> {
        let entries = match std::fs::read_dir(self.root()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || !self.connected() => return Ok(Vec::new()),
            Err(e) => {
                let context = tr!(
                    "reading the model library",
                    "lecture de la bibliothèque de modèles",
                    "al leer la biblioteca de modelos",
                );
                return Err(Error::Io { context, source: e });
            }
        };
        let mut models: Vec<LocalModel> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| self.load(&e.path()))
            .collect();
        models.sort_by_key(|m| std::cmp::Reverse(m.installed_at));
        Ok(models)
    }

    pub fn get(&self, id: &str) -> Result<Option<LocalModel>> {
        check_id(id)?;
        Ok(self.load(&self.root().join(id)))
    }

    /// Folder name for a repository and quantization: stable and filesystem-safe,
    /// e.g. `unsloth--Qwen3-0.6B-GGUF--Q4_K_M`.
    pub fn id_for(repo: &str, quant: &str) -> String {
        let clean = |s: &str| -> String {
            s.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect()
        };
        let repo = repo.split('/').map(clean).collect::<Vec<_>>().join("--");
        format!("{repo}--{}", clean(quant)).trim_matches(['.', '-', ' ']).to_owned()
    }

    /// Downloads `variant` of `summary` (resumable, checked against the published
    /// SHA-256) and records it. Installing a model already there does nothing.
    ///
    /// `token` (optional) is the user's Hugging Face token, for gated and private
    /// repositories: it goes to huggingface.co only, never to the CDN the files are
    /// redirected to. A gated repository without access fails with
    /// `Error::Hub(djinio_hub::Error::Gated { .. })`.
    #[allow(clippy::too_many_arguments)]
    pub async fn install(
        &self,
        client: &reqwest::Client,
        summary: &ModelSummary,
        variant: &Variant,
        meta: Option<&GgufMeta>,
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<LocalModel> {
        let order = Order {
            repo: &summary.id,
            name: &summary.name,
            quant: &variant.quant,
            revision: None,
            files: &variant.files,
            with: None,
            meta: meta.cloned(),
            kind: summary.kind,
            params: summary.params,
            base_model: summary.base_model.clone(),
        };
        self.download(client, order, token, progress, cancel).await
    }

    /// Downloads a piece that image models need, unless it is already there. It is kept like
    /// any model: the ones that read the description can also be talked to.
    pub async fn install_part(
        &self,
        client: &reqwest::Client,
        part: &Part,
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<LocalModel> {
        if let Some(installed) = find_part(&self.list()?, part) {
            return Ok(installed.clone());
        }
        let file = RemoteFile { path: part.path.into(), size: part.size, sha256: Some(part.sha256.into()) };
        let order = Order {
            repo: part.repo,
            name: part.name,
            quant: part.label,
            revision: Some(part.revision),
            files: &[file],
            with: None,
            meta: None,
            kind: match part.role {
                PartRole::Encoder => ModelKind::Text,
                PartRole::Decoder => ModelKind::Part,
            },
            params: None,
            base_model: None,
        };
        self.download(client, order, token, progress, cancel).await
    }

    /// Downloads a model that writes down what is said, unless it is already there.
    pub async fn install_voice(
        &self,
        client: &reqwest::Client,
        model: &VoiceModel,
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<LocalModel> {
        let order = Order {
            repo: model.file.repo,
            name: model.name,
            quant: model.label,
            revision: Some(model.file.revision),
            files: &[remote(&model.file)],
            with: Some(&model.detector),
            meta: None,
            kind: ModelKind::Voice,
            params: None,
            base_model: None,
        };
        self.download(client, order, token, progress, cancel).await
    }

    /// Downloads what lets an installed model look at pictures, unless it is already there.
    pub async fn install_projector(
        &self,
        client: &reqwest::Client,
        model: &LocalModel,
        file: &RemoteFile,
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<LocalModel> {
        self.add_projector(client, model, (file, None), token, progress, cancel).await
    }

    /// The same for the text encoder of image models that change pictures. It must be there.
    pub async fn install_eyes(
        &self,
        client: &reqwest::Client,
        family: &Family,
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<()> {
        let (Some(eyes), encoder) = (family.eyes, family.encoder) else { return Ok(()) };
        let installed = self.list()?;
        let model = find_part(&installed, encoder).ok_or_else(|| gone(encoder.name))?;
        let file = RemoteFile { path: eyes.path.into(), size: eyes.size, sha256: Some(eyes.sha256.into()) };
        self.add_projector(client, model, (&file, Some(encoder.revision)), token, progress, cancel).await?;
        Ok(())
    }

    async fn add_projector(
        &self,
        client: &reqwest::Client,
        model: &LocalModel,
        (file, revision): (&RemoteFile, Option<&str>),
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<LocalModel> {
        let (id, repo) = (&model.id, &model.repo);
        check_id(id)?;
        let root = self.root();
        let dir = root.join(id);
        let name = repo.rsplit('/').next().unwrap_or(repo);
        let _turn = self.turn(id, name, progress, cancel).await?;
        let installed = self.load(&dir).ok_or_else(|| gone(id))?;
        if installed.projector.is_some() {
            return Ok(installed);
        }
        let dest = dir.join(relative_path(&file.path)?);
        crate::storage::ensure_space(
            &root,
            crate::storage::left_to_download(std::slice::from_ref(&dest), &[file.size]),
        )?;
        let mut meter = Meter::new(
            progress,
            tr!(
                "Downloading what {name} needs to read pictures…",
                "Téléchargement de ce qu'il faut à {name} pour lire les images…",
                "Descargando lo que {name} necesita para leer imágenes…",
            ),
            (file.size > 0).then_some(file.size),
        );
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(io_err(creating(parent)))?;
        }
        let url = self.address(repo, revision, &file.path);
        let spec = FileSpec {
            token: djinio_hub::token_for(&url, token),
            url,
            dest: &dest,
            size: Some(file.size),
            sha256: file.sha256.as_deref(),
            repo: Some(repo),
        };
        download::fetch(client, &spec, &mut meter, cancel).await?;

        // Read again: the manifest says everything else of the model.
        let path = manifest_path(&dir);
        let text = std::fs::read_to_string(&path).map_err(|_| gone(id))?;
        let mut manifest: Manifest = serde_json::from_str(&text).map_err(|_| gone(id))?;
        manifest.projector =
            Some(ManifestFile { path: file.path.clone(), size: file.size, sha256: file.sha256.clone() });
        let bytes = serde_json::to_vec_pretty(&manifest).expect("serializable");
        write_atomic(&path, &bytes).await?;
        self.load(&dir).ok_or_else(|| gone(id))
    }

    /// Checks that an image model fits on the drive along with its pieces, before the first
    /// of them is downloaded. `model`: its repository and version, unless it is already there.
    pub fn room_for(&self, family: &Family, model: Option<(&str, &Variant)>) -> Result<()> {
        let root = self.root();
        let installed = self.list()?;
        let mut targets = Vec::new();
        let mut sizes = Vec::new();
        let mut add = |id: &str, path: &str, size| -> Result<()> {
            targets.push(root.join(id).join(relative_path(path)?));
            sizes.push(size);
            Ok(())
        };
        for part in family.parts().into_iter().filter(|part| find_part(&installed, part).is_none()) {
            add(&Self::id_for(part.repo, part.label), part.path, part.size)?;
        }
        if let Some(eyes) = family.eyes.filter(|_| find_eyes(&installed, family).is_none()) {
            let encoder = find_part(&installed, family.encoder).map(|encoder| encoder.id.clone());
            let id = encoder.unwrap_or_else(|| Self::id_for(family.encoder.repo, family.encoder.label));
            add(&id, eyes.path, eyes.size)?;
        }
        if let Some((repo, variant)) = model {
            for file in &variant.files {
                add(&Self::id_for(repo, &variant.quant), &file.path, file.size)?;
            }
        }
        crate::storage::ensure_space(&root, crate::storage::left_to_download(&targets, &sizes))
    }

    /// The models being downloaded now, pieces of image models included.
    pub fn downloading(&self) -> Vec<String> {
        let downloads = self.downloads.lock().unwrap_or_else(PoisonError::into_inner);
        downloads.iter().filter(|(_, lock)| lock.try_lock().is_err()).map(|(id, _)| id.clone()).collect()
    }

    /// Waits until no other download works in this folder.
    async fn turn(
        &self,
        id: &str,
        name: &str,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>> {
        let lock = {
            let mut downloads = self.downloads.lock().unwrap_or_else(PoisonError::into_inner);
            downloads.entry(id.to_owned()).or_default().clone()
        };
        if let Ok(turn) = lock.clone().try_lock_owned() {
            return Ok(turn);
        }
        progress(Progress::step(tr!(
            "{name} is already being downloaded: waiting…",
            "{name} est déjà en cours de téléchargement : en attente…",
            "{name} ya se está descargando: esperando…",
        )));
        loop {
            tokio::select! {
                turn = lock.clone().lock_owned() => return Ok(turn),
                () = tokio::time::sleep(std::time::Duration::from_millis(200)) => {
                    if cancel.is_cancelled() {
                        return Err(Error::Cancelled);
                    }
                }
            }
        }
    }

    async fn download(
        &self,
        client: &reqwest::Client,
        order: Order<'_>,
        token: Option<&str>,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<LocalModel> {
        let Order { repo, name, quant, revision, files, .. } = order;
        if files.is_empty() {
            return Err(Error::Invalid(tr!(
                "{repo} {quant} has no file",
                "{repo} {quant} n'a aucun fichier",
                "{repo} {quant} no tiene ningún archivo",
            )));
        }
        let id = Self::id_for(repo, quant);
        check_id(&id)?;
        let root = self.root();
        if !self.connected() {
            let root = root.display();
            return Err(Error::Invalid(tr!(
                "the drive of the models folder isn't connected ({root}). Connect it, or choose another folder in \
                 Settings → Storage.",
                "le disque du dossier des modèles n'est pas connecté ({root}). Branchez-le, ou choisissez un autre \
                 dossier dans Paramètres → Stockage.",
                "el disco de la carpeta de modelos no está conectado ({root}). Conéctalo o elige otra carpeta en \
                 Ajustes → Almacenamiento.",
            )));
        }
        let dir = root.join(&id);
        // The label of a decoder is no version of it; a voice model has its own in its name.
        let named = matches!(order.kind, ModelKind::Part | ModelKind::Voice);
        let what = if named { name.to_owned() } else { format!("{name} {quant}") };
        let _turn = self.turn(&id, &what, progress, cancel).await?;
        if let Some(existing) = self.load(&dir) {
            return Ok(existing);
        }
        let extra = order.with.map(|file| (file.repo, Some(file.revision), remote(file)));
        let files: Vec<(&str, Option<&str>, &RemoteFile)> = files
            .iter()
            .map(|file| (repo, revision, file))
            .chain(extra.iter().map(|(repo, revision, file)| (*repo, *revision, file)))
            .collect();
        let mut targets = Vec::with_capacity(files.len());
        for (_, _, file) in &files {
            targets.push(dir.join(relative_path(&file.path)?));
        }

        let sizes: Vec<u64> = files.iter().map(|(_, _, f)| f.size).collect();
        crate::storage::ensure_space(&root, crate::storage::left_to_download(&targets, &sizes))?;

        let total: u64 = sizes.iter().sum();
        let mut meter = Meter::new(
            progress,
            tr!("Downloading {what}…", "Téléchargement de {what}…", "Descargando {what}…"),
            (total > 0).then_some(total),
        );
        // From now on this folder is known as a download of ours, even between two files.
        tokio::fs::create_dir_all(&dir).await.map_err(io_err(creating(&dir)))?;
        let _ = tokio::fs::write(dir.join(MARKER), MARKER_TEXT).await;
        for (&(repo, revision, file), target) in files.iter().zip(&targets) {
            if let Some(parent) = target.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(io_err(creating(parent)))?;
            }
            let url = self.address(repo, revision, &file.path);
            let spec = FileSpec {
                token: djinio_hub::token_for(&url, token),
                url,
                dest: target,
                size: Some(file.size),
                sha256: file.sha256.as_deref(),
                repo: Some(repo),
            };
            download::fetch(client, &spec, &mut meter, cancel).await?;
        }

        let manifest = Manifest {
            version: MANIFEST_VERSION,
            id: id.clone(),
            repo: repo.to_owned(),
            quant: quant.to_owned(),
            size: total,
            files: files
                .iter()
                .map(|(_, _, f)| ManifestFile { path: f.path.clone(), size: f.size, sha256: f.sha256.clone() })
                .collect(),
            // A piece comes without having been looked at first: its file tells.
            meta: order.meta.or_else(|| header(targets.first()?)).as_ref().map(Meta::from),
            kind: Some(order.kind),
            params: order.params,
            base_model: order.base_model,
            projector: None,
            installed_at: djinio_core::now_ms(),
        };
        let bytes = serde_json::to_vec_pretty(&manifest).expect("serializable");
        write_atomic(&dir.join(MANIFEST), &bytes).await?;
        let _ = tokio::fs::remove_file(dir.join(MARKER)).await;
        self.load(&dir).ok_or_else(|| {
            Error::Invalid(tr!(
                "incomplete installation of {id}",
                "installation de {id} incomplète",
                "instalación de {id} incompleta",
            ))
        })
    }

    fn address(&self, repo: &str, revision: Option<&str>, path: &str) -> String {
        let url = match revision {
            Some(revision) => file_url_at(repo, revision, path),
            None => file_url(repo, path),
        };
        #[cfg(test)]
        if let Some(origin) = &self.origin {
            return url.replacen("https://huggingface.co", origin, 1);
        }
        url
    }

    /// Removes a model, or what an unfinished download left. Unknown ids are fine; a
    /// folder Djinio didn't make is refused.
    pub fn delete(&self, id: &str) -> Result<()> {
        check_id(id)?;
        let dir = self.root().join(id);
        if std::fs::symlink_metadata(&dir).is_ok() && !self.is_ours(&dir) {
            let dir = dir.display();
            return Err(Error::Invalid(tr!(
                "{dir} is not a model of Djinio: nothing was deleted",
                "{dir} n'est pas un modèle de Djinio : rien n'a été supprimé",
                "{dir} no es un modelo de Djinio: no se ha eliminado nada",
            )));
        }
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => {
                // What is left is still known as ours, so it can be deleted later.
                let _ = std::fs::write(dir.join(MARKER), MARKER_TEXT);
                Err(Error::Io {
                    context: tr!(
                        "deleting {id} (is the model loaded?)",
                        "suppression de {id} (le modèle est-il chargé ?)",
                        "al eliminar {id} (¿está cargado el modelo?)",
                    ),
                    source: e,
                })
            }
        }
    }

    pub(crate) fn load(&self, dir: &Path) -> Option<LocalModel> {
        let text = std::fs::read_to_string(manifest_path(dir)).ok()?;
        let manifest: Manifest = serde_json::from_str(&text).ok()?;
        let first = manifest.files.first()?;
        let path = dir.join(relative_path(&first.path).ok()?);
        if !path.is_file() {
            return None;
        }
        let meta = manifest.meta.map(GgufMeta::from);
        let kind = manifest.kind.unwrap_or_else(|| {
            let read = |path| header(path).and_then(|header| header.architecture);
            let known = meta.as_ref().and_then(|meta| meta.architecture.clone());
            ModelKind::of(None, known.or_else(|| read(&path)).as_deref())
        });
        let projector = manifest.projector.and_then(|file| {
            let path = dir.join(relative_path(&file.path).ok()?);
            path.is_file().then_some(Projector { path, size: file.size })
        });
        Some(LocalModel {
            kind,
            projector,
            id: dir.file_name()?.to_string_lossy().into_owned(),
            repo: manifest.repo,
            quant: manifest.quant,
            size: manifest.size,
            path,
            files: manifest.files.into_iter().map(|f| f.path).collect(),
            meta,
            params: manifest.params,
            base_model: manifest.base_model,
            installed_at: manifest.installed_at,
        })
    }
}

/// What to download, and what to remember of it.
struct Order<'a> {
    repo: &'a str,
    name: &'a str,
    quant: &'a str,
    /// The latest one when `None`.
    revision: Option<&'a str>,
    files: &'a [RemoteFile],
    /// A file of another repository that goes with them.
    with: Option<&'a PinnedFile>,
    meta: Option<GgufMeta>,
    kind: ModelKind,
    params: Option<u64>,
    base_model: Option<String>,
}

fn remote(file: &PinnedFile) -> RemoteFile {
    RemoteFile { path: file.path.into(), size: file.size, sha256: Some(file.sha256.into()) }
}

/// The beginning of a model file, where its type is written.
fn header(path: &Path) -> Option<GgufMeta> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(64 * 1024).read_to_end(&mut bytes).ok()?;
    parse_metadata(&bytes).ok()
}

/// Where a model folder's manifest is. One with the old name gets the new one; if it can't
/// (a read-only drive), it is read where it is.
pub(crate) fn manifest_path(dir: &Path) -> PathBuf {
    let (path, old) = (dir.join(MANIFEST), dir.join(OLD_MANIFEST));
    if !path.exists() && old.is_file() && std::fs::rename(&old, &path).is_err() {
        return old;
    }
    path
}

pub(crate) fn check_id(id: &str) -> Result<()> {
    let valid = !id.is_empty()
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if valid {
        Ok(())
    } else {
        Err(Error::Invalid(tr!(
            "invalid model id: {id}",
            "identifiant de modèle invalide : {id}",
            "identificador de modelo no válido: {id}",
        )))
    }
}

/// A repository path as a relative path that stays inside the model folder.
fn relative_path(repo_path: &str) -> Result<PathBuf> {
    let path = Path::new(repo_path);
    let safe = !repo_path.is_empty()
        && !repo_path.contains('\\')
        && path.components().all(|c| matches!(c, Component::Normal(_)));
    if safe {
        Ok(path.to_path_buf())
    } else {
        Err(Error::Invalid(tr!(
            "file path refused: {repo_path}",
            "chemin de fichier refusé : {repo_path}",
            "ruta de archivo rechazada: {repo_path}",
        )))
    }
}

#[cfg(test)]
mod tests {
    use djinio_hub::RemoteFile;

    use super::*;
    use crate::testutil::{FakeServer, payload, sample_summary, sha256_hex, temp_dir};

    #[test]
    fn ids_are_stable_and_safe() {
        assert_eq!(Library::id_for("unsloth/Qwen3-0.6B-GGUF", "Q4_K_M"), "unsloth--Qwen3-0.6B-GGUF--Q4_K_M");
        assert_eq!(Library::id_for("org/name with space", "UD-Q4_K_XL"), "org--name-with-space--UD-Q4_K_XL");
        assert!(check_id("..").is_err());
        assert!(check_id("a/b").is_err());
        assert!(check_id("a\\b").is_err());
        assert!(check_id("").is_err());
        assert!(relative_path("../x.gguf").is_err());
        assert!(relative_path("/abs.gguf").is_err());
        assert!(relative_path("Q4_K_M/model-00001-of-00002.gguf").is_ok());
    }

    #[test]
    fn manifest_roundtrip_and_unfinished_downloads() {
        let data = temp_dir("library-manifest");
        let library = Library::new(&data);
        assert!(library.list().unwrap().is_empty(), "missing folder = empty library");

        let id = Library::id_for("org/Tiny-GGUF", "Q4_K_M");
        let dir = library.root().join(&id);
        std::fs::create_dir_all(dir.join("Q4_K_M")).unwrap();
        std::fs::write(dir.join("Q4_K_M").join("tiny-00001-of-00002.gguf"), b"gguf").unwrap();
        std::fs::write(dir.join("Q4_K_M").join("tiny-00002-of-00002.gguf"), b"gguf").unwrap();
        // An unfinished download (no manifest) is not listed.
        std::fs::create_dir_all(library.root().join("org--Other--Q8_0")).unwrap();
        assert!(library.list().unwrap().is_empty());

        let meta = GgufMeta { architecture: Some("llama".into()), block_count: Some(30), ..Default::default() };
        let manifest = Manifest {
            version: 1,
            id: id.clone(),
            repo: "org/Tiny-GGUF".into(),
            quant: "Q4_K_M".into(),
            size: 8,
            files: ["Q4_K_M/tiny-00001-of-00002.gguf", "Q4_K_M/tiny-00002-of-00002.gguf"]
                .map(|p| ManifestFile { path: p.into(), size: 4, sha256: None })
                .into(),
            meta: Some(Meta::from(&meta)),
            kind: None,
            params: Some(135_000_000),
            base_model: None,
            projector: None,
            installed_at: 42,
        };
        std::fs::write(dir.join(MANIFEST), serde_json::to_vec(&manifest).unwrap()).unwrap();

        let models = library.list().unwrap();
        assert_eq!(models.len(), 1);
        let model = &models[0];
        assert_eq!(model.id, id);
        assert_eq!(model.path, dir.join("Q4_K_M").join("tiny-00001-of-00002.gguf"));
        assert_eq!(model.files.len(), 2);
        assert_eq!(model.meta.as_ref(), Some(&meta));
        assert_eq!(model.kind, ModelKind::Text, "installed before 0.1.7: told by its architecture");
        assert_eq!(library.get(&id).unwrap().as_ref(), Some(model));

        // A model installed when the app was called LampixIA: found, under the new name.
        std::fs::rename(dir.join(MANIFEST), dir.join(OLD_MANIFEST)).unwrap();
        assert!(library.is_ours(&dir));
        assert_eq!(library.list().unwrap(), models);
        assert!(dir.join(MANIFEST).is_file() && !dir.join(OLD_MANIFEST).exists());

        library.delete(&id).unwrap();
        assert!(library.get(&id).unwrap().is_none());
        library.delete(&id).unwrap(); // already gone
        library.delete("org--Other--Q8_0").unwrap(); // unfinished download
        assert!(library.delete("../escape").is_err());
    }

    #[tokio::test]
    async fn a_voice_model_comes_with_what_tells_a_voice_from_noise() {
        let small = crate::VOICE_MODELS[1];
        let (voice, detector) = (payload(9_000), payload(500));
        let like = |file: PinnedFile, data: &[u8]| PinnedFile {
            size: data.len() as u64,
            sha256: sha256_hex(data).leak(),
            ..file
        };
        let model =
            VoiceModel { file: like(small.file, &voice), detector: like(small.detector, &detector), ..small };
        let server = FakeServer::start([], false);
        let address = |file: &PinnedFile| format!("/{}/resolve/{}/{}", file.repo, file.revision, file.path);
        server.add(&address(&model.file), voice);
        server.add(&address(&model.detector), detector);
        let mut library = Library::new(&temp_dir("library-voice"));
        library.origin = Some(server.url(""));
        let (client, cancel) = (reqwest::Client::new(), Cancel::default());
        let said = std::sync::Mutex::new(Vec::new());
        let progress = |step: Progress| said.lock().unwrap().push(step.message);
        let installed = library.install_voice(&client, &model, None, &progress, &cancel).await.unwrap();
        assert_eq!((installed.kind, installed.size), (ModelKind::Voice, 9_500));
        assert!(installed.path.ends_with("ggml-small-q5_1.bin"));
        assert!(installed.path.with_file_name("ggml-silero-v6.2.0.bin").is_file());
        assert!(said.lock().unwrap().iter().any(|message| message.contains("Whisper small")));
        assert!(!said.lock().unwrap().iter().any(|message| message.contains("q5_1")));

        let models = library.list().unwrap();
        assert_eq!(model.find(&models).map(|found| &found.id), Some(&installed.id));
        assert!(crate::VOICE_MODELS[0].find(&models).is_none());
    }

    #[test]
    fn an_image_model_finds_its_pieces() {
        let library = Library::new(&temp_dir("library-parts"));
        let put = |repo: &str, quant: &str, file: &str, kind, base_model: Option<&str>| {
            let id = Library::id_for(repo, quant);
            let path = library.root().join(&id).join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"gguf").unwrap();
            let manifest = Manifest {
                version: 1,
                id: id.clone(),
                repo: repo.into(),
                quant: quant.into(),
                size: 4,
                files: vec![ManifestFile { path: file.into(), size: 4, sha256: None }],
                meta: None,
                kind: Some(kind),
                params: None,
                base_model: base_model.map(str::to_owned),
                projector: None,
                installed_at: 42,
            };
            std::fs::write(library.root().join(&id).join(MANIFEST), serde_json::to_vec(&manifest).unwrap()).unwrap();
            library.get(&id).unwrap().unwrap()
        };
        let model = put("fan/My-Pictures", "Q4_0", "mine-Q4_0.gguf", ModelKind::Image, Some("Tongyi-MAI/Z-Image-Turbo"));
        let family = model.family().expect("told by the original model");
        assert_eq!(family.id, "z-image-turbo");
        let [encoder, decoder] = family.parts();
        let find = |part| find_part(&library.list().unwrap(), part).cloned();
        assert!(find(encoder).is_none() && find(decoder).is_none());

        let text = put(encoder.repo, "Q8_0", "qwen-Q8_0.gguf", ModelKind::Text, None);
        assert_eq!(text.family(), None);
        assert_eq!(find(encoder), Some(text), "another version of it will do");
        let usual = put(encoder.repo, encoder.label, encoder.path, ModelKind::Text, None);
        assert_eq!(find(encoder), Some(usual));

        put(decoder.repo, "other", "other.safetensors", ModelKind::Part, None);
        assert_eq!(find(decoder), None, "a decoder is this very file");
        let vae = put(decoder.repo, decoder.label, decoder.path, ModelKind::Part, None);
        assert_eq!(find(decoder), Some(vae));
    }

    /// Two image models downloaded together share a piece: it comes once, at its revision.
    #[tokio::test]
    async fn a_shared_piece_is_downloaded_once() {
        let body = payload(400_000);
        let part = Part {
            role: PartRole::Decoder,
            name: "Shared VAE",
            repo: "org/pieces",
            revision: "0123456789abcdef0123456789abcdef01234567",
            path: "split/vae.safetensors",
            label: "vae",
            size: body.len() as u64,
            sha256: String::leak(sha256_hex(&body)),
        };
        let path = format!("/{}/resolve/{}/{}", part.repo, part.revision, part.path);
        let server = FakeServer::start([(&path, body.clone())], false);
        let mut library = Library::new(&temp_dir("library-shared"));
        library.origin = Some(server.url(""));

        let client = reqwest::Client::new();
        let messages = Mutex::new(Vec::new());
        let progress = |p: Progress| messages.lock().unwrap().push(p.message);
        let cancel = Cancel::default();
        let other = library.clone();
        let (first, second) = tokio::join!(
            library.install_part(&client, &part, None, &progress, &cancel),
            other.install_part(&client, &part, None, &progress, &cancel),
        );
        let first = first.unwrap();
        assert_eq!(first, second.unwrap());
        assert_eq!((first.id.as_str(), first.kind), ("org--pieces--vae", ModelKind::Part));
        assert_eq!(std::fs::read(&first.path).unwrap(), body);
        assert_eq!(server.requests(), 1);
        let messages = messages.lock().unwrap().clone();
        assert!(messages.iter().any(|m| m == "Downloading Shared VAE…"), "{messages:?}");
        assert!(messages.iter().any(|m| m.starts_with("Shared VAE is already being downloaded")), "{messages:?}");
        assert!(library.downloading().is_empty());

        // The file changed since: refused, whatever its name.
        library.delete(&first.id).unwrap();
        server.add(&path, payload(400_001)[1..].to_vec());
        let error = library.install_part(&client, &part, None, &progress, &cancel).await.unwrap_err();
        assert!(matches!(error, Error::Checksum { .. }), "{error}");
        assert_eq!(find_part(&library.list().unwrap(), &part), None);
    }

    /// A model installed before Djinio knew of pictures learns to look at them.
    #[tokio::test]
    async fn what_a_model_sees_with_comes_next_to_it() {
        let (weights, eyes) = (payload(90_000), payload(30_000));
        let file = |path: &str, body: &[u8]| RemoteFile {
            path: path.into(),
            size: body.len() as u64,
            sha256: Some(sha256_hex(body)),
        };
        let summary = sample_summary();
        let address = |path: &str| format!("/{}/resolve/main/{path}", summary.id);
        let server = FakeServer::start(
            [(&*address("m-Q4_K_M.gguf"), weights.clone()), (&*address("mmproj-F16.gguf"), eyes.clone())],
            false,
        );
        let mut library = Library::new(&temp_dir("library-projector"));
        library.origin = Some(server.url(""));
        let client = reqwest::Client::new();
        let (progress, cancel) = (|_: Progress| {}, Cancel::default());
        let variant =
            Variant { quant: "Q4_K_M".into(), files: vec![file("m-Q4_K_M.gguf", &weights)], size: weights.len() as u64 };

        let model = library.install(&client, &summary, &variant, None, None, &progress, &cancel).await.unwrap();
        assert_eq!(model.projector, None);
        let projector = file("mmproj-F16.gguf", &eyes);
        for _ in 0..2 {
            let sees = library.install_projector(&client, &model, &projector, None, &progress, &cancel).await.unwrap();
            let found = sees.projector.clone().unwrap();
            assert_eq!((found.size, std::fs::read(&found.path).unwrap()), (30_000, eyes.clone()));
            assert_eq!(sees, LocalModel { projector: Some(found), ..model.clone() }, "the rest stays as it was");
            assert_eq!(library.list().unwrap(), [sees]);
        }
        assert_eq!(server.requests(), 2, "once each");

        std::fs::remove_file(library.root().join(&model.id).join("mmproj-F16.gguf")).unwrap();
        assert_eq!(library.get(&model.id).unwrap(), Some(model), "deleted by hand: it no longer sees");
    }

    #[tokio::test]
    async fn the_encoder_gets_what_it_looks_at_pictures_with() {
        fn leak(text: impl Into<String>) -> &'static str {
            Box::leak(text.into().into_boxed_str())
        }
        let (body, sight) = (payload(60_000), payload(20_000));
        let known = Family::of("", "Qwen-Image-2.1", None).unwrap();
        let encoder = Box::leak(Box::new(Part {
            size: body.len() as u64,
            sha256: leak(sha256_hex(&body)),
            ..Part { role: PartRole::Encoder, ..*known.encoder }
        }));
        let eyes = Box::leak(Box::new(djinio_hub::Eyes {
            path: "mmproj.gguf",
            size: sight.len() as u64,
            sha256: leak(sha256_hex(&sight)),
        }));
        let family = Family { encoder, eyes: Some(eyes), ..*known };
        // At the revision of the encoder, not at whatever the repository has become.
        let address = |path: &str| format!("/{}/resolve/{}/{path}", encoder.repo, encoder.revision);
        let server = FakeServer::start([(&*address(encoder.path), body), (&*address("mmproj.gguf"), sight)], false);
        let mut library = Library::new(&temp_dir("library-eyes"));
        library.origin = Some(server.url(""));
        let client = reqwest::Client::new();
        let (progress, cancel) = (|_: Progress| {}, Cancel::default());

        assert!(library.install_eyes(&client, &family, None, &progress, &cancel).await.is_err(), "nobody to see with it");
        library.install_part(&client, encoder, None, &progress, &cancel).await.unwrap();
        assert!(find_eyes(&library.list().unwrap(), &family).is_none());
        library.install_eyes(&client, &family, None, &progress, &cancel).await.unwrap();
        let installed = library.list().unwrap();
        assert_eq!(find_eyes(&installed, &family).unwrap().size, 20_000);
        assert!(find_eyes(&installed, &Family { eyes: None, ..family }).is_none(), "another family has no use for it");
        library.room_for(&family, None).unwrap();
    }

    #[tokio::test]
    async fn rejects_unsafe_file_paths() {
        let data = temp_dir("library-unsafe");
        let library = Library::new(&data);
        let variant = Variant {
            quant: "Q4_K_M".into(),
            files: vec![RemoteFile { path: "../evil.gguf".into(), size: 1, sha256: None }],
            size: 1,
        };
        let progress = |_: Progress| {};
        let error = library
            .install(&reqwest::Client::new(), &sample_summary(), &variant, None, None, &progress, &Cancel::default())
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Invalid(_)), "{error}");
        assert!(!data.join("evil.gguf").exists());
    }
}
