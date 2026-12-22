//! "Does it run here?": memory a model needs against what the machine has.
//!
//! needed = weights + KV cache (grows with the context) + runtime overhead.
//! The GPU is never required: what does not fit in VRAM spills to system RAM
//! (slower), and every model that fits in RAM runs on the CPU alone.

use djinio_hardware::{Device, Hardware};
use serde::Serialize;

use crate::GgufMeta;

const MIB: u64 = 1 << 20;
/// Compute buffers and runtime allocations on top of weights and KV cache.
const OVERHEAD: u64 = 768 * MIB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// Everything in VRAM: fastest.
    Gpu,
    /// Part on the GPU, the rest on the CPU: runs, slower.
    Hybrid,
    /// CPU and RAM only: runs, slowest.
    Cpu,
    /// GPU requested but there is no usable GPU.
    NoGpu,
    /// Not enough memory for the chosen device.
    TooBig,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub verdict: Verdict,
    pub needed: u64,
    pub weights: u64,
    pub kv_cache: u64,
    /// Share of the model on the GPU, 0 to 1.
    pub gpu_share: f32,
    /// Layers to put on the GPU (llama.cpp `-ngl`), when the layer count is known.
    pub gpu_layers: Option<u32>,
    pub usable_gpu: u64,
    pub usable_ram: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct FitInput<'a> {
    /// Size of the quantized weights (GGUF file size).
    pub weights: u64,
    pub meta: Option<&'a GgufMeta>,
    pub params: Option<u64>,
    /// Context length the user wants, in tokens.
    pub context: u64,
    pub device: Device,
}

/// Size of a 4-bit (Q4_K_M) quantization: about 4.8 bits per parameter.
pub fn estimated_q4_size(params: u64) -> u64 {
    params / 10 * 6
}

pub fn estimate(hw: &Hardware, input: &FitInput<'_>) -> Fit {
    let context = match input.meta.and_then(|m| m.context_length) {
        Some(max) if max > 0 => input.context.min(max),
        _ => input.context,
    };
    let kv_cache = kv_per_token(input) * context;
    let needed = input.weights + kv_cache + OVERHEAD;
    let usable_gpu = hw.usable_gpu_memory();
    let usable_ram = hw.usable_ram();
    let layers = input.meta.and_then(|m| m.block_count);
    let unified = hw.main_gpu().is_some_and(|g| g.unified);

    let fit = |verdict, gpu_share: f32| Fit {
        verdict,
        needed,
        weights: input.weights,
        kv_cache,
        gpu_share,
        gpu_layers: layers.map(|l| (gpu_share * l as f32).floor() as u32),
        usable_gpu,
        usable_ram,
    };
    let on_cpu = || if needed <= usable_ram { fit(Verdict::Cpu, 0.0) } else { fit(Verdict::TooBig, 0.0) };

    match input.device {
        Device::Cpu => on_cpu(),
        Device::Gpu if usable_gpu == 0 => fit(Verdict::NoGpu, 0.0),
        Device::Gpu if needed <= usable_gpu => fit(Verdict::Gpu, 1.0),
        Device::Gpu => fit(Verdict::TooBig, 0.0),
        Device::Auto if usable_gpu > 0 && needed <= usable_gpu => fit(Verdict::Gpu, 1.0),
        // Unified memory: the GPU already sees all the memory it can get.
        Device::Auto if usable_gpu == 0 || unified => on_cpu(),
        Device::Auto => {
            // Layers on the GPU, with their share of KV cache and the overhead.
            let room = usable_gpu.saturating_sub(OVERHEAD);
            let share = (room as f64 / (input.weights + kv_cache).max(1) as f64).clamp(0.0, 1.0) as f32;
            if needed > usable_gpu + usable_ram {
                fit(Verdict::TooBig, share)
            } else if share < 0.1 {
                on_cpu()
            } else {
                fit(Verdict::Hybrid, share)
            }
        }
    }
}

/// KV cache bytes per token: exact from the GGUF header, else a typical shape
/// for the model size (8 KV heads of 128 dimensions, f16).
fn kv_per_token(input: &FitInput<'_>) -> u64 {
    if let Some(bytes) = input.meta.and_then(GgufMeta::kv_bytes_per_token) {
        return bytes;
    }
    // ~4.8 bits per parameter in the usual quantizations.
    let params = input.params.unwrap_or(input.weights / 6 * 10);
    let layers: u64 = match params / 1_000_000_000 {
        0..=2 => 24,
        3..=9 => 32,
        10..=16 => 40,
        17..=40 => 64,
        _ => 80,
    };
    layers * 8 * 256 * 2
}

#[cfg(test)]
mod tests {
    use djinio_hardware::{Cpu, Gpu, Vendor};

    use super::*;

    const GIB: u64 = 1 << 30;

    fn machine(vram: Option<u64>, ram: u64) -> Hardware {
        Hardware {
            os: "linux".into(),
            arch: "x86_64".into(),
            cpu: Cpu { name: "cpu".into(), cores: 8, threads: 16, avx2: true, avx512: false },
            ram_total: ram,
            ram_available: ram,
            gpus: vram
                .map(|v| Gpu {
                    name: "gpu".into(),
                    vendor: Vendor::Nvidia,
                    memory_total: v,
                    memory_free: Some(v),
                    driver: None,
                    integrated: false,
                    unified: false,
                })
                .into_iter()
                .collect(),
        }
    }

    fn meta() -> GgufMeta {
        GgufMeta {
            block_count: Some(32),
            head_count: Some(32),
            head_count_kv: Some(8),
            embedding_length: Some(4096),
            attention_layers: Some(32),
            context_length: Some(32_768),
            ..GgufMeta::default()
        }
    }

    fn input(weights: u64, device: Device, meta: Option<&GgufMeta>) -> FitInput<'_> {
        FitInput { weights, meta, params: None, context: 8192, device }
    }

    #[test]
    fn small_model_runs_fully_on_gpu() {
        let m = meta();
        let fit = estimate(&machine(Some(16 * GIB), 32 * GIB), &input(5 * GIB, Device::Auto, Some(&m)));
        assert_eq!(fit.verdict, Verdict::Gpu);
        assert_eq!(fit.kv_cache, GIB); // 128 KiB × 8192 tokens
        assert_eq!(fit.gpu_layers, Some(32));
    }

    #[test]
    fn big_model_spills_to_cpu_in_auto_mode() {
        let m = meta();
        let fit = estimate(&machine(Some(16 * GIB), 64 * GIB), &input(30 * GIB, Device::Auto, Some(&m)));
        assert_eq!(fit.verdict, Verdict::Hybrid);
        assert!(fit.gpu_share > 0.3 && fit.gpu_share < 0.6, "{}", fit.gpu_share);
        assert!(fit.gpu_layers.unwrap() < 32);
    }

    #[test]
    fn cpu_mode_never_needs_a_gpu() {
        let m = meta();
        let no_gpu = machine(None, 32 * GIB);
        assert_eq!(estimate(&no_gpu, &input(5 * GIB, Device::Cpu, Some(&m))).verdict, Verdict::Cpu);
        assert_eq!(estimate(&no_gpu, &input(5 * GIB, Device::Auto, Some(&m))).verdict, Verdict::Cpu);
        assert_eq!(estimate(&no_gpu, &input(5 * GIB, Device::Gpu, Some(&m))).verdict, Verdict::NoGpu);
        let fit = estimate(&machine(Some(16 * GIB), 32 * GIB), &input(5 * GIB, Device::Cpu, Some(&m)));
        assert_eq!((fit.verdict, fit.gpu_layers), (Verdict::Cpu, Some(0)));
    }

    #[test]
    fn too_big_is_reported() {
        let fit = estimate(&machine(Some(8 * GIB), 16 * GIB), &input(60 * GIB, Device::Auto, None));
        assert_eq!(fit.verdict, Verdict::TooBig);
        let fit = estimate(&machine(Some(8 * GIB), 64 * GIB), &input(12 * GIB, Device::Gpu, None));
        assert_eq!(fit.verdict, Verdict::TooBig);
    }

    #[test]
    fn context_is_capped_by_the_model() {
        let m = GgufMeta { context_length: Some(4096), ..meta() };
        let small = FitInput { context: 100_000, ..input(GIB, Device::Auto, Some(&m)) };
        assert_eq!(estimate(&machine(Some(16 * GIB), 32 * GIB), &small).kv_cache, GIB / 2);
    }
}
