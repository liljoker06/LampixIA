//! Where the models go: the drive the user chose (the app's data folder until then),
//! the free space of each drive, the downloads left unfinished, and moving the models
//! to another drive.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, anyhow};
use djinio_hardware::DiskSpace;
use djinio_i18n::{pick, tr};
use djinio_llama::{Library, RESERVE, same_path};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::{
    error::CmdResult,
    models::unload,
    state::AppState,
    tasks::{TaskKind, TaskState},
    voice,
};

/// The task subject of a move: one at a time.
const MOVE_SUBJECT: &str = "storage:models";
/// The folder suggested at the root of another drive, and made inside a chosen folder
/// that already holds other files. Not `Djinio\models`: that is
/// where people clone the project's own repository.
const SUGGESTED_FOLDER: &str = "Djinio-models";
/// The subjects of the downloads into the library: `model:djinio:{repo}:{quant}`.
const DOWNLOAD_PREFIX: &str = "model:djinio:";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    /// `None`: the default folder, in the app's data folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    models_dir: Option<PathBuf>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("storage.json")
}

fn load(data_dir: &Path) -> Saved {
    fs::read_to_string(file(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save(data_dir: &Path, models_dir: &Path) -> anyhow::Result<()> {
    let default = Library::default_root(data_dir);
    let saved = Saved { models_dir: (models_dir != default).then(|| models_dir.to_path_buf()) };
    let text = serde_json::to_string_pretty(&saved)?;
    // Written aside, then renamed: a half-written file would send the app back to the
    // default folder, as if every model were gone.
    let (path, tmp) = (file(data_dir), data_dir.join("storage.json.tmp"));
    let written = fs::create_dir_all(data_dir).and_then(|()| fs::write(&tmp, text)).and_then(|()| fs::rename(&tmp, &path));
    written.context(tr!(
        "Couldn't save where the models are",
        "Impossible d'enregistrer l'emplacement des modèles",
        "No se pudo guardar dónde están los modelos",
    ))
}

/// The library in the folder the user chose, or in the default one.
pub fn library(data_dir: &Path) -> Library {
    match load(data_dir).models_dir {
        Some(dir) => Library::at(dir),
        None => Library::new(data_dir),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    #[serde(flatten)]
    space: DiskSpace,
    /// Where the models would go on this drive.
    suggested: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unfinished {
    #[serde(flatten)]
    entry: djinio_llama::Unfinished,
    /// Being downloaded now: it can't be deleted.
    downloading: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    models_dir: PathBuf,
    is_default: bool,
    /// Whether the drive of `models_dir` is there: unplugged, the models are still on it.
    connected: bool,
    /// The drive of `models_dir`, when it can be read.
    drive: Option<DiskSpace>,
    drives: Vec<Drive>,
    /// Bytes of the installed models.
    models_size: u64,
    unfinished: Vec<Unfinished>,
    /// Kept free after a download or a move.
    reserve: u64,
    /// A move is running.
    moving: bool,
}

/// The ids of the models being downloaded into the library now.
fn downloading(state: &AppState) -> Vec<String> {
    state
        .tasks
        .list()
        .into_iter()
        .filter(|t| t.state == TaskState::Running)
        .filter_map(|t| {
            let (repo, quant) = t.subject.strip_prefix(DOWNLOAD_PREFIX)?.rsplit_once(':')?;
            Some(Library::id_for(repo, quant))
        })
        // The pieces that come with an image model.
        .chain(state.library.downloading())
        .collect()
}

fn moving(state: &AppState) -> bool {
    state.tasks.is_running(MOVE_SUBJECT)
}

/// Refuses what would change or open the models' files while they move: a model downloaded
/// meanwhile would stay in the old folder, out of sight.
pub fn refuse_while_moving(state: &AppState) -> anyhow::Result<()> {
    anyhow::ensure!(
        !moving(state),
        pick(
            "The models are being moved: wait for the move to finish, or cancel it.",
            "Les modèles sont en cours de déplacement : attendez la fin, ou annulez-le.",
            "Los modelos se están moviendo: espera a que terminen, o cancélalo.",
        )
    );
    Ok(())
}

/// Where the models go when the user picks `picked`: a folder of their own in it when it is
/// a drive, or already holds other files. The folders that are the app's are taken as is.
fn destination(picked: PathBuf, library: &Library, default: &Path) -> PathBuf {
    let known = same_path(&picked, &library.root())
        || same_path(&picked, default)
        || picked.file_name().is_some_and(|name| name.eq_ignore_ascii_case(SUGGESTED_FOLDER));
    if picked.parent().is_none() || (!known && library.holds_other_files(&picked)) {
        picked.join(SUGGESTED_FOLDER)
    } else {
        picked
    }
}

#[tauri::command]
pub async fn storage_info(state: State<'_, AppState>) -> CmdResult<Storage> {
    let library = state.library.clone();
    let models_dir = library.root();
    let default = Library::default_root(&state.data_dir);
    let downloading = downloading(&state);
    let moving = moving(&state);
    let storage = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Storage> {
        let models_size = library.list()?.iter().map(|m| m.size).sum();
        let unfinished = library
            .unfinished()?
            .into_iter()
            .map(|entry| Unfinished { downloading: downloading.contains(&entry.id), entry })
            .collect();
        let drive = djinio_hardware::disk_space(&models_dir);
        let default_mount = djinio_hardware::disk_space(&default).map(|d| d.mount);
        let drives = djinio_hardware::disks()
            .into_iter()
            .map(|space| {
                let suggested = if default_mount.as_ref() == Some(&space.mount) {
                    default.clone()
                } else {
                    space.mount.join(SUGGESTED_FOLDER)
                };
                Drive { space, suggested }
            })
            .collect();
        Ok(Storage {
            is_default: models_dir == default,
            connected: library.connected(),
            models_dir,
            drive,
            drives,
            models_size,
            unfinished,
            reserve: RESERVE,
            moving,
        })
    })
    .await??;
    Ok(storage)
}

/// Moves the models to `to` in the background (a task) and keeps them there. A drive
/// itself (`D:\`), or a folder that holds other files, means its `Djinio-models` folder.
#[tauri::command]
pub fn storage_move(app: AppHandle, state: State<'_, AppState>, to: PathBuf) -> CmdResult<String> {
    if !to.is_absolute() {
        return Err(anyhow!(pick(
            "Choose a full folder path.",
            "Choisissez un chemin de dossier complet.",
            "Elige una ruta de carpeta completa.",
        )).into());
    }
    let to = destination(to, &state.library, &Library::default_root(&state.data_dir));
    if !downloading(&state).is_empty() {
        return Err(anyhow!(pick(
            "Wait for the current downloads to finish, or cancel them, before moving the models.",
            "Attendez la fin des téléchargements en cours, ou annulez-les, avant de déplacer les modèles.",
            "Espera a que terminen las descargas en curso, o cancélalas, antes de mover los modelos.",
        )).into());
    }
    let shown = to.display().to_string();
    let title = tr!("Moving the models to {shown}", "Déplacement des modèles vers {shown}", "Mover los modelos a {shown}");
    let (library, data_dir) = (state.library.clone(), state.data_dir.clone());
    let handle = app.clone();
    let task = state.tasks.spawn(&app, TaskKind::ModelsMove, title, MOVE_SUBJECT.into(), move |progress, cancel| async move {
        // A loaded model keeps its files open: the move would fail on Windows.
        let state = tauri::Manager::state::<AppState>(&handle);
        unload(&state).await;
        voice::stop(&state).await;
        // Saved as soon as the models are there, before any old copy is deleted.
        let moved = |folder: &Path| {
            save(&data_dir, folder).map_err(|error| djinio_llama::Error::Invalid(format!("{error:#}")))
        };
        library.relocate(&to, &moved, &*progress, &cancel).await?;
        Ok(())
    })?;
    Ok(task)
}

/// Deletes what an unfinished download left (its `.part` files), unless it is running.
#[tauri::command]
pub fn storage_delete_unfinished(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    if downloading(&state).contains(&id) {
        return Err(anyhow!(pick(
            "This download is running: cancel it first.",
            "Ce téléchargement est en cours : annulez-le d'abord.",
            "Esta descarga está en curso: cancélala primero.",
        )).into());
    }
    refuse_while_moving(&state)?;
    if state.library.get(&id)?.is_some() {
        return Err(anyhow!(pick(
            "This model is installed: delete it from the model list.",
            "Ce modèle est installé : supprimez-le depuis la liste des modèles.",
            "Este modelo está instalado: elimínalo desde la lista de modelos.",
        )).into());
    }
    state.library.delete(&id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_other_files_gets_one_for_the_models() {
        let data = std::env::temp_dir().join(format!("djinio-destination-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let default = Library::default_root(&data);
        let library = Library::new(&data);
        let to = |picked: &Path| destination(picked.to_path_buf(), &library, &default);

        let drive = data.ancestors().last().unwrap();
        assert_eq!(to(drive), drive.join(SUGGESTED_FOLDER));
        let documents = data.join("Documents");
        assert_eq!(to(&documents), documents, "a folder to be made");
        fs::create_dir_all(&documents).unwrap();
        assert_eq!(to(&documents), documents, "an empty one");
        fs::write(documents.join("letter.txt"), "hi").unwrap();
        let inside = documents.join(SUGGESTED_FOLDER);
        assert_eq!(to(&documents), inside);
        // Only models: a models folder used before, or on another computer.
        let models = data.join("Models of mine");
        fs::create_dir_all(models.join("org--name--Q4_K_M")).unwrap();
        fs::write(models.join("org--name--Q4_K_M").join("m.gguf.part"), "x").unwrap();
        assert_eq!(to(&models), models);
        // The app's own folders, whatever a file explorer left in them.
        for folder in [&inside, &default] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("desktop.ini"), "").unwrap();
            assert_eq!(&to(folder), folder);
        }
        let library = Library::at(documents.clone());
        assert_eq!(destination(documents.clone(), &library, &default), documents, "where the models are now");
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn the_default_folder_is_not_written_down() {
        let data = std::env::temp_dir().join(format!("djinio-storage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        assert_eq!(library(&data).root(), Library::default_root(&data));
        let elsewhere = data.join("D").join("models");
        save(&data, &elsewhere).unwrap();
        assert_eq!(library(&data).root(), elsewhere);
        save(&data, &Library::default_root(&data)).unwrap();
        assert_eq!(fs::read_to_string(file(&data)).unwrap().trim(), "{}");
        assert!(!data.join("storage.json.tmp").exists());
        assert_eq!(library(&data).root(), Library::default_root(&data));
        let _ = fs::remove_dir_all(&data);
    }
}
