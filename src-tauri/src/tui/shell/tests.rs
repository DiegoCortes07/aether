use super::*;

#[test]
fn the_output_keeps_the_last_two_hundred_lines_and_says_it_was_cut() {
    let raw: String = (1..=500).map(|n| format!("linea {n}\n")).collect();
    let (kept, cut) = bounded(raw.as_bytes(), false);
    assert!(cut);
    let lines: Vec<&str> = kept.lines().collect();
    assert_eq!(lines.len(), MAX_LINES);
    assert_eq!((lines[0], lines[MAX_LINES - 1]), ("linea 301", "linea 500"));
    let (short, cut) = bounded(b"uno\ndos\n", false);
    assert_eq!((short.as_str(), cut), ("uno\ndos", false));
    assert!(bounded(b"uno", true).1, "bytes left out before the tail count as a cut");
}

#[test]
fn the_output_keeps_at_most_sixteen_kilobytes_from_a_line_start() {
    let raw: String = (0..40).map(|n| format!("{n:02}{}\n", "x".repeat(998))).collect();
    let (kept, cut) = bounded(raw.as_bytes(), false);
    assert!(cut && kept.len() <= MAX_BYTES, "{}", kept.len());
    assert!(kept.starts_with("2") || kept.starts_with("3"), "a whole line first: {}", &kept[..10]);
    assert!(kept.ends_with(&"x".repeat(998)), "the newest line is kept");
    let one: String = "ñ".repeat(MAX_BYTES);
    let (kept, cut) = bounded(one.as_bytes(), false);
    assert!(cut && kept.len() <= MAX_BYTES && kept.chars().all(|c| c == 'ñ'), "one long line is cut at a character");
}

#[test]
fn escape_sequences_and_control_characters_never_reach_the_chat() {
    let (kept, _) = bounded(b"\x1b[31mrojo\x1b[0m \x1b]0;titulo\x07fin\x07\x08", false);
    assert_eq!(kept, "rojo fin");
    let (kept, _) = bounded(b"10%\r50%\r100%\r\nhecho", false);
    assert_eq!(kept, "10%\n50%\n100%\nhecho", "a progress bar's carriage returns are lines");
}

// ---- the system's shell (PowerShell on Windows) ----------------------------------------------------------------------

/// A fresh folder under the test temp dir, removed when dropped.
struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn scratch() -> Scratch {
    let dir = std::env::temp_dir().join(format!("aether-shell-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

fn run(line: &str, folder: &Path, timeout: Duration) -> Ran {
    System.run(line, folder, timeout, &AtomicBool::new(false))
}

#[cfg(windows)]
#[test]
fn a_line_runs_in_its_folder_and_says_its_exit_code_with_stdout_and_stderr_in_one_output() {
    let dir = scratch();
    let ran = run("Write-Output 'uno'; [Console]::Error.WriteLine('dos'); Write-Output (Get-Location).Path; exit 3", &dir.0, TIMEOUT);
    assert_eq!(ran.ended, Ended::Exited(3));
    assert!(ran.output.contains("uno") && ran.output.contains("dos"), "both streams: {:?}", ran.output);
    let folder = std::fs::canonicalize(&dir.0).unwrap();
    let shown = ran.output.lines().find(|l| l.contains("aether-shell-")).unwrap_or_default();
    assert_eq!(std::fs::canonicalize(shown.trim()).ok(), Some(folder), "it ran in the folder: {:?}", ran.output);
    assert!(!ran.cut);
    assert_eq!(run("exit 0", &dir.0, TIMEOUT).ended, Ended::Exited(0));
}

#[cfg(windows)]
#[test]
fn quotes_and_accents_reach_the_shell_and_come_back_as_typed() {
    let dir = scratch();
    let ran = run(r#"Write-Output "a  b"; Write-Output 'ñandú «sí»'"#, &dir.0, TIMEOUT);
    assert_eq!(ran.ended, Ended::Exited(0));
    assert_eq!(ran.output, "a  b\nñandú «sí»");
}

#[cfg(windows)]
#[test]
fn a_line_past_its_time_is_killed_with_everything_it_started() {
    let dir = scratch();
    let started = Instant::now();
    // The grandchild would write its mark three seconds in, if it outlived the timeout.
    let ran = run(r#"cmd /c "ping -n 4 127.0.0.1 >nul & echo tarde> marca.txt"; Start-Sleep 30"#, &dir.0, Duration::from_secs(1));
    assert_eq!(ran.ended, Ended::TimedOut(Duration::from_secs(1)));
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    std::thread::sleep(Duration::from_secs(5));
    assert!(!dir.0.join("marca.txt").exists(), "the whole tree died with the shell");
}

#[cfg(windows)]
#[test]
fn stop_kills_a_running_line_at_once() {
    let dir = scratch();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let ran = System.run("Write-Output antes; Start-Sleep 30", &dir.0, TIMEOUT, &stop);
    killer.join().unwrap();
    assert_eq!(ran.ended, Ended::Killed);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[cfg(windows)]
#[test]
fn a_long_output_of_a_real_run_is_bounded_and_cleaned() {
    let dir = scratch();
    let ran = run("1..500 | ForEach-Object { \"linea $_\" }; Write-Output ([char]27 + '[31mrojo' + [char]27 + '[0m')", &dir.0, TIMEOUT);
    assert_eq!(ran.ended, Ended::Exited(0));
    assert!(ran.cut);
    let lines: Vec<&str> = ran.output.lines().collect();
    assert_eq!((lines.len(), lines[0], *lines.last().unwrap()), (MAX_LINES, "linea 302", "rojo"));
}
