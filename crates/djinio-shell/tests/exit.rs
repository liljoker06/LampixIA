//! On its own: `end_all` would end the commands of the other tests too.
#![cfg(unix)]

use std::time::Duration;

use djinio_shell::{Output, end_all, run};

#[tokio::test]
async fn closing_the_app_ends_the_commands_at_work() {
    let file = std::env::temp_dir().join(format!("djinio-shell-exit-{}.txt", std::process::id()));
    let line = format!("sh -c 'sleep 3; echo late > \"{}\"'", file.display());
    let mut output = Output::default();
    let dir = std::env::temp_dir();
    let closing = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        end_all();
    };
    let (ended, ()) = tokio::join!(run(&line, &dir, Duration::from_secs(30), &mut output, |_| {}), closing);
    let ended = ended.unwrap();
    assert!(ended.elapsed < Duration::from_secs(3) && ended.exit_code.is_none(), "{ended:?}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!file.exists(), "a program outlived the app");
}
