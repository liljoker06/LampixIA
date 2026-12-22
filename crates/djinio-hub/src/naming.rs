//! What model and file names tell: parameter counts and quantization types.

/// Quantization label of a GGUF file:
/// `Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf` → `UD-Q4_K_XL`,
/// `mistral-7b-instruct.Q5_K_M.gguf` → `Q5_K_M`. Falls back to the file stem.
pub fn quant_label(file_name: &str) -> String {
    let name = file_name.rsplit('/').next().unwrap_or(file_name);
    let stem = strip_split_suffix(name.strip_suffix(".gguf").unwrap_or(name));
    let tokens: Vec<&str> = stem.split(['-', '.']).collect();
    for (i, token) in tokens.iter().enumerate().rev() {
        if is_quant(token) {
            let quant = token.to_ascii_uppercase();
            return match i.checked_sub(1).map(|p| tokens[p]) {
                Some(prev) if prev.eq_ignore_ascii_case("UD") => format!("UD-{quant}"),
                _ => quant,
            };
        }
    }
    stem.to_owned()
}

/// Removes `-00001-of-00003` from a split GGUF stem.
pub(crate) fn strip_split_suffix(stem: &str) -> &str {
    // "-NNNNN-of-NNNNN" is 15 ASCII bytes; compare bytes so accented names cannot panic.
    let bytes = stem.as_bytes();
    if bytes.len() > 15 {
        let tail = &bytes[bytes.len() - 15..];
        if tail[0] == b'-'
            && &tail[6..10] == b"-of-"
            && tail[1..6].iter().all(u8::is_ascii_digit)
            && tail[10..].iter().all(u8::is_ascii_digit)
        {
            return &stem[..stem.len() - 15];
        }
    }
    stem
}

/// Part number of a split file (1 for `-00001-of-…`), `None` if not split.
pub(crate) fn split_part(stem: &str) -> Option<u32> {
    let stripped = strip_split_suffix(stem);
    (stripped.len() != stem.len()).then(|| stem[stripped.len() + 1..stripped.len() + 6].parse().ok())?
}

/// Only its letters and digits, in lower case: `FLUX.2-klein` and `flux2_klein` are the same.
pub(crate) fn squash(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

fn is_quant(token: &str) -> bool {
    let up = token.to_ascii_uppercase();
    if matches!(up.as_str(), "BF16" | "F16" | "F32" | "FP16" | "FP32" | "FP8") {
        return true;
    }
    if up.starts_with("MXFP4") || up.starts_with("NVFP4") {
        return true;
    }
    let rest = up.strip_prefix("IQ").or_else(|| up.strip_prefix("TQ")).or_else(|| up.strip_prefix('Q'));
    rest.is_some_and(|r| {
        r.starts_with(|c: char| c.is_ascii_digit())
            && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Parameter counts read from a model name: `Qwen4-35B-A3B` → (35 billion, 3 billion active),
/// `SmolLM2-360M` → 360 million, `Mixtral-8x7B` → 56 billion.
pub fn params_from_name(name: &str) -> (Option<u64>, Option<u64>) {
    let name = name.rsplit('/').next().unwrap_or(name);
    let mut total = None;
    let mut active = None;
    // Not split on '.': "1.5B" is one token.
    for token in name.split(['-', '_', ' ']) {
        if let Some(rest) = token.strip_prefix(['A', 'a'])
            && let Some(n) = count(rest)
        {
            active.get_or_insert(n);
        } else if let Some(n) = count(token) {
            total.get_or_insert(n);
        }
    }
    (total, active)
}

/// `7B`, `1.5B`, `360M`, `8x7B` → number of parameters.
fn count(token: &str) -> Option<u64> {
    let (factor, number) = match token.split_once(['x', 'X']) {
        Some((experts, rest)) => (experts.parse::<f64>().ok()?, rest),
        None => (1.0, token),
    };
    let unit = number.chars().last()?;
    let digits = &number[..number.len() - unit.len_utf8()];
    let scale = match unit {
        'B' | 'b' => 1e9,
        'M' | 'm' => 1e6,
        'T' | 't' => 1e12,
        _ => return None,
    };
    if digits.is_empty() || !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    Some((factor * value * scale) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quant_labels() {
        assert_eq!(quant_label("Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf"), "UD-Q4_K_XL");
        assert_eq!(quant_label("Q8_0/Qwen4-35B-A3B-Q8_0-00002-of-00002.gguf"), "Q8_0");
        assert_eq!(quant_label("mistral-7b-instruct-v0.2.Q5_K_M.gguf"), "Q5_K_M");
        assert_eq!(quant_label("Llama-3.2-1B-Instruct-IQ3_XXS.gguf"), "IQ3_XXS");
        assert_eq!(quant_label("model-bf16.gguf"), "BF16");
        assert_eq!(quant_label("gpt-oss-20b-mxfp4.gguf"), "MXFP4");
        assert_eq!(quant_label("Model.i1-q4_k_m.gguf"), "Q4_K_M");
        assert_eq!(quant_label("weird-name.gguf"), "weird-name");
    }

    #[test]
    fn handles_split_suffixes() {
        assert_eq!(strip_split_suffix("A-Q8_0-00001-of-00003"), "A-Q8_0");
        assert_eq!(strip_split_suffix("A-Q8_0"), "A-Q8_0");
        assert_eq!(split_part("A-Q8_0-00002-of-00003"), Some(2));
        assert_eq!(split_part("A-Q8_0"), None);
    }

    #[test]
    fn reads_parameter_counts() {
        assert_eq!(params_from_name("unsloth/Qwen4-35B-A3B-GGUF"), (Some(35_000_000_000), Some(3_000_000_000)));
        assert_eq!(params_from_name("Llama-3.2-1B-Instruct"), (Some(1_000_000_000), None));
        assert_eq!(params_from_name("Qwen2.5-Coder-1.5B"), (Some(1_500_000_000), None));
        assert_eq!(params_from_name("SmolLM2-360M-Instruct"), (Some(360_000_000), None));
        assert_eq!(params_from_name("Mixtral-8x7B-v0.1"), (Some(56_000_000_000), None));
        assert_eq!(params_from_name("gpt-oss-20b"), (Some(20_000_000_000), None));
        assert_eq!(params_from_name("phi-4"), (None, None));
        assert_eq!(params_from_name("Modèle-é"), (None, None)); // no panic on accents
        assert_eq!(strip_split_suffix("modèle-été-00001-of-0000é"), "modèle-été-00001-of-0000é");
    }
}
