//! On its own: `end_all` would end the commands of the other tests too.
#![cfg(unix)]

use std::time::Duration;

use djinio_shell::{Event, Running, end_all};

#[tokio::test]
async fn closing_the_app_ends_the_commands_at_work() {
    let file = std::env::temp_dir().join(format!("djinio-shell-exit-{}.txt", std::process::id()));
    let line = format!("sh -c 'sleep 3; echo late > \"{}\"'", file.display());
    let mut running = Running::start(&line, &std::env::temp_dir(), false).unwrap();
    let wait = tokio::time::timeout(Duration::from_millis(700), running.next()).await;
    assert!(wait.is_err(), "it was still running: {wait:?}");
    end_all();
    let event = running.next().await.unwrap();
    let Event::Ended(ended) = event else { panic!("{event:?}") };
    assert!(ended.elapsed < Duration::from_secs(3) && ended.exit_code.is_none(), "{ended:?}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!file.exists(), "a program outlived the app");
}
