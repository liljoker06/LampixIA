use std::process::Command;

use serde::Serialize;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Other,
}

impl Vendor {
    fn from_pci(id: u32) -> Self {
        match id {
            0x10de => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            0x106b => Self::Apple,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    pub vendor: Vendor,
    /// Memory available to models: dedicated VRAM, or on Apple Silicon the share
    /// of unified memory the GPU may use.
    pub memory_total: u64,
    /// Free memory right now, when the driver reports it (NVIDIA, AMD on Linux).
    pub memory_free: Option<u64>,
    pub driver: Option<String>,
    /// An integrated GPU with little dedicated memory.
    pub integrated: bool,
    /// CPU and GPU share one memory pool (Apple Silicon).
    pub unified: bool,
}

pub(crate) fn detect(os: &str, arch: &str, cpu_name: &str, ram_total: u64) -> Vec<Gpu> {
    let nvidia = nvidia_smi();
    let mut gpus: Vec<Gpu> = match os {
        "windows" => dxgi(),
        "linux" => linux_drm(),
        "macos" if arch == "aarch64" => vec![apple_silicon(cpu_name, ram_total)],
        _ => Vec::new(),
    };
    // nvidia-smi knows the free memory and the driver: it wins over the OS listing.
    if !nvidia.is_empty() {
        gpus.retain(|g| g.vendor != Vendor::Nvidia);
        gpus.extend(nvidia);
    }
    gpus.sort_by_key(|g| (g.integrated && !g.unified, std::cmp::Reverse(g.memory_total)));
    gpus
}

fn hidden(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn nvidia_smi() -> Vec<Gpu> {
    let output = hidden("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,memory.free,driver_version",
            "--format=csv,noheader,nounits",
        ])
        .output();
    match output {
        Ok(out) if out.status.success() => parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// Parses `name, total MiB, free MiB, driver` lines.
fn parse_nvidia_smi(output: &str) -> Vec<Gpu> {
    output
        .lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split(',').map(str::trim).collect();
            let [name, total, free, driver] = cols.as_slice() else { return None };
            Some(Gpu {
                name: (*name).to_owned(),
                vendor: Vendor::Nvidia,
                memory_total: total.parse::<u64>().ok()? * MIB,
                memory_free: free.parse::<u64>().ok().map(|f| f * MIB),
                driver: Some((*driver).to_owned()).filter(|d| !d.is_empty()),
                integrated: false,
                unified: false,
            })
        })
        .collect()
}

#[cfg(windows)]
fn dxgi() -> Vec<Gpu> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

    // SAFETY: plain COM calls; every result is checked and nothing outlives the loop.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    let mut gpus = Vec::new();
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue; // "Microsoft Basic Render Driver"
        }
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        let dedicated = desc.DedicatedVideoMemory as u64;
        gpus.push(Gpu {
            name: String::from_utf16_lossy(&desc.Description[..end]).trim().to_owned(),
            vendor: Vendor::from_pci(desc.VendorId),
            memory_total: dedicated,
            memory_free: None,
            driver: None,
            integrated: dedicated < 2 * GIB,
            unified: false,
        });
    }
    gpus
}

#[cfg(not(windows))]
fn dxgi() -> Vec<Gpu> {
    Vec::new()
}

/// AMD GPUs on Linux expose their VRAM in sysfs (NVIDIA is read through nvidia-smi).
fn linux_drm() -> Vec<Gpu> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else { return Vec::new() };
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok();
    let mut gpus = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue; // connectors such as card0-HDMI-A-1
        }
        let device = entry.path().join("device");
        let vendor = read(device.join("vendor"))
            .and_then(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok())
            .map_or(Vendor::Other, Vendor::from_pci);
        let total = read(device.join("mem_info_vram_total")).and_then(|v| v.trim().parse::<u64>().ok());
        let (Vendor::Amd, Some(total)) = (vendor, total) else { continue };
        let used = read(device.join("mem_info_vram_used")).and_then(|v| v.trim().parse::<u64>().ok());
        gpus.push(Gpu {
            name: read(device.join("product_name"))
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "GPU AMD".to_owned()),
            vendor,
            memory_total: total,
            memory_free: used.map(|u| total.saturating_sub(u)),
            driver: None,
            integrated: total < 2 * GIB,
            unified: false,
        });
    }
    gpus
}

/// Metal may use about three quarters of unified memory by default.
fn apple_silicon(cpu_name: &str, ram_total: u64) -> Gpu {
    Gpu {
        name: format!("GPU {}", if cpu_name.is_empty() { "Apple Silicon" } else { cpu_name }),
        vendor: Vendor::Apple,
        memory_total: ram_total / 4 * 3,
        memory_free: None,
        driver: None,
        integrated: true,
        unified: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_csv() {
        let gpus = parse_nvidia_smi(
            "NVIDIA GeForce RTX 5070 Ti, 16303, 12991, 621.47\nbroken line\nTesla T4, 15360, [N/A], 550.1\n",
        );
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 5070 Ti");
        assert_eq!(gpus[0].memory_total, 16303 * MIB);
        assert_eq!(gpus[0].memory_free, Some(12991 * MIB));
        assert_eq!(gpus[0].driver.as_deref(), Some("621.47"));
        assert_eq!(gpus[1].memory_free, None);
    }

    #[test]
    fn apple_gpu_uses_three_quarters_of_unified_memory() {
        let gpu = apple_silicon("Apple M3 Pro", 36 * GIB);
        assert_eq!(gpu.memory_total, 27 * GIB);
        assert!(gpu.unified);
    }
}
