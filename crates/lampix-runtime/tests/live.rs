//! Read-only checks against this machine: `cargo test -p lampix-runtime --test live -- --ignored --nocapture`.
//! They only look (package manager lists, HTTP probes, files): nothing is installed, started or stopped.

use std::time::Instant;

use lampix_runtime::Engines;

#[tokio::test]
#[ignore = "reads this machine's installed runtimes"]
async fn prints_the_status_of_every_runtime() {
    let data_dir = std::env::temp_dir().join("lampix-runtime-live");
    let engines = Engines::new(reqwest::Client::new(), data_dir);

    let started = Instant::now();
    let statuses = engines.status_all().await;
    let cold = started.elapsed();
    let started = Instant::now();
    let again = engines.status_all().await;
    let warm = started.elapsed();

    for status in &statuses {
        println!("{}", serde_json::to_string_pretty(status).unwrap());
    }
    println!("status_all: {cold:?} (cold), {warm:?} (cached)");
    assert_eq!(statuses.len(), Engines::IDS.len());
    assert_eq!(statuses, again, "two calls in a row agree");
}
