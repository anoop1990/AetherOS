// SPDX-License-Identifier: Apache-2.0
//! Hardware profiling and model selection. Written before implementation (TDD).
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use aether_ai::hardware::{
    GpuBackend, LARGE_MODEL_MIN_RAM_MIB, MODEL_4B_FILE, MODEL_8B_FILE, ModelProfile, SimdFeature,
    detect, parse_cpu_flags, parse_mem_total_mib, select_model, thread_count,
};

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn cpu_fixture(root: &Path, flags: &str) {
    write(
        root,
        "proc/cpuinfo",
        &format!("processor : 0\nflags\t\t: fpu vme {flags}\n"),
    );
}

fn mem_fixture(root: &Path, mib: u64) {
    write(
        root,
        "proc/meminfo",
        &format!("MemTotal:       {} kB\nMemFree: 1 kB\n", mib * 1024),
    );
}

#[test]
fn parses_x86_simd_flags() {
    let flags = parse_cpu_flags("flags : fpu avx avx2 fma avx512f sse4_2\n");
    assert!(flags.contains(&SimdFeature::Avx2));
    assert!(flags.contains(&SimdFeature::Avx512F));
    assert!(flags.contains(&SimdFeature::Fma));
    assert!(!flags.contains(&SimdFeature::Neon));
}

#[test]
fn parses_arm_neon_from_asimd_feature_line() {
    let flags = parse_cpu_flags("Features : fp asimd evtstrm\n");
    assert_eq!(flags, vec![SimdFeature::Neon]);
}

#[test]
fn empty_cpuinfo_has_no_simd() {
    assert!(parse_cpu_flags("").is_empty());
}

#[test]
fn parses_memtotal_in_mib() {
    assert_eq!(
        parse_mem_total_mib("MemTotal:       16777216 kB\n"),
        Some(16384)
    );
    assert_eq!(parse_mem_total_mib("MemFree: 5 kB\n"), None);
}

#[test]
fn thread_count_leaves_one_core_free_and_is_bounded() {
    assert_eq!(thread_count(1), 1);
    assert_eq!(thread_count(2), 1);
    assert_eq!(thread_count(4), 3);
    assert_eq!(thread_count(64), 16);
}

#[test]
fn detects_cpu_only_profile_on_small_machine() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2 fma");
    mem_fixture(dir.path(), 8192);
    let p = detect(dir.path());
    assert_eq!(p.ram_mib, 8192);
    assert_eq!(p.gpu, GpuBackend::None);
    assert!(p.simd.contains(&SimdFeature::Avx2));
}

#[test]
fn detects_cuda_when_nvidia_card_and_device_node_present() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), 16384);
    write(dir.path(), "sys/class/drm/card0/device/vendor", "0x10de\n");
    write(dir.path(), "dev/nvidiactl", "");
    assert_eq!(detect(dir.path()).gpu, GpuBackend::Cuda);
}

#[test]
fn detects_vulkan_for_amd_gpu_with_vulkan_icd() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), 16384);
    write(dir.path(), "sys/class/drm/card0/device/vendor", "0x1002\n");
    write(
        dir.path(),
        "usr/share/vulkan/icd.d/radeon_icd.x86_64.json",
        "{}",
    );
    assert_eq!(detect(dir.path()).gpu, GpuBackend::Vulkan);
}

#[test]
fn integrated_gpu_without_vulkan_icd_falls_back_to_cpu() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), 16384);
    write(dir.path(), "sys/class/drm/card0/device/vendor", "0x8086\n");
    assert_eq!(detect(dir.path()).gpu, GpuBackend::None);
}

#[test]
fn nvidia_without_device_node_is_not_cuda() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), 16384);
    write(dir.path(), "sys/class/drm/card0/device/vendor", "0x10de\n");
    assert_ne!(detect(dir.path()).gpu, GpuBackend::Cuda);
}

#[test]
fn vendor_file_symlinked_outside_sysfs_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("vendor"), "0x10de\n").unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), 16384);
    fs::create_dir_all(dir.path().join("sys/class/drm/card0/device")).unwrap();
    symlink(
        outside.path().join("vendor"),
        dir.path().join("sys/class/drm/card0/device/vendor"),
    )
    .unwrap();
    write(dir.path(), "dev/nvidiactl", "");
    assert_eq!(detect(dir.path()).gpu, GpuBackend::None);
}

#[test]
fn threshold_constant_is_documented_value() {
    assert_eq!(LARGE_MODEL_MIN_RAM_MIB, 23 * 1024);
}

#[test]
fn default_model_is_4b_below_threshold() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), LARGE_MODEL_MIN_RAM_MIB - 1);
    let choice = select_model(&detect(dir.path()));
    assert_eq!(choice.profile, ModelProfile::Qwen3_4B);
    assert_eq!(choice.file_name, MODEL_4B_FILE);
    assert_eq!(MODEL_4B_FILE, "Qwen3-4B-Instruct-Q4_K_M.gguf");
}

#[test]
fn eight_b_profile_at_and_above_threshold() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    mem_fixture(dir.path(), LARGE_MODEL_MIN_RAM_MIB);
    let choice = select_model(&detect(dir.path()));
    assert_eq!(choice.profile, ModelProfile::Qwen3_8B);
    assert_eq!(choice.file_name, MODEL_8B_FILE);
}

#[test]
fn profile_without_memory_information_uses_the_safe_4b_default() {
    let dir = tempfile::tempdir().unwrap();
    cpu_fixture(dir.path(), "avx2");
    assert_eq!(
        select_model(&detect(dir.path())).profile,
        ModelProfile::Qwen3_4B
    );
}
