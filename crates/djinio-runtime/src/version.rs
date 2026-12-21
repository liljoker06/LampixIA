//! Version strings: "0.33.2", "v0.40.25", "0.10.1.post1".

/// Starts like a version number.
pub(crate) fn looks_like_version(text: &str) -> bool {
    text.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit())
}

/// Numeric parts, ignoring any suffix: "0.10.1.post1" -> [0, 10, 1].
fn parts(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map_while(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

/// `candidate` is strictly newer than `current`.
pub(crate) fn newer(candidate: &str, current: &str) -> bool {
    let (a, b) = (parts(candidate), parts(current));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let len = a.len().max(b.len());
    let pad = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..len).map(|i| pad(&a, i).cmp(&pad(&b, i))).find(|o| o.is_ne()) == Some(std::cmp::Ordering::Greater)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numerically() {
        assert!(newer("0.40.25", "0.33.2"));
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(newer("0.10.1.post1", "0.10.0"));
        assert!(!newer("0.33.2", "0.33.2"));
        assert!(!newer("0.33", "0.33.0"));
        assert!(!newer("0.3.9", "0.4.31"));
        assert!(!newer("unknown", "0.1"));
    }

    #[test]
    fn detects_versions() {
        assert!(looks_like_version("0.33.2"));
        assert!(looks_like_version("v1"));
        assert!(!looks_like_version("winget"));
    }
}
