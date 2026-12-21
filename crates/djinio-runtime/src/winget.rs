//! winget, the Windows package manager. Its output follows the system's language
//! ("Available", "Disponible"…), so rows are read by position around the package id,
//! never by column titles.

use std::{path::Path, path::PathBuf, time::Duration};

use djinio_core::{Cancel, Progress};
use djinio_i18n::{pick, tr};

use crate::{
    Error, ProgressFn, Result,
    command::{self, is_progress_bar},
    package::{Entry, Verb, of},
    paths,
    version::looks_like_version,
};

/// The update is not applicable: already up to date.
const UPDATE_NOT_APPLICABLE: i32 = 0x8A15_002B_u32 as i32;
/// The package is already installed.
const PACKAGE_ALREADY_INSTALLED: i32 = 0x8A15_0061_u32 as i32;
const OPERATION_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// winget's executable, if this machine has it.
pub(crate) fn exe() -> Option<PathBuf> {
    paths::find_in_path("winget.exe").or_else(|| {
        let alias = paths::local_app_data()?.join(r"Microsoft\WindowsApps\winget.exe");
        paths::is_file(&alias).then_some(alias)
    })
}

/// `winget list --id <id> -e`. `None` if winget did not run, `Some(None)` if not installed.
pub(crate) fn lookup_blocking(winget: &Path, id: &str) -> Option<Option<Entry>> {
    let output = command::std_command(winget)
        .args(["list", "--id", id, "-e", "--accept-source-agreements", "--disable-interactivity"])
        .output()
        .ok()?;
    let mut bytes = output.stdout;
    bytes.extend_from_slice(&output.stderr);
    Some(parse_list(&command::lines(&bytes), id))
}

/// The row of `id` in `winget list`: what follows the id is the version, then the available
/// version when there is one, then the source.
pub(crate) fn parse_list(lines: &[String], id: &str) -> Option<Entry> {
    lines.iter().find_map(|line| {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let at = tokens.iter().position(|t| is_id(t, id))?;
        let rest = merge_comparisons(&tokens[at + 1..]);
        let version = rest.first()?.clone();
        let available = match rest.len() {
            0 | 1 => None,
            2 if is_source(&rest[1]) => None,
            _ => Some(rest[1].clone()).filter(|v| looks_like_version(v.trim_start_matches(['<', '>', ' ']))),
        };
        Some(Entry { version, available })
    })
}

/// The id, possibly cut by winget with an ellipsis when the console is narrow.
fn is_id(token: &str, id: &str) -> bool {
    if token.eq_ignore_ascii_case(id) {
        return true;
    }
    token
        .strip_suffix('…')
        .is_some_and(|start| start.len() >= 4 && id.to_lowercase().starts_with(&start.to_lowercase()))
}

fn is_source(token: &str) -> bool {
    ["winget", "msstore"].iter().any(|s| token.eq_ignore_ascii_case(s))
}

/// winget writes unknown bounds as "< 1.2.3": keep them as one token.
fn merge_comparisons(tokens: &[&str]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    let mut prefix: Option<&str> = None;
    for token in tokens {
        if matches!(*token, "<" | ">") {
            prefix = Some(token);
        } else if let Some(p) = prefix.take() {
            merged.push(format!("{p} {token}"));
        } else {
            merged.push((*token).to_owned());
        }
    }
    merged
}

fn args(verb: Verb, id: &str) -> Vec<&str> {
    let mut args = vec![verb_arg(verb), "--id", id, "-e", "--silent", "--disable-interactivity"];
    args.push("--accept-source-agreements");
    if verb != Verb::Uninstall {
        args.extend(["--accept-package-agreements", "--source", "winget"]);
    }
    args
}

fn verb_arg(verb: Verb) -> &'static str {
    match verb {
        Verb::Install => "install",
        Verb::Upgrade => "upgrade",
        Verb::Uninstall => "uninstall",
    }
}

/// Installs, upgrades or uninstalls `id`, reporting winget's own lines and its download bar.
pub(crate) async fn apply(
    winget: &Path,
    verb: Verb,
    id: &str,
    name: &str,
    progress: ProgressFn<'_>,
    cancel: &Cancel,
) -> Result<()> {
    progress(Progress::step(verb.message(name, "winget")));
    let mut cmd = command::command(winget);
    cmd.args(args(verb, id));
    let of_name = of(name);
    let downloading = tr!("Downloading {name}…", "Téléchargement {of_name}…", "Descargando {name}…");
    let output = command::run(cmd, "winget", Some(cancel), Some(OPERATION_TIMEOUT), &mut |line| {
        if let Some((done, total)) = parse_transfer(line) {
            progress(Progress::bytes(downloading.clone(), done, Some(total)));
        } else if !is_progress_bar(line) && !line.starts_with("http") {
            progress(Progress::step(line.chars().take(140).collect::<String>()));
        }
    })
    .await?;
    let accepted = match verb {
        Verb::Uninstall => output.success,
        _ => output.success || matches!(output.code, Some(UPDATE_NOT_APPLICABLE | PACKAGE_ALREADY_INSTALLED)),
    };
    if accepted {
        return Ok(());
    }
    let code = output.code.map_or_else(
        || pick("interrupted", "interrompu", "interrumpido").to_owned(),
        |c| {
            let hex = format!("0x{:08X}", c as u32);
            tr!("code {hex}", "code {hex}", "código {hex}")
        },
    );
    Err(Error::Command { program: "winget".into(), message: format!("{} ({code})", output.tail(3)) })
}

/// "12.0 MB / 48.5 MB" (or "1,50 Mo / 3,00 Mo") in a winget download bar, in bytes.
pub(crate) fn parse_transfer(line: &str) -> Option<(u64, u64)> {
    let (left, right) = line.split_once('/')?;
    let done = size_at_end(left)?;
    let total = size_at_start(right)?;
    (total > 0 && done <= total).then_some((done, total))
}

fn size_at_end(text: &str) -> Option<u64> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    match tokens.as_slice() {
        [.., number, unit] if unit_factor(unit).is_some() => size(number, unit),
        [.., joined] => split_joined(joined),
        [] => None,
    }
}

fn size_at_start(text: &str) -> Option<u64> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    match tokens.as_slice() {
        [number, unit, ..] if unit_factor(unit).is_some() => size(number, unit),
        [joined, ..] => split_joined(joined),
        [] => None,
    }
}

/// "48.5MB".
fn split_joined(token: &str) -> Option<u64> {
    let at = token.find(|c: char| c.is_alphabetic())?;
    size(&token[..at], &token[at..])
}

fn size(number: &str, unit: &str) -> Option<u64> {
    let value: f64 = number.replace(',', ".").parse().ok()?;
    let bytes = value * unit_factor(unit)? as f64;
    (bytes.is_finite() && bytes >= 0.0).then_some(bytes as u64)
}

fn unit_factor(unit: &str) -> Option<u64> {
    Some(match unit {
        "B" | "o" | "bytes" | "octets" => 1,
        "KB" | "Ko" | "kB" | "KiB" | "Kio" => 1 << 10,
        "MB" | "Mo" | "MiB" | "Mio" => 1 << 20,
        "GB" | "Go" | "GiB" | "Gio" => 1 << 30,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        command::lines(text.as_bytes())
    }

    const FRENCH: &str = "Nom                   ID            Version Disponible Source\r\n\
        -------------------------------------------------------------\r\n\
        Ollama version 0.33.2 Ollama.Ollama 0.33.2  0.40.25    winget\r\n";

    #[test]
    fn reads_a_french_row_with_an_update() {
        let entry = parse_list(&lines(FRENCH), "Ollama.Ollama").unwrap();
        assert_eq!(entry, Entry { version: "0.33.2".into(), available: Some("0.40.25".into()) });
    }

    #[test]
    fn reads_an_english_row_through_spinner_garbage() {
        let text = "\r   - \r   \\ \r   | \r   / \r\r\nName      ID                   Version Available Source\r\n\
            ----------------------------------------------------------\r\n\
            LM Studio ElementLabs.LMStudio 0.3.9   0.4.31    winget\r\n";
        let entry = parse_list(&lines(text), "ElementLabs.LMStudio").unwrap();
        assert_eq!(entry, Entry { version: "0.3.9".into(), available: Some("0.4.31".into()) });
    }

    #[test]
    fn reads_an_up_to_date_row() {
        let text = "Name   ID            Version Source\n------\nOllama Ollama.Ollama 0.40.25 winget\n";
        let entry = parse_list(&lines(text), "ollama.ollama").unwrap();
        assert_eq!(entry, Entry { version: "0.40.25".into(), available: None });
    }

    #[test]
    fn reads_a_row_without_source_and_odd_versions() {
        let text = "Name ID Version\n---\nThing Vendor.Thing < 1.2.3\n";
        let entry = parse_list(&lines(text), "Vendor.Thing").unwrap();
        assert_eq!(entry.version, "< 1.2.3");
        assert_eq!(entry.available, None);
    }

    #[test]
    fn reads_a_truncated_id() {
        let text = "Name ID Version\n---\nLM Studio ElementLabs.LMS… 0.4.31 winget\n";
        let entry = parse_list(&lines(text), "ElementLabs.LMStudio").unwrap();
        assert_eq!(entry.version, "0.4.31");
    }

    #[test]
    fn not_installed_gives_none() {
        for text in [
            "Aucun package installé ne correspond aux critères saisis.\r\n",
            "No installed package found matching input criteria.\r\n",
            "",
        ] {
            assert_eq!(parse_list(&lines(text), "ElementLabs.LMStudio"), None);
        }
    }

    #[test]
    fn parses_download_bars() {
        let mib = 1 << 20;
        assert_eq!(parse_transfer("  ██████▒▒▒▒  12.0 MB / 48.5 MB"), Some((12 * mib, 48 * mib + mib / 2)));
        assert_eq!(parse_transfer("██▒▒ 1,50 Mo / 3,00 Mo"), Some((mib * 3 / 2, 3 * mib)));
        assert_eq!(parse_transfer("██ 512KB / 1MB"), Some((512 << 10, mib)));
        assert_eq!(parse_transfer("██▒▒ 45%"), None);
        assert_eq!(parse_transfer("https://github.com/ollama/ollama/releases/download/v1/OllamaSetup.exe"), None);
    }

    #[test]
    fn uninstall_does_not_take_package_agreements() {
        assert!(!args(Verb::Uninstall, "X").contains(&"--accept-package-agreements"));
        assert!(args(Verb::Install, "X").contains(&"--accept-package-agreements"));
        assert_eq!(args(Verb::Upgrade, "X")[0], "upgrade");
    }
}
