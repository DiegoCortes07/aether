use std::{path::Path, thread, time::Duration};
#[cfg(target_os = "linux")]
use std::{fs, time::SystemTime};

/// A best-effort snapshot of host resources. CPU is recent system-wide busy percent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub cpu: Option<u64>,
    pub available_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    pub active: Option<bool>,
}

/// Admission budget, not an operating-system resource quota.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: &'static str,
    pub jobs: usize,
    /// Minimum free CPU percentage points budgeted to each concurrent job.
    pub cpu: u64,
    pub ram_mb: u64,
    pub disk_mb: u64,
}

/// Resolve an exact Spanish profile name. Custom values are jobs, CPU percentage,
/// RAM MiB, and free disk MiB, in that order.
pub fn profile(name: &str, custom: Option<[u64; 4]>) -> Result<Profile, String> {
    if name == "Personalizado" {
        let [jobs, cpu, ram_mb, disk_mb] = custom.ok_or_else(|| {
            "Personalizado requiere jobs, cpu, ram_mb y disk_mb".to_string()
        })?;
        if !(1..=64).contains(&jobs) || !(1..=100).contains(&cpu)
            || !(128..=1_048_576).contains(&ram_mb)
            || !(128..=1_048_576).contains(&disk_mb)
        {
            return Err("Presupuesto personalizado fuera de rango".into());
        }
        return Ok(Profile { name: "Personalizado", jobs: jobs as usize, cpu, ram_mb, disk_mb });
    }
    if custom.is_some() {
        return Err("Los presupuestos solo se aceptan con Personalizado".into());
    }
    let (jobs, cpu, ram_mb, disk_mb) = match name {
        "Silencioso" => (1, 50, 2048, 4096),
        "Equilibrado" => (2, 20, 2048, 4096),
        "Rendimiento" => (8, 15, 1024, 2048),
        "Nocturno" => (4, 20, 2048, 4096),
        _ => return Err("Perfil desconocido; use Silencioso, Equilibrado, Rendimiento, Nocturno o Personalizado".into()),
    };
    Ok(Profile { name: match name {
        "Silencioso" => "Silencioso", "Equilibrado" => "Equilibrado",
        "Rendimiento" => "Rendimiento", _ => "Nocturno",
    }, jobs, cpu, ram_mb, disk_mb })
}

/// Compute an admission limit from one resource snapshot.
/// Unknown resource metrics permit one job only; activity unknown is treated as active.
/// Infeasible or depleted resources still allow one job so idle machines can progress.
pub fn capacity(profile: &Profile, sample: &Sample) -> usize {
    let jobs = profile.jobs.clamp(1, 64);
    let active = sample.active != Some(false);
    let mut limit = jobs;

    match sample.cpu {
        Some(busy) if busy <= 100 => {
            let free = 100 - busy;
            let effective_free = if active { free / 2 } else { free };
            limit = limit.min((effective_free / profile.cpu.max(1)) as usize);
        }
        Some(_) => limit = 1,
        None => limit = 1,
    }
    match sample.available_mb {
        Some(free) => {
            let needed = if active { profile.ram_mb.saturating_mul(2) } else { profile.ram_mb };
            limit = limit.min((free / needed.max(1)) as usize);
        }
        None => limit = 1,
    }
    match sample.disk_free_mb {
        Some(free) => {
            let needed = if active { profile.disk_mb.saturating_mul(2) } else { profile.disk_mb };
            limit = limit.min((free / needed.max(1)) as usize);
        }
        None => limit = 1,
    }
    limit.clamp(1, jobs)
}

/// Sample system resources without starting subprocesses. The CPU reading waits only
/// 80 ms between cumulative counter reads; individual inaccessible metrics stay unknown.
pub fn sample(dir: &Path) -> Sample {
    Sample {
        cpu: cpu_busy_percent(),
        available_mb: available_memory_mb(),
        disk_free_mb: disk_free_mb(dir),
        active: user_active(dir),
    }
}

/// What this machine has and how much of it is in use. What could not be read is absent, never zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub cpu: Option<u64>,
    /// What a new program could still take.
    pub memory_free_mb: Option<u64>,
    pub memory_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    pub disk_mb: Option<u64>,
}

/// Reads the same machine again and again: its CPU is how busy it has been since the reading before, so nobody waits.
#[derive(Debug, Default)]
pub struct Meter { last: Option<(u64, u64)> }

impl Meter {
    /// `dir` picks the volume. The first reading has no CPU.
    pub fn read(&mut self, dir: &Path) -> Host {
        let now = cpu_counters();
        let cpu = self.last.zip(now).and_then(|(last, now)| busy_percent(last.0, last.1, now.0, now.1));
        self.last = now;
        let (memory_free_mb, memory_mb) = memory_mb();
        let volume = volume_mb(dir);
        Host { cpu, memory_free_mb, memory_mb, disk_free_mb: volume.map(|v| v.0), disk_mb: volume.map(|v| v.1) }
    }
}

fn cpu_busy_percent() -> Option<u64> {
    let (total_a, idle_a) = cpu_counters()?;
    thread::sleep(Duration::from_millis(80));
    let (total_b, idle_b) = cpu_counters()?;
    busy_percent(total_a, idle_a, total_b, idle_b)
}

fn available_memory_mb() -> Option<u64> { memory_mb().0 }

fn disk_free_mb(dir: &Path) -> Option<u64> { volume_mb(dir).map(|(free, _)| free) }

fn busy_percent(total_a: u64, idle_a: u64, total_b: u64, idle_b: u64) -> Option<u64> {
    let total = total_b.checked_sub(total_a)?;
    if total == 0 { return None; }
    let idle = idle_b.saturating_sub(idle_a).min(total);
    Some((((total - idle) as u128 * 100) / total as u128) as u64)
}

#[cfg(target_os = "linux")]
fn parse_memory_mb(text: &str, name: &str) -> Option<u64> {
    let kb = text.lines().find_map(|line| {
        let (key, rest) = line.split_once(':')?;
        if key != name { return None; }
        rest.split_whitespace().next()?.parse::<u64>().ok()
    })?;
    Some(kb / 1024)
}

#[cfg(target_os = "linux")]
fn parse_linux_cpu_counters(line: &str) -> Option<(u64, u64)> {
    if !line.starts_with("cpu ") { return None; }
    let values: Vec<u64> = line.split_whitespace().skip(1).map(str::parse).collect::<Result<_, _>>().ok()?;
    if values.len() < 4 { return None; }
    // guest and guest_nice are already included in user and nice, so do not sum them twice.
    let total = values.iter().take(8).copied().fold(0u64, u64::saturating_add);
    let idle = values[3].saturating_add(values.get(4).copied().unwrap_or(0));
    Some((total, idle))
}

#[cfg(target_os = "linux")]
fn cpu_counters() -> Option<(u64, u64)> {
    let first = fs::read_to_string("/proc/stat").ok()?;
    let line = first.lines().find(|line| line.starts_with("cpu "))?;
    parse_linux_cpu_counters(line)
}

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Clone, Copy)]
struct FileTime { low: u32, high: u32 }

#[cfg(target_os = "windows")]
impl FileTime {
    fn value(self) -> u64 { ((self.high as u64) << 32) | self.low as u64 }
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
}

#[cfg(target_os = "windows")]
fn cpu_counters() -> Option<(u64, u64)> {
    let mut idle = FileTime { low: 0, high: 0 };
    let mut kernel = idle;
    let mut user = idle;
    // SAFETY: GetSystemTimes writes three valid FILETIME values to these initialized pointers.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 { return None; }
    Some((kernel.value().saturating_add(user.value()), idle.value()))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn cpu_counters() -> Option<(u64, u64)> { None }

/// What is free, and the whole of it.
#[cfg(target_os = "linux")]
fn memory_mb() -> (Option<u64>, Option<u64>) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    (parse_memory_mb(&text, "MemAvailable"), parse_memory_mb(&text, "MemTotal"))
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct MemoryStatus {
    length: u32, load: u32, total_phys: u64, avail_phys: u64,
    total_page: u64, avail_page: u64, total_virtual: u64, avail_virtual: u64, avail_extended: u64,
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" { fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32; }

#[cfg(target_os = "windows")]
fn memory_mb() -> (Option<u64>, Option<u64>) {
    let mut status = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32, load: 0,
        total_phys: 0, avail_phys: 0, total_page: 0, avail_page: 0, total_virtual: 0,
        avail_virtual: 0, avail_extended: 0 };
    // SAFETY: The structure has the documented size and is fully initialized.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 { return (None, None); }
    (Some(status.avail_phys / (1024 * 1024)), Some(status.total_phys / (1024 * 1024)))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn memory_mb() -> (Option<u64>, Option<u64>) { (None, None) }

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
unsafe extern "C" { fn statvfs(path: *const std::ffi::c_char, buf: *mut std::ffi::c_void) -> i32; }

/// What this account can still write in the volume of `dir`, and the size of that volume.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn volume_mb(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = dir.as_os_str().as_bytes();
    if bytes.contains(&0) { return None; }
    let path = std::ffi::CString::new(bytes).ok()?;
    // statvfs begins with five native unsigned-long fields (bsize, frsize, blocks,
    // bfree, bavail). The oversized aligned buffer covers trailing ABI fields too;
    // initialize all storage and read only the documented prefix after success.
    let mut stats = [0 as std::ffi::c_ulong; 32];
    // SAFETY: `path` is NUL-terminated; `stats` is aligned writable storage, much larger
    // than Linux's statvfs structure on supported 64-bit targets.
    if unsafe { statvfs(path.as_ptr(), stats.as_mut_ptr().cast()) } != 0 { return None; }
    let mb = |blocks: std::ffi::c_ulong| ((stats[1] as u128 * blocks as u128) / (1024 * 1024)).min(u64::MAX as u128) as u64;
    Some((mb(stats[4]), mb(stats[2])))
}

#[cfg(all(target_os = "linux", not(target_pointer_width = "64")))]
fn volume_mb(_: &Path) -> Option<(u64, u64)> { None }

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    fn GetTickCount() -> u32;
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" { fn GetLastInputInfo(info: *mut LastInputInfo) -> i32; }

#[cfg(target_os = "windows")]
#[repr(C)]
struct LastInputInfo { size: u32, time: u32 }

#[cfg(target_os = "windows")]
fn volume_mb(dir: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    let mut path: Vec<u16> = dir.as_os_str().encode_wide().collect();
    path.push(0);
    let (mut available, mut total) = (0u64, 0u64);
    // SAFETY: path is NUL-terminated and each output points to initialized writable storage.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, &mut total, std::ptr::null_mut()) } == 0 {
        return None;
    }
    Some((available / (1024 * 1024), total / (1024 * 1024)))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn volume_mb(_: &Path) -> Option<(u64, u64)> { None }

#[cfg(target_os = "windows")]
fn user_active(_: &Path) -> Option<bool> {
    let mut info = LastInputInfo { size: std::mem::size_of::<LastInputInfo>() as u32, time: 0 };
    // SAFETY: info has the documented size and writable storage.
    if unsafe { GetLastInputInfo(&mut info) } == 0 { return None; }
    let elapsed = unsafe { GetTickCount() }.wrapping_sub(info.time);
    Some(elapsed < 120_000)
}

#[cfg(target_os = "linux")]
fn user_active(dir: &Path) -> Option<bool> {
    let modified = fs::metadata(dir.join("activity")).ok()?.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).ok()?;
    Some(age <= Duration::from_secs(120))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn user_active(_: &Path) -> Option<bool> { None }

#[cfg(test)]
mod tests {
    use super::{capacity, profile, Sample};

    #[test]
    fn spanish_profiles_have_bounded_and_documented_budgets() {
        let silent = profile("Silencioso", None).unwrap();
        let balanced = profile("Equilibrado", None).unwrap();
        let performance = profile("Rendimiento", None).unwrap();
        let night = profile("Nocturno", None).unwrap();

        assert_eq!(silent.jobs, 1);
        assert_eq!(balanced.jobs, 2);
        assert!(performance.jobs > balanced.jobs);
        assert!(night.jobs > balanced.jobs);
        for current in [silent, balanced, performance, night] {
            assert!(current.cpu > 0);
            assert!(current.ram_mb > 0);
            assert!(current.disk_mb > 0);
        }
    }

    #[test]
    fn custom_profile_requires_exactly_four_nonzero_budgets() {
        let custom = profile("Personalizado", Some([3, 20, 4096, 8192])).unwrap();
        assert_eq!((custom.jobs, custom.cpu, custom.ram_mb, custom.disk_mb), (3, 20, 4096, 8192));
        assert!(profile("Personalizado", None).is_err());
        assert!(profile("Personalizado", Some([0, 20, 4096, 8192])).is_err());
        assert!(profile("Personalizado", Some([3, 0, 4096, 8192])).is_err());
        assert!(profile("personalizado", Some([3, 20, 4096, 8192])).is_err());
        assert!(profile("Equilibrado", Some([3, 20, 4096, 8192])).is_err());
    }

    #[test]
    fn capacity_is_bounded_by_headroom_and_reserves_more_when_active() {
        let balanced = profile("Equilibrado", None).unwrap();
        let ample = Sample { cpu: Some(0), available_mb: Some(16_384), disk_free_mb: Some(16_384), active: Some(false) };
        let active = Sample { active: Some(true), ..ample.clone() };
        assert_eq!(capacity(&balanced, &ample), 2);
        assert_eq!(capacity(&balanced, &active), 2);
        let active_unknown = Sample { active: None, ..ample.clone() };
        assert_eq!(capacity(&balanced, &active_unknown), 2);
        let four_jobs = profile("Personalizado", Some([4, 20, 2048, 4096])).unwrap();
        assert_eq!(capacity(&four_jobs, &ample), 4);
        assert_eq!(capacity(&four_jobs, &active), 2);
        assert!(capacity(&balanced, &Sample { cpu: Some(100), ..ample.clone() }) >= 1);
        assert!(capacity(&balanced, &Sample { available_mb: Some(0), ..ample.clone() }) >= 1);
        assert!(capacity(&balanced, &Sample { disk_free_mb: Some(0), ..ample.clone() }) >= 1);
    }

    #[test]
    fn unknown_metrics_are_conservative_but_idle_hosts_can_make_progress() {
        let balanced = profile("Equilibrado", None).unwrap();
        let unknown = Sample { cpu: None, available_mb: None, disk_free_mb: None, active: None };
        assert_eq!(capacity(&balanced, &unknown), 1);
        let idle = Sample { active: Some(false), ..unknown };
        assert_eq!(capacity(&balanced, &idle), 1);
    }

    #[test]
    fn cpu_delta_and_meminfo_parsers_use_bounded_monotonic_counters() {
        assert_eq!(super::busy_percent(100, 60, 200, 110), Some(50));
        assert_eq!(super::busy_percent(100, 60, 100, 60), None);
        assert_eq!(super::busy_percent(200, 100, 100, 50), None);
        #[cfg(target_os = "linux")]
        {
            let text = "MemTotal: 4194304 kB\nMemAvailable: 2097152 kB\n";
            assert_eq!(super::parse_memory_mb(text, "MemAvailable"), Some(2048));
            assert_eq!(super::parse_memory_mb(text, "MemTotal"), Some(4096));
            assert_eq!(super::parse_memory_mb("MemTotal: 4096 kB\n", "MemAvailable"), None);
            assert_eq!(super::parse_linux_cpu_counters("cpu 100 10 20 60 5 2 3 4 50 5"), Some((204, 65)));
            assert_eq!(super::parse_linux_cpu_counters("cpu0 100 10 20 60"), None);
        }
    }

    #[test]
    fn native_sample_keeps_cpu_in_range_and_reads_the_current_volume() {
        let snapshot = super::sample(std::path::Path::new("."));
        assert!(snapshot.cpu.map_or(true, |busy| busy <= 100));
        assert!(snapshot.available_mb.is_some());
        #[cfg(any(target_os = "windows", all(target_os = "linux", target_pointer_width = "64")))]
        assert!(snapshot.disk_free_mb.is_some());
    }

    #[test]
    fn a_meter_compares_each_reading_with_the_one_before() {
        let mut meter = super::Meter::default();
        assert_eq!(meter.read(std::path::Path::new(".")).cpu, None, "nothing to compare the first one with");
        std::thread::sleep(std::time::Duration::from_millis(80));
        let host = meter.read(std::path::Path::new("."));
        assert!(host.cpu.is_none_or(|busy| busy <= 100));
        assert!(host.memory_free_mb.is_none_or(|free| host.memory_mb.is_some_and(|whole| free <= whole)));
        assert!(host.disk_free_mb.is_none_or(|free| host.disk_mb.is_some_and(|whole| free <= whole)));
        #[cfg(any(target_os = "windows", all(target_os = "linux", target_pointer_width = "64")))]
        assert!(host.memory_mb.is_some_and(|mb| mb > 0) && host.disk_mb.is_some_and(|mb| mb > 0));
    }
}
