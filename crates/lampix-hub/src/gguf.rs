//! Reads the metadata at the start of a GGUF file: enough to size the KV cache
//! without downloading the model. The architecture keys sit in the first few
//! kilobytes, before the (large) tokenizer arrays.

use lampix_i18n::tr;
use serde::{Deserialize, Serialize};

/// Also read back from the curated catalog (`lampix-knowledge`): absent keys stay unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GgufMeta {
    pub architecture: Option<String>,
    /// `general.type`: "model", or "adapter" for LoRA files.
    pub kind: Option<String>,
    pub name: Option<String>,
    pub size_label: Option<String>,
    pub block_count: Option<u32>,
    pub context_length: Option<u64>,
    pub embedding_length: Option<u64>,
    pub head_count: Option<u32>,
    /// Largest KV head count (some models vary it per layer).
    pub head_count_kv: Option<u32>,
    pub key_length: Option<u32>,
    pub value_length: Option<u32>,
    pub expert_count: Option<u32>,
    pub expert_used_count: Option<u32>,
    /// Layers that keep a KV cache. Hybrid models (recurrent or linear layers)
    /// cache only their full-attention layers.
    pub attention_layers: Option<u32>,
}

impl GgufMeta {
    /// KV cache bytes per token of context, in f16, when the shape is known.
    pub fn kv_bytes_per_token(&self) -> Option<u64> {
        let layers = u64::from(self.attention_layers.or(self.block_count)?);
        let heads = u64::from(self.head_count_kv.or(self.head_count)?);
        let head_dim = || Some(self.embedding_length? / u64::from(self.head_count?.max(1)));
        let key = self.key_length.map(u64::from).or_else(head_dim)?;
        let value = self.value_length.map(u64::from).unwrap_or(key);
        Some(layers * heads * (key + value) * 2)
    }
}

/// Parses as much metadata as `bytes` holds; a truncated buffer is not an error.
/// The error says why the data is not a usable GGUF header, in the current language.
pub fn parse_metadata(bytes: &[u8]) -> Result<GgufMeta, String> {
    let truncated = || tr!("truncated header", "en-tête tronqué", "encabezado truncado");
    let mut r = Reader { bytes, pos: 0 };
    if r.take(4) != Some(b"GGUF".as_slice()) {
        return Err(tr!("not a GGUF file", "ce n'est pas un fichier GGUF", "no es un archivo GGUF"));
    }
    let version = r.u32().ok_or_else(truncated)?;
    if version < 2 {
        return Err(tr!(
            "GGUF version {version} is not supported",
            "version GGUF {version} non prise en charge",
            "la versión {version} de GGUF no es compatible",
        ));
    }
    let _tensor_count = r.u64().ok_or_else(truncated)?;
    let kv_count = r.u64().ok_or_else(truncated)?;

    let mut meta = GgufMeta::default();
    let mut recurrent_layers: Option<Vec<u64>> = None;
    let mut kv_heads_per_layer: Option<Vec<u64>> = None;
    let mut full_attention_interval: Option<u64> = None;

    for _ in 0..kv_count {
        let Some(key) = r.string() else { break };
        let Some(kind) = r.u32() else { break };
        let arch = meta.architecture.as_deref().unwrap_or("");
        let field = key.strip_prefix(arch).and_then(|k| k.strip_prefix('.')).unwrap_or("");

        let read = match (key.as_str(), field) {
            ("general.architecture", _) => r.string().map(|v| meta.architecture = Some(v)),
            ("general.type", _) if kind == STRING => r.string().map(|v| meta.kind = Some(v)),
            ("general.name", _) => r.string().map(|v| meta.name = Some(v)),
            ("general.size_label", _) => r.string().map(|v| meta.size_label = Some(v)),
            (_, "block_count") => r.uint(kind).map(|v| meta.block_count = Some(v as u32)),
            (_, "context_length") => r.uint(kind).map(|v| meta.context_length = Some(v)),
            (_, "embedding_length") => r.uint(kind).map(|v| meta.embedding_length = Some(v)),
            (_, "attention.head_count") => r.uint_or_max(kind).map(|v| meta.head_count = Some(v as u32)),
            (_, "attention.head_count_kv") => r.uint_list(kind).map(|v| {
                meta.head_count_kv = v.iter().copied().max().map(|m| m as u32);
                if v.len() > 1 {
                    kv_heads_per_layer = Some(v);
                }
            }),
            (_, "attention.key_length") => r.uint(kind).map(|v| meta.key_length = Some(v as u32)),
            (_, "attention.value_length") => r.uint(kind).map(|v| meta.value_length = Some(v as u32)),
            (_, "expert_count") => r.uint(kind).map(|v| meta.expert_count = Some(v as u32)),
            (_, "expert_used_count") => r.uint(kind).map(|v| meta.expert_used_count = Some(v as u32)),
            (_, "attention.recurrent_layers") => r.uint_list(kind).map(|v| recurrent_layers = Some(v)),
            (_, "full_attention_interval") => r.uint(kind).map(|v| full_attention_interval = Some(v)),
            _ => r.skip(kind),
        };
        if read.is_none() {
            break; // end of the buffer
        }
    }

    meta.attention_layers = if let Some(flags) = recurrent_layers {
        Some(flags.iter().filter(|&&f| f == 0).count() as u32)
    } else if let Some(per_layer) = kv_heads_per_layer {
        Some(per_layer.iter().filter(|&&h| h > 0).count() as u32)
    } else if let (Some(interval), Some(blocks)) = (full_attention_interval, meta.block_count) {
        Some(blocks / interval.max(1) as u32)
    } else {
        meta.block_count
    };
    Ok(meta)
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

// GGUF value types.
const UINT8: u32 = 0;
const INT8: u32 = 1;
const UINT16: u32 = 2;
const INT16: u32 = 3;
const UINT32: u32 = 4;
const INT32: u32 = 5;
const FLOAT32: u32 = 6;
const BOOL: u32 = 7;
const STRING: u32 = 8;
const ARRAY: u32 = 9;
const UINT64: u32 = 10;
const INT64: u32 = 11;
const FLOAT64: u32 = 12;

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<String> {
        let len = usize::try_from(self.u64()?).ok()?;
        Some(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    fn scalar_size(kind: u32) -> Option<usize> {
        Some(match kind {
            UINT8 | INT8 | BOOL => 1,
            UINT16 | INT16 => 2,
            UINT32 | INT32 | FLOAT32 => 4,
            UINT64 | INT64 | FLOAT64 => 8,
            _ => return None,
        })
    }

    /// An unsigned integer of any width (negative values read as 0).
    fn uint(&mut self, kind: u32) -> Option<u64> {
        let bytes = self.take(Self::scalar_size(kind)?)?;
        Some(match kind {
            UINT8 | BOOL => u64::from(bytes[0]),
            INT8 => (bytes[0] as i8).max(0) as u64,
            UINT16 => u64::from(u16::from_le_bytes(bytes.try_into().ok()?)),
            INT16 => i16::from_le_bytes(bytes.try_into().ok()?).max(0) as u64,
            UINT32 => u64::from(u32::from_le_bytes(bytes.try_into().ok()?)),
            INT32 => i32::from_le_bytes(bytes.try_into().ok()?).max(0) as u64,
            UINT64 => u64::from_le_bytes(bytes.try_into().ok()?),
            INT64 => i64::from_le_bytes(bytes.try_into().ok()?).max(0) as u64,
            _ => return Some(0), // floats: not an integer field
        })
    }

    /// A scalar, or the list of an integer array.
    fn uint_list(&mut self, kind: u32) -> Option<Vec<u64>> {
        if kind != ARRAY {
            return self.uint(kind).map(|v| vec![v]);
        }
        let item = self.u32()?;
        let count = self.u64()?;
        if Self::scalar_size(item).is_none() || count > 1 << 20 {
            self.skip_items(item, count)?;
            return Some(Vec::new());
        }
        (0..count).map(|_| self.uint(item)).collect()
    }

    fn uint_or_max(&mut self, kind: u32) -> Option<u64> {
        Some(self.uint_list(kind)?.into_iter().max().unwrap_or(0))
    }

    fn skip(&mut self, kind: u32) -> Option<()> {
        match kind {
            STRING => {
                let len = usize::try_from(self.u64()?).ok()?;
                self.take(len).map(drop)
            }
            ARRAY => {
                let item = self.u32()?;
                let count = self.u64()?;
                self.skip_items(item, count)
            }
            _ => self.take(Self::scalar_size(kind)?).map(drop),
        }
    }

    fn skip_items(&mut self, item: u32, count: u64) -> Option<()> {
        if let Some(size) = Self::scalar_size(item) {
            return self.take(usize::try_from(count).ok()?.checked_mul(size)?).map(drop);
        }
        for _ in 0..count {
            self.skip(item)?;
        }
        Some(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Minimal GGUF writer for tests.
    #[derive(Default)]
    pub(crate) struct Writer {
        kvs: Vec<u8>,
        count: u64,
    }

    impl Writer {
        fn key(&mut self, key: &str, kind: u32) -> &mut Self {
            self.kvs.extend((key.len() as u64).to_le_bytes());
            self.kvs.extend(key.as_bytes());
            self.kvs.extend(kind.to_le_bytes());
            self.count += 1;
            self
        }
        pub(crate) fn string(&mut self, key: &str, value: &str) -> &mut Self {
            self.key(key, STRING);
            self.kvs.extend((value.len() as u64).to_le_bytes());
            self.kvs.extend(value.as_bytes());
            self
        }
        pub(crate) fn u32(&mut self, key: &str, value: u32) -> &mut Self {
            self.key(key, UINT32);
            self.kvs.extend(value.to_le_bytes());
            self
        }
        pub(crate) fn f32(&mut self, key: &str, value: f32) -> &mut Self {
            self.key(key, FLOAT32);
            self.kvs.extend(value.to_le_bytes());
            self
        }
        pub(crate) fn u32_array(&mut self, key: &str, values: &[u32]) -> &mut Self {
            self.key(key, ARRAY);
            self.kvs.extend(UINT32.to_le_bytes());
            self.kvs.extend((values.len() as u64).to_le_bytes());
            for v in values {
                self.kvs.extend(v.to_le_bytes());
            }
            self
        }
        pub(crate) fn strings(&mut self, key: &str, values: &[&str]) -> &mut Self {
            self.key(key, ARRAY);
            self.kvs.extend(STRING.to_le_bytes());
            self.kvs.extend((values.len() as u64).to_le_bytes());
            for v in values {
                self.kvs.extend((v.len() as u64).to_le_bytes());
                self.kvs.extend(v.as_bytes());
            }
            self
        }
        pub(crate) fn build(&self) -> Vec<u8> {
            let mut out = b"GGUF".to_vec();
            out.extend(3u32.to_le_bytes());
            out.extend(0u64.to_le_bytes());
            out.extend(self.count.to_le_bytes());
            out.extend(&self.kvs);
            out
        }
    }

    fn llama_like() -> Vec<u8> {
        Writer::default()
            .string("general.architecture", "llama")
            .string("general.name", "Test 8B")
            .f32("general.sampling.temp", 0.7)
            .u32("llama.block_count", 32)
            .u32("llama.context_length", 131_072)
            .u32("llama.embedding_length", 4096)
            .u32("llama.attention.head_count", 32)
            .u32("llama.attention.head_count_kv", 8)
            .strings("tokenizer.ggml.tokens", &["a", "b", "c"])
            .build()
    }

    #[test]
    fn reads_a_dense_model() {
        let meta = parse_metadata(&llama_like()).unwrap();
        assert_eq!(meta.architecture.as_deref(), Some("llama"));
        assert_eq!(meta.block_count, Some(32));
        assert_eq!(meta.context_length, Some(131_072));
        assert_eq!(meta.head_count_kv, Some(8));
        assert_eq!(meta.attention_layers, Some(32));
        // 32 layers × 8 heads × (128 + 128) × 2 bytes = 128 KiB per token
        assert_eq!(meta.kv_bytes_per_token(), Some(131_072));
    }

    #[test]
    fn keeps_what_it_read_from_a_truncated_buffer() {
        let bytes = llama_like();
        let cut = bytes.windows(17).position(|w| w == b"llama.context_len").unwrap();
        let meta = parse_metadata(&bytes[..cut + 5]).unwrap();
        assert_eq!(meta.block_count, Some(32));
        assert_eq!(meta.context_length, None);
    }

    #[test]
    fn counts_only_attention_layers_of_hybrid_models() {
        let interval = Writer::default()
            .string("general.architecture", "qwen4exp")
            .u32("qwen4exp.block_count", 40)
            .u32("qwen4exp.attention.head_count", 16)
            .u32("qwen4exp.attention.head_count_kv", 2)
            .u32("qwen4exp.attention.key_length", 256)
            .u32("qwen4exp.attention.value_length", 256)
            .u32("qwen4exp.full_attention_interval", 4)
            .build();
        let meta = parse_metadata(&interval).unwrap();
        assert_eq!(meta.attention_layers, Some(10));
        assert_eq!(meta.kv_bytes_per_token(), Some(10 * 2 * 512 * 2));

        let flags = Writer::default()
            .string("general.architecture", "hybrid")
            .u32("hybrid.block_count", 4)
            .u32_array("hybrid.attention.recurrent_layers", &[1, 1, 0, 1])
            .build();
        assert_eq!(parse_metadata(&flags).unwrap().attention_layers, Some(1));

        let per_layer = Writer::default()
            .string("general.architecture", "openelm")
            .u32("openelm.block_count", 3)
            .u32_array("openelm.attention.head_count_kv", &[0, 4, 6])
            .build();
        let meta = parse_metadata(&per_layer).unwrap();
        assert_eq!((meta.head_count_kv, meta.attention_layers), (Some(6), Some(2)));
    }

    #[test]
    fn rejects_non_gguf_data() {
        assert_eq!(parse_metadata(b"<html>"), Err("not a GGUF file".to_owned()));
        assert_eq!(parse_metadata(b"GGUF\x01\0\0\0"), Err("GGUF version 1 is not supported".to_owned()));
        assert_eq!(parse_metadata(b"GGUF\x03"), Err("truncated header".to_owned()));
    }
}
