//! The leftovers of a killed app, removed away from the turn that finds them: listing a full `%TEMP%` can take longer than
//! starting the turn.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Runs `sweep` over `folder` on a thread of its own, at most once per `every` for that folder and that `name`.
pub(crate) fn in_background(name: &'static str, folder: &Path, every: Duration, sweep: impl FnOnce(&Path) + Send + 'static) {
    static LAST: Mutex<Vec<(&'static str, PathBuf, Instant)>> = Mutex::new(Vec::new());
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        last.retain(|(_, _, at)| at.elapsed() < every);
        if last.iter().any(|(who, of, _)| *who == name && of == folder) { return; }
        last.push((name, folder.to_owned(), Instant::now()));
    }
    let folder = folder.to_owned();
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || sweep(&folder));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn each_folder_is_swept_once_until_its_time_passes() {
        let (tx, rx) = mpsc::channel();
        let go = |name, folder: &str, every| {
            let tx = tx.clone();
            in_background(name, Path::new(folder), every, move |of| tx.send((name, of.to_owned())).unwrap());
        };
        let hour = Duration::from_secs(3600);
        for _ in 0..2 { go("sweep-test-a", "one", hour); }
        go("sweep-test-a", "two", hour);
        go("sweep-test-b", "one", hour);
        drop(go);
        drop(tx);
        let mut swept: Vec<_> = rx.iter().collect();
        swept.sort();
        assert_eq!(swept, [("sweep-test-a", "one".into()), ("sweep-test-a", "two".into()), ("sweep-test-b", "one".into())]);
    }
}
