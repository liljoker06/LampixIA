//! What the user's machine can run: CPU, memory and GPUs, and the free space of its drives.
//!
//! Detection never fails: anything that cannot be read is simply left out, so a
//! machine without a GPU (or without drivers) is reported as CPU-only.

mod disk;
mod gpu;

use serde::{Deserialize, Serialize};

pub use disk::{DiskSpace, disk_space, disks};
pub use gpu::{Gpu, Vendor};

const GIB: u64 = 1 << 30;

/// Where a model runs. Never forces the GPU: `Cpu` works on every machine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    /// As much as fits on the GPU, the rest on the CPU.
    #[default]
    Auto,
    /// Everything on the GPU.
    Gpu,
    /// Everything on the CPU and system RAM.
    Cpu,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cpu {
    pub name: String,
    pub cores: usize,
    pub threads: usize,
    /// Vector extensions that make CPU inference much faster.
    pub avx2: bool,
    pub avx512: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub os: String,
    pub arch: String,
    pub cpu: Cpu,
    pub ram_total: u64,
    pub ram_available: u64,
    /// Best GPU first.
    pub gpus: Vec<Gpu>,
}

impl Hardware {
    pub fn detect() -> Self {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());

        let threads = system.cpus().len().max(1);
        let cpu = Cpu {
            name: system.cpus().first().map(|c| c.brand().trim().to_owned()).unwrap_or_default(),
            cores: sysinfo::System::physical_core_count().unwrap_or(threads),
            threads,
            avx2: has_feature("avx2"),
            avx512: has_feature("avx512f"),
        };
        let os = std::env::consts::OS.to_owned();
        let arch = std::env::consts::ARCH.to_owned();
        let ram_total = system.total_memory();
        let gpus = gpu::detect(&os, &arch, &cpu.name, ram_total);
        Self { os, arch, cpu, ram_total, ram_available: system.available_memory(), gpus }
    }

    /// The GPU inference should use: the most memory, integrated GPUs last.
    pub fn main_gpu(&self) -> Option<&Gpu> {
        self.gpus.first().filter(|g| !g.integrated || g.unified)
    }

    /// GPU memory a model may use, keeping a margin for the desktop and drivers.
    pub fn usable_gpu_memory(&self) -> u64 {
        let Some(gpu) = self.main_gpu() else { return 0 };
        if gpu.unified {
            return gpu.memory_total; // already the share of RAM the GPU may use
        }
        let reserve = GIB / 2;
        match gpu.memory_free {
            Some(free) => free.saturating_sub(reserve / 2),
            None => (gpu.memory_total as f64 * 0.92) as u64 - reserve.min(gpu.memory_total / 4),
        }
    }

    /// System RAM a model may use. "Does it run here?" should not depend on how many
    /// browser tabs are open right now, so this is the larger of what is free now and
    /// three quarters of what the OS leaves (total minus 4 GiB).
    pub fn usable_ram(&self) -> u64 {
        let free_now = self.ram_available.saturating_sub(GIB);
        let typical = self.ram_total.saturating_sub(4 * GIB) / 4 * 3;
        free_now.max(typical)
    }
}

fn has_feature(name: &str) -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        match name {
            "avx2" => std::arch::is_x86_feature_detected!("avx2"),
            "avx512f" => std::arch::is_x86_feature_detected!("avx512f"),
            _ => false,
        }
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = name;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn machine(gpus: Vec<Gpu>, ram_total: u64, ram_available: u64) -> Hardware {
        Hardware {
            os: "windows".into(),
            arch: "x86_64".into(),
            cpu: Cpu { name: "Test CPU".into(), cores: 8, threads: 16, avx2: true, avx512: false },
            ram_total,
            ram_available,
            gpus,
        }
    }

    fn gpu(memory_total: u64, memory_free: Option<u64>, integrated: bool) -> Gpu {
        Gpu {
            name: "Test GPU".into(),
            vendor: Vendor::Nvidia,
            memory_total,
            memory_free,
            driver: None,
            integrated,
            unified: false,
        }
    }

    #[test]
    fn integrated_gpus_are_not_used_for_inference() {
        let hw = machine(vec![gpu(GIB / 2, None, true)], 16 * GIB, 8 * GIB);
        assert!(hw.main_gpu().is_none());
        assert_eq!(hw.usable_gpu_memory(), 0);
    }

    #[test]
    fn usable_memory_keeps_margins() {
        let hw = machine(vec![gpu(16 * GIB, Some(13 * GIB), false)], 32 * GIB, 20 * GIB);
        assert_eq!(hw.usable_gpu_memory(), 13 * GIB - GIB / 4);
        assert_eq!(hw.usable_ram(), 21 * GIB); // (32 - 4) * 3/4, more than the 19 free now
        let busy_small = machine(vec![], 8 * GIB, 6 * GIB);
        assert_eq!(busy_small.usable_ram(), 5 * GIB); // free now wins on a small machine
    }

    #[test]
    fn detect_runs_on_this_machine() {
        let hw = Hardware::detect();
        assert!(hw.ram_total > 0);
        assert!(hw.cpu.threads >= 1);
    }
}
