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

/// One running program, as the system counts it. Never its command line, its folder or its environment: they can hold a key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    /// The file name of its program, without its folder.
    pub name: String,
    /// When it started, as the system writes it: with `pid` it names this process and none that comes later.
    pub born: u64,
    pub started_ms: Option<u64>,
    /// Processor time used so far, in the unit of the counters of the whole machine.
    pub busy: u64,
    /// What it alone keeps in memory, so that several can be added up.
    pub memory: u64,
    /// Bytes read and written so far, of any kind. `None` when the system does not tell.
    pub moved: Option<u64>,
}

/// What a disk has done so far. `busy` and `time` share a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Work { busy: u64, time: u64, read: u64, written: u64 }

/// A fixed disk with its own letter or mount point.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disk {
    pub name: String,
    pub free_mb: u64,
    pub size_mb: u64,
    /// Part of the time it was working, and bytes per second. `None` when the system does not count them.
    pub busy: Option<u64>,
    pub read: Option<u64>,
    pub written: Option<u64>,
}

/// One program between two looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub process: Process,
    /// Of the whole processor, not of one of its cores.
    pub cpu: Option<f64>,
    /// Bytes per second.
    pub moved: Option<u64>,
}

/// What was running at one moment. Two of them say how much each one uses (`between`).
pub struct Look { at: std::time::Instant, counters: Option<(u64, u64)>, processes: Vec<Process>, disks: Vec<(Disk, Option<Work>)> }

/// This machine between two looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    pub host: Host,
    pub cores: usize,
    pub disks: Vec<Disk>,
    pub processes: Vec<Used>,
}

/// Starts nothing and waits for nothing.
pub fn look() -> Look {
    let disks = volumes().into_iter().filter_map(|(name, dir, work)| {
        let (free_mb, size_mb) = volume_mb(&dir)?;
        Some((Disk { name, free_mb, size_mb, ..Disk::default() }, work))
    }).collect();
    Look { at: std::time::Instant::now(), counters: cpu_counters(), processes: processes(), disks }
}

/// What ended or started in between has nothing to be compared with: the first is left out, the second has no use yet.
pub fn between(before: &Look, after: &Look) -> Use {
    let ms = after.at.saturating_duration_since(before.at).as_millis().max(1);
    let per_second = |from: u64, to: u64| to.checked_sub(from).map(|moved| (moved as u128 * 1000 / ms) as u64);
    let counters = before.counters.zip(after.counters);
    let total = counters.and_then(|(a, b)| b.0.checked_sub(a.0)).filter(|total| *total > 0);
    let (memory_free_mb, memory_mb) = memory_mb();
    let processes = after.processes.iter().map(|now| {
        let past = before.processes.iter().find(|past| past.pid == now.pid && past.born == now.born);
        Used {
            cpu: past.zip(total).and_then(|(past, total)| Some((now.busy.checked_sub(past.busy)? as f64 * 100.0 / total as f64).min(100.0))),
            moved: past.and_then(|past| per_second(past.moved?, now.moved?)),
            process: now.clone(),
        }
    }).collect();
    let disks = after.disks.iter().map(|(disk, now)| {
        let past = before.disks.iter().find(|(past, _)| past.name == disk.name).and_then(|(_, work)| *work);
        let (past, now) = match past.zip(*now) { Some((past, now)) => (Some(past), Some(now)), None => (None, None) };
        let busy = past.zip(now).and_then(|(past, now)| {
            let time = now.time.checked_sub(past.time).filter(|time| *time > 0)?;
            Some((now.busy.saturating_sub(past.busy) as u128 * 100 / time as u128).min(100) as u64)
        });
        let rate = |of: fn(&Work) -> u64| past.zip(now).and_then(|(past, now)| per_second(of(&past), of(&now)));
        Disk { busy, read: rate(|work| work.read), written: rate(|work| work.written), ..disk.clone() }
    }).collect();
    Use {
        host: Host { cpu: counters.and_then(|(a, b)| busy_percent(a.0, a.1, b.0, b.1)), memory_free_mb, memory_mb, ..Host::default() },
        cores: thread::available_parallelism().map_or(1, usize::from), disks, processes,
    }
}

/// The process that has that number now.
pub fn process(pid: u32) -> Option<Process> { processes().into_iter().find(|one| one.pid == pid) }

/// What the kernel answers about every process at once, also those of other users: no process is opened.
#[cfg(target_os = "windows")]
#[repr(C)]
struct ProcessRow {
    next: u32, threads: u32, private_working_set: u64, hard_faults: u32, most_threads: u32, cycles: u64,
    created: u64, user: u64, kernel: u64, name_bytes: u16, name_room: u16, name: *const u16,
    priority: i32, pid: usize, parent: usize, handles: u32, session: u32, key: usize,
    peak_virtual: usize, virtual_size: usize, faults: u32, peak_working_set: usize, working_set: usize,
    pools: [usize; 4], pagefile: usize, peak_pagefile: usize, private_pages: usize,
    reads: u64, writes: u64, others: u64, read: u64, written: u64, other: u64,
}

#[cfg(target_os = "windows")]
#[link(name = "ntdll")]
extern "system" { fn NtQuerySystemInformation(class: i32, buffer: *mut u8, size: u32, needed: *mut u32) -> i32; }

/// From the epoch of Windows, in tenths of a microsecond, to ours in milliseconds.
#[cfg(target_os = "windows")]
fn epoch_ms(filetime: u64) -> Option<u64> { (filetime / 10_000).checked_sub(11_644_473_600_000) }

/// Every process there is now, also those of other users.
#[cfg(target_os = "windows")]
pub fn processes() -> Vec<Process> {
    const PROCESSES: i32 = 5;
    const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;
    let mut size = 512 * 1024;
    for _ in 0..8 {
        // In words of eight bytes, which is how its rows are aligned.
        let mut buffer = vec![0u64; size / 8];
        let mut needed = 0u32;
        // SAFETY: the buffer is writable, has the size that is passed and outlives the call.
        let status = unsafe { NtQuerySystemInformation(PROCESSES, buffer.as_mut_ptr().cast(), size as u32, &mut needed) };
        if status == TOO_SMALL { size = (size * 2).max(needed as usize + 64 * 1024); continue; }
        if status < 0 { return Vec::new(); }
        let (base, end) = (buffer.as_ptr().cast::<u8>(), buffer.len() * 8);
        let (mut at, mut found) = (0usize, Vec::new());
        while at % 8 == 0 && at + std::mem::size_of::<ProcessRow>() <= end {
            // SAFETY: the row is whole inside the buffer and aligned; the kernel wrote it.
            let row = unsafe { &*base.add(at).cast::<ProcessRow>() };
            let (name, bytes) = (row.name as usize, row.name_bytes as usize);
            let inside = name % 2 == 0 && name >= base as usize && name + bytes <= base as usize + end;
            // SAFETY: the name lies inside the same buffer, which was just checked.
            let name = if inside { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(row.name, bytes / 2) }) } else { String::new() };
            // Number 0 is the time that nobody uses.
            if row.pid != 0 {
                found.push(Process {
                    pid: row.pid as u32, parent: row.parent as u32, name, born: row.created, started_ms: epoch_ms(row.created),
                    busy: row.user.saturating_add(row.kernel), memory: row.private_working_set, moved: Some(row.read.saturating_add(row.written)),
                });
            }
            if row.next == 0 { break; }
            at += row.next as usize;
        }
        return found;
    }
    Vec::new()
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const u8, how: u32, flags: u32, template: isize) -> isize;
    fn DeviceIoControl(device: isize, code: u32, input: *const u8, input_size: u32, output: *mut u8, output_size: u32, returned: *mut u32, overlapped: *mut u8) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Default)]
struct DiskPerformance {
    read: u64, written: u64, read_time: u64, write_time: u64, idle: u64,
    reads: u32, writes: u32, queue: u32, splits: u32, time: u64, device: u32, manager: [u16; 8],
}

/// Only the disks of the PC: a network folder that does not answer, or a drive without its disc, would keep everybody waiting.
#[cfg(target_os = "windows")]
fn volumes() -> Vec<(String, std::path::PathBuf, Option<Work>)> {
    const FIXED: u32 = 3;
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    // SAFETY: takes nothing.
    let letters = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|n| letters >> n & 1 == 1).map(|n| format!("{}:", (b'A' + n) as char)).filter(|name| {
        let root = wide(&format!("{name}\\"));
        // SAFETY: a path that ends in zero and outlives the call.
        unsafe { GetDriveTypeW(root.as_ptr()) == FIXED }
    }).map(|name| {
        let work = disk_work(&wide(&format!("\\\\.\\{name}")));
        (name.clone(), format!("{name}\\").into(), work)
    }).collect()
}

/// Opened without any access to what it keeps, which is enough to ask how much it works.
#[cfg(target_os = "windows")]
fn disk_work(device: &[u16]) -> Option<Work> {
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const IOCTL_DISK_PERFORMANCE: u32 = 0x7_0020;
    // SAFETY: `device` ends in zero; the other arguments are constants.
    let handle = unsafe { CreateFileW(device.as_ptr(), 0, SHARE_ALL, std::ptr::null(), OPEN_EXISTING, 0, 0) };
    if handle == -1 { return None; }
    let (mut told, mut returned) = (DiskPerformance::default(), 0u32);
    let size = std::mem::size_of::<DiskPerformance>() as u32;
    // SAFETY: the handle is open, and the answer fits in `told`, whose size is passed.
    let ok = unsafe { DeviceIoControl(handle, IOCTL_DISK_PERFORMANCE, std::ptr::null(), 0, (&mut told as *mut DiskPerformance).cast(), size, &mut returned, std::ptr::null_mut()) };
    // SAFETY: closed once, and not used again.
    unsafe { CloseHandle(handle) };
    (ok != 0).then(|| Work { busy: told.time.saturating_sub(told.idle), time: told.time, read: told.read, written: told.written })
}

/// Every process there is now, also those of other users.
#[cfg(target_os = "linux")]
pub fn processes() -> Vec<Process> {
    let booted = fs::read_to_string("/proc/stat").ok()
        .and_then(|text| text.lines().find_map(|line| line.strip_prefix("btime ")?.trim().parse::<u64>().ok()));
    let Ok(entries) = fs::read_dir("/proc") else { return Vec::new() };
    entries.flatten().filter_map(|entry| {
        let pid = entry.file_name().to_str()?.parse::<u32>().ok()?;
        let read = |name: &str| fs::read_to_string(entry.path().join(name)).ok();
        let mut found = parse_linux_process(pid, &read("stat")?, &read("statm").unwrap_or_default(), booted)?;
        // Only the processes of this user say it.
        found.moved = read("io").and_then(|text| {
            let of = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)?.trim().parse::<u64>().ok());
            Some(of("read_bytes:")? + of("write_bytes:")?)
        });
        Some(found)
    }).collect()
}

/// `stat` holds the name between parentheses, and a name may hold them too: the last one closes it.
#[cfg(target_os = "linux")]
fn parse_linux_process(pid: u32, stat: &str, statm: &str, booted: Option<u64>) -> Option<Process> {
    /// Ticks per second and bytes per page of every Linux that Aether is built for.
    const TICKS: u64 = 100;
    const PAGE: u64 = 4096;
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    // Ended, and waiting for its parent to ask how.
    if matches!(fields.first(), Some(&("Z" | "X"))) { return None; }
    // Counted from the third field, the state.
    let number = |field: usize| fields.get(field - 3)?.parse::<u64>().ok();
    let pages: Vec<u64> = statm.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let born = number(22)?;
    Some(Process {
        pid, parent: number(4)? as u32, name: stat.get(open + 1..close)?.rsplit(['/', '\\']).next()?.to_owned(), born,
        started_ms: booted.map(|at| at * 1000 + born * 1000 / TICKS),
        busy: number(14)?.saturating_add(number(15)?),
        memory: pages.get(1).copied().unwrap_or(0).saturating_sub(pages.get(2).copied().unwrap_or(0)) * PAGE,
        moved: None,
    })
}

#[cfg(target_os = "linux")]
fn volumes() -> Vec<(String, std::path::PathBuf, Option<Work>)> {
    let stats = fs::read_to_string("/proc/diskstats").unwrap_or_default();
    parse_linux_mounts(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default()).into_iter()
        .map(|(device, mount)| (mount.clone(), mount.into(), parse_linux_disk(&stats, &device, now_ms()))).collect()
}

#[cfg(target_os = "linux")]
fn now_ms() -> u64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |at| at.as_millis() as u64) }

/// Each disk once, where its root is mounted. Images of packages (`/dev/loop…`) are not disks of the user.
#[cfg(target_os = "linux")]
fn parse_linux_mounts(text: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let Some((mount, source)) = line.split_once(" - ") else { continue };
        let (mount, source): (Vec<&str>, Vec<&str>) = (mount.split_whitespace().collect(), source.split_whitespace().collect());
        let (Some(device), Some(root), Some(at), Some(from)) = (mount.get(2), mount.get(3), mount.get(4), source.get(1)) else { continue };
        if *root != "/" || !from.starts_with("/dev/") || from.starts_with("/dev/loop") || found.len() == 8 { continue; }
        if !found.iter().any(|(known, _)| known == device) { found.push(((*device).to_owned(), (*at).to_owned())); }
    }
    found
}

#[cfg(target_os = "linux")]
fn parse_linux_disk(stats: &str, device: &str, now: u64) -> Option<Work> {
    const SECTOR: u64 = 512;
    let (major, minor) = device.split_once(':')?;
    let fields: Vec<&str> = stats.lines().map(|line| line.split_whitespace().collect::<Vec<_>>())
        .find(|fields| fields.first() == Some(&major) && fields.get(1) == Some(&minor))?;
    let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
    Some(Work { busy: number(12)?, time: now, read: number(5)? * SECTOR, written: number(9)? * SECTOR })
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn processes() -> Vec<Process> { Vec::new() }

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn volumes() -> Vec<(String, std::path::PathBuf, Option<Work>)> { Vec::new() }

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

    fn look(seconds: u64, total: u64, idle: u64, processes: Vec<super::Process>, work: Option<super::Work>) -> super::Look {
        // Both looks share their start, so only what they say sets them apart.
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let at = *START.get_or_init(std::time::Instant::now) + std::time::Duration::from_secs(seconds);
        let disk = super::Disk { name: "C:".into(), free_mb: 10, size_mb: 100, ..super::Disk::default() };
        super::Look { at, counters: Some((total, idle)), processes, disks: vec![(disk, work)] }
    }

    fn process(pid: u32, born: u64, busy: u64, moved: u64) -> super::Process {
        super::Process { pid, name: "app".into(), born, busy, moved: Some(moved), ..super::Process::default() }
    }

    #[test]
    fn two_looks_say_what_each_program_and_each_disk_used_in_between() {
        let work = |busy, time, read, written| Some(super::Work { busy, time, read, written });
        let before = look(0, 1000, 500, vec![process(1, 7, 100, 50), process(2, 7, 10, 0)], work(10, 100, 0, 1000));
        let after = look(2, 2000, 1000, vec![process(1, 7, 350, 4050), process(2, 9, 900, 9), process(3, 1, 5, 5)], work(60, 300, 4000, 3000));
        let told = super::between(&before, &after);
        assert_eq!(told.host.cpu, Some(50));
        assert!(told.cores >= 1);
        let of = |pid: u32| told.processes.iter().find(|used| used.process.pid == pid).unwrap();
        assert_eq!((of(1).cpu, of(1).moved), (Some(25.0), Some(2000)));
        assert_eq!((of(2).cpu, of(2).moved), (None, None), "the number was given to another process meanwhile");
        assert_eq!(of(3).cpu, None, "it has just started");
        assert_eq!((told.disks[0].busy, told.disks[0].read, told.disks[0].written), (Some(25), Some(2000), Some(1000)));
        let silent = super::between(&look(0, 1, 1, vec![], None), &look(1, 2, 2, vec![], None));
        assert_eq!((silent.disks[0].busy, silent.disks[0].free_mb), (None, 10), "its room is known all the same");
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    #[test]
    fn this_process_is_found_with_its_use_and_an_ended_one_is_not() {
        let before = super::look();
        let (mut spun, start) = (0u64, std::time::Instant::now());
        while start.elapsed() < std::time::Duration::from_millis(300) { spun = std::hint::black_box(spun.wrapping_add(1)); }
        let told = super::between(&before, &super::look());
        let own = told.processes.iter().find(|used| used.process.pid == std::process::id()).expect("this very process");
        let file = std::env::current_exe().unwrap().file_stem().unwrap().to_string_lossy().into_owned();
        assert!(file.starts_with(own.process.name.trim_end_matches(".exe")), "{} {file}", own.process.name);
        assert!(own.cpu.is_some_and(|cpu| cpu > 0.0 && cpu <= 100.0) && own.process.memory > 100_000, "{own:?}");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        assert!(own.process.started_ms.is_some_and(|at| at <= now + 2_000 && now - at.min(now) < 3_600_000), "{own:?}");
        assert!(told.processes.iter().all(|used| !used.process.name.contains(['/', '\\'])), "a name, never a folder");
        assert!(told.disks.iter().all(|disk| disk.free_mb <= disk.size_mb) && told.host.memory_mb.is_some());
        assert_eq!(super::process(std::process::id()).map(|one| one.born), Some(own.process.born));
        assert_eq!(super::process(u32::MAX - 1), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_proc_says_is_read_by_field_whatever_a_program_is_called() {
        let stat = "42 (a (b) c) S 7 42 42 0 -1 4194304 10 0 0 0 150 50 0 0 20 0 1 0 1000 1 1";
        let found = super::parse_linux_process(42, stat, "900 300 100 1 0 1 0", Some(1_000)).unwrap();
        assert_eq!((found.name.as_str(), found.parent, found.busy, found.born, found.started_ms, found.memory),
            ("a (b) c", 7, 200, 1000, Some(1_010_000), 200 * 4096));
        // Linux comm is not necessarily a filename (kernel workers use slashes).
        for label in ["kworker/0:1", "/bin/0:1", r"job\0:1"] {
            let named = super::parse_linux_process(42, &stat.replace("a (b) c", label), "", None).unwrap();
            assert_eq!(named.name, "0:1");
        }
        assert_eq!(super::parse_linux_process(42, &stat.replace(") S ", ") Z "), "", None), None, "it ended");
        let mounts = "22 1 259:2 / / rw shared:1 - ext4 /dev/nvme0n1p2 rw\n23 22 259:2 / /again rw - ext4 /dev/nvme0n1p2 rw\n\
            24 22 7:1 / /snap/x ro - squashfs /dev/loop1 ro\n25 22 0:5 / /proc rw - proc proc rw\n";
        assert_eq!(super::parse_linux_mounts(mounts), [("259:2".to_owned(), "/".to_owned())]);
        let disk = super::parse_linux_disk("259 2 nvme0n1p2 5 0 8 1 9 0 16 1 0 77 9\n", "259:2", 500).unwrap();
        assert_eq!((disk.busy, disk.time, disk.read, disk.written), (77, 500, 8 * 512, 16 * 512));
    }
}
