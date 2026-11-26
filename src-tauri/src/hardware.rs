//! Host hardware probe: RAM, CPU features, GPUs (via DXGI). No WMI, no drivers, no installs.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    pub vram_mb: u64,
    pub shared_mb: u64,
    pub integrated: bool,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Low,
    Mid,
    High,
}

impl Tier {
    pub fn from_str(s: &str) -> Option<Tier> {
        match s {
            "low" => Some(Tier::Low),
            "mid" => Some(Tier::Mid),
            "high" => Some(Tier::High),
            _ => None,
        }
    }

    /// Tier from installed RAM: < 12 GB low, < 24 GB mid, else high.
    pub fn from_ram_mb(ram_mb: u64) -> Tier {
        let ram_gb = ram_mb as f64 / 1024.0;
        if ram_gb < 12.0 {
            Tier::Low
        } else if ram_gb < 24.0 {
            Tier::Mid
        } else {
            Tier::High
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Hardware {
    pub cpu_name: String,
    /// Physical CPU cores (hyper-threads not counted).
    pub cores: usize,
    /// Logical processors (hyper-threads counted).
    pub threads: usize,
    pub avx2: bool,
    pub avx512: bool,
    /// RAM installed in the PC (what the user sees on the box: 8192 for "8 GB"). Used for the tier.
    pub ram_installed_mb: u64,
    /// RAM Windows can use. Lower than installed when an integrated GPU reserves some. Used for the budget.
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    pub gpus: Vec<Gpu>,
    /// Best discrete GPU (most VRAM), if any.
    pub dgpu: Option<Gpu>,
    pub tier: Tier,
}

impl Hardware {
    pub fn probe() -> Hardware {
        let (ram_total_mb, ram_available_mb) = memory_mb();
        let cpu_name = cpu_brand();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let mut hw = Hardware::from_parts(
            cpu_name.clone(),
            physical_cores().unwrap_or_else(|| (threads / 2).max(1)),
            threads,
            cpu_has("avx2"),
            installed_ram_mb().unwrap_or(0),
            ram_total_mb,
            gpus(&cpu_name),
        );
        hw.avx512 = cpu_has("avx512f");
        hw.ram_available_mb = ram_available_mb;
        hw
    }

    /// Build a profile from raw facts. `ram_installed_mb` of 0 means unknown (falls back to `ram_total_mb`).
    pub fn from_parts(
        cpu_name: String,
        cores: usize,
        threads: usize,
        avx2: bool,
        ram_installed_mb: u64,
        ram_total_mb: u64,
        gpus: Vec<Gpu>,
    ) -> Hardware {
        // Installed can't be below what Windows sees; 0 / garbage (some VMs have no SMBIOS) -> usable RAM.
        let ram_installed_mb = ram_installed_mb.max(ram_total_mb);
        let dgpu = gpus
            .iter()
            .filter(|g| !g.integrated && g.vram_mb >= 1536)
            .max_by_key(|g| g.vram_mb)
            .cloned();
        Hardware {
            cpu_name,
            cores: cores.max(1),
            threads: threads.max(cores).max(1),
            avx2,
            avx512: false,
            ram_installed_mb,
            ram_total_mb,
            ram_available_mb: ram_total_mb / 2,
            gpus,
            dgpu,
            tier: Tier::from_ram_mb(ram_installed_mb),
        }
    }

    /// A GPU with enough VRAM to count towards the memory budget. (USB Uncensored AI measured on an RX 460 2 GB that partial offload of a 4B chat model was
    /// slower than the CPU, and integrated GPUs share system RAM anyway.) So: dedicated and >= 3 GB.
    pub fn useful_gpu(&self) -> Option<&Gpu> {
        self.dgpu.as_ref().filter(|g| g.vram_mb >= 3072)
    }

    /// GPU for an image model of `size_mb`. sd-server's auto-fit uses even a 2 GB card well for small
    /// models (RX 460 2 GB: SD1.5 512px in 43 s vs 165 s on CPU), but FLUX-class models need ~1.5 GB
    /// for a single block and fail on 2 GB cards. So: >= 4 GB VRAM, or a small model.
    pub fn image_gpu(&self, size_mb: u64) -> Option<&Gpu> {
        self.dgpu.as_ref().filter(|g| g.vram_mb >= 4096 || size_mb <= 3500)
    }

    pub fn refresh_available(&mut self) {
        self.ram_available_mb = memory_mb().1;
    }
}

/// Is this display adapter an integrated GPU (one that shares system RAM)?
///
/// DXGI has no "integrated" flag, so this goes by name, VRAM and the CPU it sits next to:
/// - Under 1 GB of dedicated VRAM: integrated (Intel UHD/Iris report ~128 MB) or too small to matter.
/// - NVIDIA: always discrete.
/// - AMD: APU graphics are named "... Graphics" ("AMD Radeon(TM) Graphics", "Radeon(TM) Vega 8 Graphics",
///   "Radeon RX Vega 11 Graphics", "AMD Radeon 780M Graphics"); cards are not ("AMD Radeon RX 7900 XTX",
///   "Radeon Pro W6800"), except that an "RX <number>" card is always discrete even if named
///   "... Graphics" (this dev box: "Radeon(TM) RX 460 Graphics"). APUs can reserve 2-16 GB as
///   "dedicated" VRAM, so VRAM size alone can't tell them apart.
/// - Intel: everything is integrated except Arc cards, which carry a model number (A380, A770M, B580,
///   Pro A60) and Iris Xe MAX. "Intel(R) Arc(TM) Graphics" / "Arc(TM) 140V GPU" are Core Ultra iGPUs.
/// - CPU sanity check: an Intel CPU has no Radeon iGPU and an AMD CPU has no Intel iGPU, so a mismatch
///   means a card (e.g. Kaby Lake-G's "Radeon RX Vega M GH Graphics" has its own 4 GB HBM).
/// - Anything else (virtual display adapters, Qualcomm on ARM): treated as integrated.
pub fn is_integrated(name: &str, vendor: &str, vram_mb: u64, cpu_name: &str) -> bool {
    if vram_mb < 1024 {
        return true;
    }
    let n = name.to_lowercase().replace("(r)", "").replace("(tm)", "");
    let cpu = cpu_name.to_lowercase();
    let cpu_intel = cpu.contains("intel");
    let cpu_amd = cpu.contains("amd") || cpu.contains("ryzen") || cpu.contains("athlon");
    match vendor {
        "NVIDIA" => false,
        "AMD" => !cpu_intel && !amd_discrete(&n) && n.trim_end().ends_with("graphics"),
        "Intel" => !cpu_amd && !intel_discrete(&n),
        _ => true,
    }
}

/// AMD gaming cards carry an "RX <number>" model, even when the driver appends "Graphics"
/// ("Radeon(TM) RX 460 Graphics" is how this dev box's RX 460 shows up). APUs use "RX Vega <n>".
fn amd_discrete(lname: &str) -> bool {
    let words: Vec<&str> = lname.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|w| w[0] == "rx" && w[1].starts_with(|c: char| c.is_ascii_digit()))
}

/// Intel Arc cards carry a model number: A310, A380, A770, A370M, B570, B580, Pro A40/A60.
fn intel_discrete(lname: &str) -> bool {
    if lname.contains("iris xe max") {
        return true;
    }
    lname.contains("arc")
        && lname.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            let mut ch = w.chars();
            let series = matches!(ch.next(), Some('a') | Some('b'));
            let digits = ch.clone().take_while(|c| c.is_ascii_digit()).count();
            let rest: String = ch.skip(digits).collect();
            series && (2..=3).contains(&digits) && (rest.is_empty() || rest == "m")
        })
}

fn cpu_has(feature: &str) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        match feature {
            "avx2" => std::is_x86_feature_detected!("avx2"),
            "avx512f" => std::is_x86_feature_detected!("avx512f"),
            _ => false,
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = feature;
        false
    }
}

#[allow(unused_unsafe)]
fn cpu_brand() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        unsafe {
            if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
                let mut bytes = Vec::with_capacity(48);
                for leaf in 0x8000_0002u32..=0x8000_0004 {
                    let r = __cpuid(leaf);
                    for v in [r.eax, r.ebx, r.ecx, r.edx] {
                        bytes.extend_from_slice(&v.to_le_bytes());
                    }
                }
                let s = String::from_utf8_lossy(&bytes);
                return s.trim_matches(char::from(0)).trim().to_string();
            }
        }
    }
    "Unknown CPU".to_string()
}

/// Physical cores across all processor groups (one RelationProcessorCore record per core).
#[cfg(windows)]
fn physical_cores() -> Option<usize> {
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    let mut len = 0u32;
    // First call only reports the buffer size (it "fails" with ERROR_INSUFFICIENT_BUFFER).
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) };
    if len == 0 {
        return None;
    }
    // u64 storage keeps the records 8-byte aligned.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    let base = buf.as_mut_ptr() as *mut u8;
    unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(base as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX),
            &mut len,
        )
    }
    .ok()?;
    let (mut off, mut cores) = (0usize, 0usize);
    // Each variable-size record starts with Relationship: i32, Size: u32.
    while off + 8 <= len as usize {
        // SAFETY: `off + 8` stays inside the `len` bytes the OS filled (and the buffer is at least that big).
        let (relationship, size) = unsafe {
            ((base.add(off) as *const i32).read_unaligned(), (base.add(off + 4) as *const u32).read_unaligned())
        };
        if size == 0 {
            break;
        }
        if relationship == RelationProcessorCore.0 {
            cores += 1;
        }
        off += size as usize;
    }
    (cores > 0).then_some(cores)
}

#[cfg(not(windows))]
fn physical_cores() -> Option<usize> {
    None
}

/// RAM physically installed (from the SMBIOS tables), in MB.
#[cfg(windows)]
fn installed_ram_mb() -> Option<u64> {
    use windows::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory;
    let mut kb = 0u64;
    unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) }.ok()?;
    (kb > 0).then_some(kb / 1024)
}

#[cfg(not(windows))]
fn installed_ram_mb() -> Option<u64> {
    None
}

#[cfg(windows)]
fn memory_mb() -> (u64, u64) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            return (m.ullTotalPhys / 1_048_576, m.ullAvailPhys / 1_048_576);
        }
    }
    (8192, 4096)
}

#[cfg(not(windows))]
fn memory_mb() -> (u64, u64) {
    (8192, 4096)
}

#[cfg(windows)]
fn gpus(cpu_name: &str) -> Vec<Gpu> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    let mut out = Vec::new();
    let factory: IDXGIFactory1 = match unsafe { CreateDXGIFactory1() } {
        Ok(f) => f,
        Err(_) => return out,
    };
    let mut i = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue; // Microsoft Basic Render Driver
        }
        let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').trim().to_string();
        let vendor = match desc.VendorId {
            0x10DE => "NVIDIA",
            0x1002 | 0x1022 => "AMD",
            0x8086 => "Intel",
            _ => "Other",
        }
        .to_string();
        let vram_mb = desc.DedicatedVideoMemory as u64 / 1_048_576;
        let shared_mb = desc.SharedSystemMemory as u64 / 1_048_576;
        let integrated = is_integrated(&name, &vendor, vram_mb, cpu_name);
        if out.iter().any(|g: &Gpu| g.name == name && g.vram_mb == vram_mb) {
            continue; // same adapter listed twice
        }
        out.push(Gpu { name, vendor, vram_mb, shared_mb, integrated });
    }
    out
}

#[cfg(not(windows))]
fn gpus(_cpu_name: &str) -> Vec<Gpu> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RYZEN_APU: &str = "AMD Ryzen 5 2400G with Radeon Vega Graphics";
    const RYZEN_7000: &str = "AMD Ryzen 7 7700X 8-Core Processor";
    const RYZEN_LAPTOP: &str = "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics";
    const INTEL_12: &str = "12th Gen Intel(R) Core(TM) i5-12400";
    const INTEL_ULTRA: &str = "Intel(R) Core(TM) Ultra 7 258V";
    const INTEL_KBLG: &str = "Intel(R) Core(TM) i7-8809G CPU @ 3.10GHz";

    fn gpu(name: &str, vendor: &str, vram_mb: u64, cpu: &str) -> Gpu {
        Gpu {
            name: name.into(),
            vendor: vendor.into(),
            vram_mb,
            shared_mb: 8000,
            integrated: is_integrated(name, vendor, vram_mb, cpu),
        }
    }

    #[test]
    fn tier_thresholds() {
        assert_eq!(Tier::from_ram_mb(4096), Tier::Low);
        assert_eq!(Tier::from_ram_mb(8192), Tier::Low);
        assert_eq!(Tier::from_ram_mb(12 * 1024 - 1), Tier::Low);
        assert_eq!(Tier::from_ram_mb(12 * 1024), Tier::Mid);
        assert_eq!(Tier::from_ram_mb(16384), Tier::Mid);
        assert_eq!(Tier::from_ram_mb(24 * 1024 - 1), Tier::Mid);
        assert_eq!(Tier::from_ram_mb(24 * 1024), Tier::High);
        assert_eq!(Tier::from_ram_mb(65536), Tier::High);
        assert_eq!(Tier::from_str("mid"), Some(Tier::Mid));
        assert_eq!(Tier::from_str("huge"), None);
        assert!(Tier::Low < Tier::Mid && Tier::Mid < Tier::High);
    }

    #[test]
    fn tier_uses_installed_ram_not_usable_ram() {
        // 16 GB APU with 2 GB reserved for graphics: Windows sees 14 GB, but it's still a 16 GB (mid) PC.
        let hw = Hardware::from_parts("x".into(), 4, 8, true, 16384, 14 * 1024, vec![]);
        assert_eq!(hw.tier, Tier::Mid);
        assert_eq!(hw.ram_total_mb, 14 * 1024);
        // 12 GB installed, 11 GB usable: still mid.
        assert_eq!(Hardware::from_parts("x".into(), 4, 8, true, 12288, 11 * 1024, vec![]).tier, Tier::Mid);
        // Unknown installed RAM (0) falls back to usable RAM.
        let hw = Hardware::from_parts("x".into(), 4, 8, true, 0, 7900, vec![]);
        assert_eq!(hw.ram_installed_mb, 7900);
        assert_eq!(hw.tier, Tier::Low);
    }

    #[test]
    fn amd_apus_are_integrated() {
        for (name, cpu, vram) in [
            ("AMD Radeon(TM) Graphics", RYZEN_7000, 512),
            ("AMD Radeon(TM) Graphics", "AMD Ryzen 7 5800H with Radeon Graphics", 2048),
            ("AMD Radeon(TM) Vega 11 Graphics", RYZEN_APU, 2048),
            ("Radeon(TM) RX Vega 11 Graphics", RYZEN_APU, 1024),
            ("AMD Radeon(TM) RX Vega 10 Graphics", "AMD Ryzen 5 2500U with Radeon Vega Mobile Gfx", 2048),
            ("AMD Radeon 780M Graphics", RYZEN_LAPTOP, 4096),
            ("AMD Radeon(TM) 890M Graphics", "AMD Ryzen AI 9 HX 370 w/ Radeon 890M", 8192),
            ("AMD Radeon(TM) 8060S Graphics", "AMD RYZEN AI MAX+ 395 w/ Radeon 8060S", 65536),
            ("AMD Radeon R7 Graphics", "AMD A10-7850K Radeon R7, 12 Compute Cores 4C+8G", 1024),
        ] {
            assert!(is_integrated(name, "AMD", vram, cpu), "{name} with {vram} MB should be integrated");
        }
    }

    #[test]
    fn amd_cards_are_discrete() {
        for (name, cpu, vram) in [
            ("Radeon(TM) RX 460 Graphics", RYZEN_APU, 2026), // exactly what this dev box reports
            ("Radeon RX 460 Series", RYZEN_APU, 2048),
            ("AMD Radeon RX 460", RYZEN_APU, 2048),
            ("AMD Radeon(TM) RX 6600 Graphics", RYZEN_7000, 8176),
            ("AMD Radeon RX 580 2048SP", INTEL_12, 8192),
            ("AMD Radeon RX 7900 XTX", RYZEN_7000, 24560),
            ("AMD Radeon RX 6500M", RYZEN_LAPTOP, 4096),
            ("Radeon RX Vega", RYZEN_7000, 8176),
            ("AMD Radeon Pro W6800", INTEL_12, 30704),
            ("AMD Radeon R7 200 Series", INTEL_12, 2048),
            // Kaby Lake-G: Intel CPU, so a Radeon can't be its iGPU (it has its own 4 GB HBM).
            ("Radeon RX Vega M GH Graphics", INTEL_KBLG, 4096),
        ] {
            assert!(!is_integrated(name, "AMD", vram, cpu), "{name} should be discrete");
        }
    }

    #[test]
    fn intel_igpus_and_arc_cards() {
        for (name, vram) in [
            ("Intel(R) UHD Graphics 630", 128),
            ("Intel(R) UHD Graphics 770", 128),
            ("Intel(R) Iris(R) Xe Graphics", 128),
            ("Intel(R) Iris(R) Plus Graphics", 1024),
            ("Intel(R) HD Graphics 520", 128),
            ("Intel(R) Arc(TM) Graphics", 128),
            ("Intel(R) Arc(TM) Graphics", 2048), // Meteor Lake with a big BIOS reservation
            ("Intel(R) Arc(TM) 140V GPU (16GB)", 16384),
        ] {
            assert!(is_integrated(name, "Intel", vram, INTEL_ULTRA), "{name} should be integrated");
        }
        for (name, vram) in [
            ("Intel(R) Arc(TM) A770 Graphics", 16256),
            ("Intel(R) Arc(TM) A380 Graphics", 6144),
            ("Intel(R) Arc(TM) A370M Graphics", 4096),
            ("Intel(R) Arc(TM) B580 Graphics", 12272),
            ("Intel(R) Arc(TM) Pro A60 Graphics", 12288),
            ("Intel(R) Iris(R) Xe MAX Graphics", 4096),
        ] {
            assert!(!is_integrated(name, "Intel", vram, INTEL_12), "{name} should be discrete");
        }
        // AMD CPU + Intel adapter: must be a card.
        assert!(!is_integrated("Intel(R) Arc(TM) A750 Graphics", "Intel", 8096, RYZEN_7000));
    }

    #[test]
    fn nvidia_small_and_virtual_adapters() {
        assert!(!is_integrated("NVIDIA GeForce GTX 1050", "NVIDIA", 2048, INTEL_12));
        assert!(!is_integrated("NVIDIA GeForce RTX 4090", "NVIDIA", 24564, RYZEN_7000));
        assert!(is_integrated("NVIDIA GeForce 710M", "NVIDIA", 512, INTEL_12), "under 1 GB is useless");
        assert!(is_integrated("Microsoft Hyper-V Video", "Other", 0, INTEL_12));
        assert!(is_integrated("VMware SVGA 3D", "Other", 1024, INTEL_12));
    }

    #[test]
    fn dgpu_picks_largest_discrete_and_ignores_apus() {
        // Ryzen APU with a 4 GB UMA reservation next to an RX 460 2 GB: the RX 460 is the dGPU.
        let gpus = vec![
            gpu("AMD Radeon(TM) RX Vega 11 Graphics", "AMD", 4096, RYZEN_APU),
            gpu("Radeon(TM) RX 460 Graphics", "AMD", 2026, RYZEN_APU),
        ];
        let hw = Hardware::from_parts(RYZEN_APU.into(), 4, 8, true, 16384, 16000, gpus);
        assert_eq!(hw.dgpu.as_ref().unwrap().name, "Radeon(TM) RX 460 Graphics");
        assert!(hw.useful_gpu().is_none(), "2 GB is not worth it for chat");
        assert!(hw.image_gpu(3215).is_some(), "SD1.5 uses a 2 GB card");
        assert!(hw.image_gpu(5050).is_none(), "FLUX needs 4 GB");

        // Laptop: 780M with 8 GB UMA must not count as a GPU at all.
        let hw = Hardware::from_parts(
            RYZEN_LAPTOP.into(), 8, 16, true, 32768, 24 * 1024,
            vec![gpu("AMD Radeon 780M Graphics", "AMD", 8192, RYZEN_LAPTOP)],
        );
        assert!(hw.dgpu.is_none());
        assert!(hw.useful_gpu().is_none());
        assert!(hw.image_gpu(1000).is_none());

        // Optimus laptop: Intel iGPU + NVIDIA. 1 GB cards are ignored.
        let hw = Hardware::from_parts(
            INTEL_12.into(), 6, 12, true, 16384, 16200,
            vec![
                gpu("Intel(R) UHD Graphics", "Intel", 128, INTEL_12),
                gpu("NVIDIA GeForce GT 1030", "NVIDIA", 1024, INTEL_12),
                gpu("NVIDIA GeForce RTX 3060 Laptop GPU", "NVIDIA", 6144, INTEL_12),
            ],
        );
        assert_eq!(hw.dgpu.as_ref().unwrap().vram_mb, 6144);
        assert!(hw.useful_gpu().is_some());
        assert!(hw.image_gpu(9250).is_some());
    }

    #[test]
    fn gpu_thresholds() {
        let mk = |vram| Hardware::from_parts(INTEL_12.into(), 6, 12, true, 16384, 16200, vec![gpu("NVIDIA X", "NVIDIA", vram, INTEL_12)]);
        assert!(mk(1024).dgpu.is_none(), "below 1.5 GB is not a usable dGPU");
        assert!(mk(2048).useful_gpu().is_none());
        assert!(mk(3072).useful_gpu().is_some());
        assert!(mk(2048).image_gpu(3500).is_some());
        assert!(mk(2048).image_gpu(3501).is_none());
        assert!(mk(4096).image_gpu(20000).is_some());
    }

    /// Prints what this PC reports. Run: cargo test probe_this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn probe_this_pc() {
        let hw = Hardware::probe();
        println!("{hw:#?}");
        assert!(hw.cores >= 1 && hw.threads >= hw.cores);
        assert!(hw.ram_installed_mb >= hw.ram_total_mb);
    }
}
