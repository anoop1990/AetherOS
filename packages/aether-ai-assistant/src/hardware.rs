// SPDX-License-Identifier: Apache-2.0
//! Hardware capability profile and model selection.
//!
//! Reads `/proc`, `/sys` and `/dev` under a root directory (`/` in production).
//! Every sysfs read goes through the same symlink-containment check used by the
//! licence daemon, so a link cannot make detection read files outside sysfs.

use std::fs;
use std::path::{Path, PathBuf};

pub const MODEL_4B_FILE: &str = "Qwen3-4B-Instruct-Q4_K_M.gguf";
pub const MODEL_8B_FILE: &str = "Qwen3-8B-Instruct-Q4_K_M.gguf";

/// Machines with at least this much RAM get the 8B profile. The threshold is 23 GiB
/// rather than 24 GiB because the kernel reserves some memory, so a "24 GB" machine
/// reports slightly less than 24 GiB in `MemTotal`.
pub const LARGE_MODEL_MIN_RAM_MIB: u64 = 23 * 1024;

const MAX_ATTR_BYTES: u64 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdFeature {
    Avx2,
    Avx512F,
    Fma,
    Neon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuBackend {
    None,
    Cuda,
    Vulkan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareProfile {
    pub cpu_threads: u32,
    pub simd: Vec<SimdFeature>,
    pub ram_mib: u64,
    pub gpu: GpuBackend,
}

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelProfile {
    Qwen3_4B,
    Qwen3_8B,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub profile: ModelProfile,
    pub file_name: &'static str,
}

/// Parse the SIMD feature list from a cpuinfo-style text (`flags` on x86, `Features` on arm).
pub fn parse_cpu_flags(text: &str) -> Vec<SimdFeature> {
    let mut found = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() != "flags" && key.trim() != "Features" {
            continue;
        }
        for token in value.split_whitespace() {
            let feature = match token {
                "avx2" => SimdFeature::Avx2,
                "avx512f" => SimdFeature::Avx512F,
                "fma" => SimdFeature::Fma,
                "asimd" => SimdFeature::Neon,
                _ => continue,
            };
            if !found.contains(&feature) {
                found.push(feature);
            }
        }
    }
    found
}

/// `MemTotal` from `/proc/meminfo`, in MiB.
pub fn parse_mem_total_mib(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024)
}

/// Worker threads: leave one core free for the desktop, cap at 16.
pub fn thread_count(available: u32) -> u32 {
    if available <= 2 {
        1
    } else {
        (available - 1).min(16)
    }
}

pub fn select_model(profile: &HardwareProfile) -> ModelChoice {
    if profile.ram_mib >= LARGE_MODEL_MIN_RAM_MIB {
        ModelChoice {
            profile: ModelProfile::Qwen3_8B,
            file_name: MODEL_8B_FILE,
        }
    } else {
        ModelChoice {
            profile: ModelProfile::Qwen3_4B,
            file_name: MODEL_4B_FILE,
        }
    }
}

/// Profile the machine. Missing information degrades to a conservative default.
pub fn detect(root: &Path) -> HardwareProfile {
    let cpuinfo = read_plain(&root.join("proc/cpuinfo")).unwrap_or_default();
    let meminfo = read_plain(&root.join("proc/meminfo")).unwrap_or_default();
    let processors = u32::try_from(
        cpuinfo
            .lines()
            .filter(|l| l.starts_with("processor"))
            .count(),
    )
    .unwrap_or(u32::MAX);
    HardwareProfile {
        cpu_threads: thread_count(processors.max(1)),
        simd: parse_cpu_flags(&cpuinfo),
        ram_mib: parse_mem_total_mib(&meminfo).unwrap_or(0),
        gpu: detect_gpu(root),
    }
}

fn read_plain(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 1 << 20 {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn detect_gpu(root: &Path) -> GpuBackend {
    let vendors = drm_vendors(root);
    let nvidia = vendors.iter().any(|v| v == "0x10de");
    if nvidia && device_node_present(root, "dev/nvidiactl") {
        return GpuBackend::Cuda;
    }
    let any_gpu = vendors
        .iter()
        .any(|v| matches!(v.as_str(), "0x10de" | "0x1002" | "0x8086"));
    if any_gpu && vulkan_icd_present(root) {
        return GpuBackend::Vulkan;
    }
    GpuBackend::None
}

/// Vendor IDs of every DRM card. Symlinks that resolve outside `sys/` are ignored.
fn drm_vendors(root: &Path) -> Vec<String> {
    let drm = root.join("sys/class/drm");
    let Ok(entries) = fs::read_dir(&drm) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
        .into_iter()
        .filter(|n| {
            n.strip_prefix("card")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|n| {
            safe_read(
                root,
                &PathBuf::from("class/drm").join(n).join("device/vendor"),
            )
        })
        .map(|v| v.trim().to_string())
        .collect()
}

/// Read `root/sys/<rel>` only if its real location stays inside `root/sys`.
fn safe_read(root: &Path, rel: &Path) -> Option<String> {
    let sys_root = fs::canonicalize(root.join("sys")).ok()?;
    let target = fs::canonicalize(root.join("sys").join(rel)).ok()?;
    if !target.starts_with(&sys_root) {
        return None;
    }
    let meta = fs::metadata(&target).ok()?;
    if !meta.is_file() || meta.len() > MAX_ATTR_BYTES {
        return None;
    }
    fs::read_to_string(target).ok()
}

fn device_node_present(root: &Path, rel: &str) -> bool {
    // A device node is a real file in /dev. A symlink there is not trusted.
    fs::symlink_metadata(root.join(rel)).is_ok_and(|m| !m.file_type().is_symlink())
}

fn vulkan_icd_present(root: &Path) -> bool {
    ["usr/share/vulkan/icd.d", "etc/vulkan/icd.d"]
        .iter()
        .any(|dir| {
            fs::read_dir(root.join(dir)).is_ok_and(|entries| {
                entries.filter_map(Result::ok).any(|e| {
                    e.path().extension().is_some_and(|x| x == "json")
                        && e.file_type().is_ok_and(|t| t.is_file())
                })
            })
        })
}
