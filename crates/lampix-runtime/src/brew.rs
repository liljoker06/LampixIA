//! Homebrew on macOS: formulae (`ollama`) and casks (`lm-studio`).

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use lampix_core::{Cancel, Progress};
use serde::Deserialize;

use crate::{
    Error, ProgressFn, Result, command,
    package::{Entry, Verb},
    paths,
};

const OPERATION_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Formula {
    pub name: &'static str,
    pub cask: bool,
}

impl Formula {
    fn kind_flag(self) -> &'static str {
        if self.cask { "--cask" } else { "--formula" }
    }
}

pub(crate) fn exe() -> Option<PathBuf> {
    paths::first_file(["/opt/homebrew/bin/brew", "/usr/local/bin/brew"].map(PathBuf::from))
        .or_else(|| paths::find_in_path("brew"))
}

/// `brew list --versions`, then `brew outdated` for the available version.
pub(crate) fn lookup_blocking(brew: &Path, formula: Formula) -> Option<Option<Entry>> {
    let listed = command::std_command(brew)
        .args(["list", "--versions", formula.kind_flag(), formula.name])
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .output()
        .ok()?;
    let Some(version) = parse_versions(&String::from_utf8_lossy(&listed.stdout), formula.name) else {
        return Some(None);
    };
    let available = command::std_command(brew)
        .args(["outdated", "--json=v2", formula.kind_flag(), formula.name])
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .output()
        .ok()
        .and_then(|o| parse_outdated(&o.stdout, formula.name));
    Some(Some(Entry { version, available }))
}

/// "ollama 0.5.7" (several versions possible: the last one is the newest).
pub(crate) fn parse_versions(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut tokens = line.split_whitespace();
        (tokens.next()? == name).then(|| tokens.last()).flatten().map(str::to_owned)
    })
}

#[derive(Deserialize)]
struct Outdated {
    #[serde(default)]
    formulae: Vec<OutdatedItem>,
    #[serde(default)]
    casks: Vec<OutdatedItem>,
}

#[derive(Deserialize)]
struct OutdatedItem {
    name: String,
    current_version: Option<String>,
}

pub(crate) fn parse_outdated(json: &[u8], name: &str) -> Option<String> {
    let outdated: Outdated = serde_json::from_slice(json).ok()?;
    outdated
        .formulae
        .into_iter()
        .chain(outdated.casks)
        .find(|item| item.name == name)?
        .current_version
}

pub(crate) async fn apply(
    brew: &Path,
    verb: Verb,
    formula: Formula,
    name: &str,
    progress: ProgressFn<'_>,
    cancel: &Cancel,
) -> Result<()> {
    progress(Progress::step(verb.message(name, "Homebrew")));
    let action = match verb {
        Verb::Install => "install",
        Verb::Upgrade => "upgrade",
        Verb::Uninstall => "uninstall",
    };
    let mut cmd = command::command(brew);
    cmd.args([action, formula.kind_flag(), formula.name])
        .env("NONINTERACTIVE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1");
    let output = command::run(cmd, "brew", Some(cancel), Some(OPERATION_TIMEOUT), &mut |line| {
        if let Some(step) = line.strip_prefix("==> ") {
            progress(Progress::step(step.chars().take(140).collect::<String>()));
        }
    })
    .await?;
    if output.success {
        Ok(())
    } else {
        Err(Error::Command { program: "brew".into(), message: output.tail(3) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_installed_versions() {
        assert_eq!(parse_versions("ollama 0.5.7\n", "ollama").as_deref(), Some("0.5.7"));
        assert_eq!(parse_versions("lm-studio 0.3.8 0.3.9\n", "lm-studio").as_deref(), Some("0.3.9"));
        assert_eq!(parse_versions("", "ollama"), None);
        assert_eq!(parse_versions("ollama-extra 1.0\n", "ollama"), None);
    }

    #[test]
    fn reads_outdated_json() {
        let json = br#"{"formulae":[{"name":"ollama","installed_versions":["0.5.7"],"current_version":"0.6.0"}],"casks":[]}"#;
        assert_eq!(parse_outdated(json, "ollama").as_deref(), Some("0.6.0"));
        let casks = br#"{"formulae":[],"casks":[{"name":"lm-studio","installed_versions":["0.3.9"],"current_version":"0.4.31"}]}"#;
        assert_eq!(parse_outdated(casks, "lm-studio").as_deref(), Some("0.4.31"));
        assert_eq!(parse_outdated(br#"{"formulae":[],"casks":[]}"#, "ollama"), None);
        assert_eq!(parse_outdated(b"not json", "ollama"), None);
    }
}
