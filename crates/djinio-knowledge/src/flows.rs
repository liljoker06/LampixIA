//! Downloads, updates and failures end to end, against a local data server.

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

use chrono::NaiveDate;
use djinio_core::{Cancel, Progress};

use crate::{
    Error, Knowledge, Status,
    testutil::{Server, catalog_json, manifest, temp_dir, versions_json},
};

const UA: &str = "Djinio-tests";

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()
}

fn quiet(_: Progress) {}

/// The names in the folder, sorted.
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

async fn update(knowledge: &Knowledge, server: &Server) -> crate::Result<Option<crate::Installed>> {
    knowledge.update(&server.base(), &quiet, &Cancel::default()).await
}

fn latest_313(knowledge: &Knowledge) -> String {
    let python = knowledge.versions("python", today()).unwrap().unwrap();
    python.cycles.iter().find(|c| c.cycle == "3.13").unwrap().latest.clone().unwrap()
}

/// The app runs these on a multi-threaded runtime.
#[test]
fn downloads_can_move_between_threads() {
    fn send<T: Send>(_: &T) {}
    let dir = temp_dir("send");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    let base = url::Url::parse("http://127.0.0.1:9/").unwrap();
    let cancel = Cancel::default();
    send(&knowledge.manifest(&base));
    send(&knowledge.update(&base, &quiet, &cancel));
    send(&knowledge.refresh_catalog(&base));
}

#[tokio::test]
async fn installs_then_answers_offline() {
    let server = Server::start();
    let dir = temp_dir("install");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    assert!(knowledge.installed().is_none());
    assert!(matches!(knowledge.versions("python", today()), Err(Error::NotInstalled)));

    server.publish("2026-12-21", Some(versions_json("2026-12-21").as_bytes()), None);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let seen = steps.clone();
    let progress = move |p: Progress| seen.lock().unwrap().push(p);
    let installed = knowledge.update(&server.base(), &progress, &Cancel::default()).await.unwrap().unwrap();
    assert_eq!(installed.version, "2026-12-21");
    assert_eq!(installed.products, 4);
    assert_eq!(installed.sources[0].license.as_deref(), Some("MIT"));
    assert_eq!(knowledge.installed(), Some(installed.clone()));
    let last_bytes = steps.lock().unwrap().iter().rev().find(|p| p.total.is_some()).cloned().unwrap();
    assert_eq!(Some(last_bytes.done), last_bytes.total, "progress reaches the size");
    assert!(server.user_agents().iter().all(|ua| ua == UA));

    let node = knowledge.versions("node", today()).unwrap().unwrap();
    assert_eq!((node.id.as_str(), node.cycles[0].cycle.as_str()), ("nodejs", "24"));
    assert_eq!(node.cycles[0].support, Status::Ended { on: NaiveDate::from_ymd_opt(2026, 10, 20) });
    assert!(knowledge.versions("cobol", today()).unwrap().is_none());
    assert_eq!(knowledge.suggestions("pyton", 3).unwrap()[0].id, "python");
    assert_eq!(files(&dir), ["installed.json", "versions-2026-12-21.json"]);

    // Same version again: nothing to download.
    let hits = server.hits("versions-2026-12-21.json");
    assert!(update(&knowledge, &server).await.unwrap().is_none());
    assert_eq!(server.hits("versions-2026-12-21.json"), hits);

    // Another start reads it from disk, without the network.
    drop(knowledge);
    let reopened = Knowledge::open(&dir, UA).unwrap();
    assert_eq!(reopened.installed().map(|i| i.version), Some("2026-12-21".into()));
    assert_eq!(latest_313(&reopened), "3.13.1-2026-12-21");
}

#[tokio::test]
async fn updates_replace_the_previous_file() {
    let server = Server::start();
    let dir = temp_dir("update");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    server.publish("2026-12-20", Some(versions_json("2026-12-20").as_bytes()), None);
    update(&knowledge, &server).await.unwrap().unwrap();

    server.publish("2026-12-21", Some(versions_json("2026-12-21").as_bytes()), None);
    let manifest = knowledge.manifest(&server.base()).await.unwrap();
    assert!(knowledge.has_update(&manifest));
    let installed = update(&knowledge, &server).await.unwrap().unwrap();
    assert_eq!(installed.version, "2026-12-21");
    assert_eq!(latest_313(&knowledge), "3.13.1-2026-12-21");
    assert_eq!(files(&dir), ["installed.json", "versions-2026-12-21.json"], "the old file is gone");

    // A server that went back to an older version is not followed.
    server.publish("2026-12-19", Some(versions_json("2026-12-19").as_bytes()), None);
    assert!(update(&knowledge, &server).await.unwrap().is_none());
    assert_eq!(latest_313(&knowledge), "3.13.1-2026-12-21");
}

/// Installs 2026-12-20, then serves 2026-12-21 broken by `break_it`: the update
/// fails with `check`, and 2026-12-20 stays in use, alone in the folder.
async fn keeps_the_old_version(name: &str, break_it: impl FnOnce(&Server, &[u8]), check: impl FnOnce(&Error) -> bool) {
    let server = Server::start();
    let dir = temp_dir(name);
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    server.publish("2026-12-20", Some(versions_json("2026-12-20").as_bytes()), None);
    update(&knowledge, &server).await.unwrap().unwrap();

    let next = versions_json("2026-12-21");
    server.publish("2026-12-21", Some(next.as_bytes()), None);
    break_it(&server, next.as_bytes());
    let error = update(&knowledge, &server).await.unwrap_err();
    assert!(check(&error), "{name}: {error:?}");

    assert_eq!(knowledge.installed().unwrap().version, "2026-12-20", "{name}");
    assert_eq!(latest_313(&knowledge), "3.13.1-2026-12-20", "{name}");
    assert_eq!(files(&dir), ["installed.json", "versions-2026-12-20.json"], "{name}: nothing half-written");
    assert!(!knowledge.is_updating());
    // And it still opens after a restart.
    drop(knowledge);
    assert_eq!(Knowledge::open(&dir, UA).unwrap().installed().unwrap().version, "2026-12-20");
}

#[tokio::test]
async fn a_bad_hash_is_refused() {
    keeps_the_old_version(
        "hash",
        |server, bytes| {
            // Same size, one byte changed.
            let mut tampered = bytes.to_vec();
            let at = tampered.iter().position(|b| *b == b'K').unwrap();
            tampered[at] = b'X';
            server.file("versions-2026-12-21.json", &tampered);
        },
        |e| matches!(e, Error::Integrity { what: "versions" }),
    )
    .await;
}

#[tokio::test]
async fn a_size_other_than_announced_is_refused() {
    keeps_the_old_version(
        "size",
        |server, bytes| {
            let mut longer = bytes.to_vec();
            longer.extend_from_slice(b"\n\n");
            server.file("versions-2026-12-21.json", &longer);
        },
        |e| matches!(e, Error::Integrity { .. }),
    )
    .await;
    keeps_the_old_version(
        "shorter",
        |server, bytes| server.file("versions-2026-12-21.json", &bytes[..bytes.len() - 1]),
        |e| matches!(e, Error::Integrity { .. }),
    )
    .await;
}

#[tokio::test]
async fn an_interrupted_download_is_refused() {
    keeps_the_old_version(
        "cut",
        |server, bytes| server.cut("versions-2026-12-21.json", bytes, bytes.len() / 2),
        |e| matches!(e, Error::Http(_) | Error::Integrity { .. }),
    )
    .await;
}

#[tokio::test]
async fn a_newer_schema_is_refused() {
    keeps_the_old_version(
        "manifest-schema",
        |server, _| {
            let manifest = server_manifest("2026-12-21").replace(r#""schema": 1"#, r#""schema": 2"#);
            server.file("manifest.json", manifest.as_bytes());
        },
        |e| matches!(e, Error::Schema { found: 2 }),
    )
    .await;
    keeps_the_old_version(
        "file-schema",
        |server, _| {
            let file = versions_json("2026-12-21").replacen(r#""schema": 1"#, r#""schema": 2"#, 1);
            server.publish("2026-12-21", Some(file.as_bytes()), None);
        },
        |e| matches!(e, Error::Schema { found: 2 }),
    )
    .await;
}

fn server_manifest(version: &str) -> String {
    manifest(version, Some(versions_json(version).as_bytes()), None)
}

#[tokio::test]
async fn server_errors_and_odd_manifests_are_refused() {
    keeps_the_old_version(
        "missing-file",
        |server, _| server.status("versions-2026-12-21.json", "404 Not Found"),
        |e| matches!(e, Error::Status { status: 404, .. }),
    )
    .await;
    keeps_the_old_version(
        "outside",
        |server, _| {
            let manifest = server_manifest("2026-12-21").replace("versions-2026-12-21.json", "../versions-2026-12-21.json");
            server.file("manifest.json", manifest.as_bytes());
        },
        |e| matches!(e, Error::Invalid { what: "versions", .. }),
    )
    .await;
    keeps_the_old_version(
        "huge",
        |server, _| {
            let manifest = server_manifest("2026-12-21").replace(r#""size": "#, r#""size": 9"#);
            server.file("manifest.json", manifest.as_bytes());
        },
        |e| matches!(e, Error::TooLarge { .. } | Error::Integrity { .. }),
    )
    .await;
}

#[tokio::test]
async fn a_cancelled_download_leaves_nothing() {
    let server = Server::start();
    let dir = temp_dir("cancel");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    server.publish("2026-12-21", Some(versions_json("2026-12-21").as_bytes()), None);
    let cancel = Cancel::default();
    cancel.cancel();
    let error = knowledge.update(&server.base(), &quiet, &cancel).await.unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert!(knowledge.installed().is_none());
    assert!(files(&dir).is_empty());
}

#[tokio::test]
async fn remove_keeps_the_catalog() {
    let server = Server::start();
    let dir = temp_dir("remove");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    let catalog = catalog_json();
    server.publish("2026-12-21", Some(versions_json("2026-12-21").as_bytes()), Some(catalog.as_bytes()));
    update(&knowledge, &server).await.unwrap().unwrap();
    knowledge.refresh_catalog(&server.base()).await.unwrap();

    knowledge.remove().unwrap();
    assert!(knowledge.installed().is_none());
    assert!(matches!(knowledge.versions("python", today()), Err(Error::NotInstalled)));
    assert_eq!(files(&dir), ["catalog.json"]);
    assert!(Knowledge::open(&dir, UA).unwrap().installed().is_none());
}

#[tokio::test]
async fn a_damaged_file_on_disk_is_ignored_at_start() {
    let server = Server::start();
    let dir = temp_dir("damaged");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    server.publish("2026-12-21", Some(versions_json("2026-12-21").as_bytes()), None);
    update(&knowledge, &server).await.unwrap().unwrap();
    drop(knowledge);

    let file = dir.join("versions-2026-12-21.json");
    let text = fs::read_to_string(&file).unwrap().replace("Python", "Pithon");
    fs::write(&file, text).unwrap();
    // Leftovers of an interrupted write are cleaned too.
    fs::write(dir.join("installed.json.tmp"), "{").unwrap();
    fs::write(dir.join("versions-2026-12-19.json"), "{}").unwrap();

    let reopened = Knowledge::open(&dir, UA).unwrap();
    assert!(reopened.installed().is_none(), "a file that doesn't match its hash is not used");
    assert!(!dir.join("installed.json.tmp").exists() && !dir.join("versions-2026-12-19.json").exists());
    // Downloading again repairs it.
    let installed = update(&reopened, &server).await.unwrap().unwrap();
    assert_eq!(installed.version, "2026-12-21");
    assert_eq!(reopened.versions("python", today()).unwrap().unwrap().name, "Python");
}

#[tokio::test]
async fn the_catalog_is_downloaded_once_and_kept() {
    let server = Server::start();
    let dir = temp_dir("catalog");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    assert!(knowledge.catalog().is_none());
    let catalog = catalog_json();
    server.publish("2026-12-21", None, Some(catalog.as_bytes()));

    let (first, changed) = knowledge.refresh_catalog(&server.base()).await.unwrap();
    assert!(changed);
    assert_eq!(first.models.len(), 2);
    let (_, changed) = knowledge.refresh_catalog(&server.base()).await.unwrap();
    assert!(!changed, "same file: not downloaded again");
    assert_eq!(server.hits("catalog-2026-12-21.json"), 1);
    assert!(knowledge.installed().is_none(), "the catalog doesn't need the versions file");

    // A damaged catalog is refused and the one kept stays.
    let next = catalog.replace("A strong all-rounder.", "A new note.");
    server.publish("2026-12-22", None, Some(next.as_bytes()));
    server.file("catalog-2026-12-22.json", catalog.replace("A strong all-rounder.", "A bad note!!").as_bytes());
    let error = knowledge.refresh_catalog(&server.base()).await.unwrap_err();
    assert!(matches!(error, Error::Integrity { what: "catalog" }), "{error:?}");
    assert_eq!(knowledge.catalog().unwrap().models[0].note.as_deref(), Some("A strong all-rounder."));

    // Offline, the next start still has it.
    drop(knowledge);
    let reopened = Knowledge::open(&dir, UA).unwrap();
    assert_eq!(reopened.catalog().unwrap().models[0].id, "unsloth/Qwen3-8B-GGUF");
    server.status("manifest.json", "503 Service Unavailable");
    assert!(matches!(reopened.refresh_catalog(&server.base()).await, Err(Error::Status { status: 503, .. })));
    assert!(reopened.catalog().is_some());
}

#[tokio::test]
async fn a_manifest_without_the_file_says_so() {
    let server = Server::start();
    let dir = temp_dir("absent");
    let knowledge = Knowledge::open(&dir, UA).unwrap();
    server.publish("2026-12-21", None, None);
    let manifest = knowledge.manifest(&server.base()).await.unwrap();
    assert!(!knowledge.has_update(&manifest));
    let error = knowledge.install(&server.base(), &manifest, &quiet, &Cancel::default()).await.unwrap_err();
    assert!(matches!(error, Error::Missing { what: "versions" }), "{error:?}");
    assert!(matches!(knowledge.refresh_catalog(&server.base()).await, Err(Error::Missing { what: "catalog" })));
}
