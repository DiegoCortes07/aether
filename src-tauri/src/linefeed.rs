//! Incremental line reader for append-only JSONL files.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_READ_PER_TICK: u64 = 4 * 1024 * 1024;
const MAX_PARTIAL_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct Cursor {
    offset: u64,
    partial: Vec<u8>,
}

pub struct Poll {
    /// True when new bytes were read (used to decide when a followed file went quiet).
    pub grew: bool,
    /// Complete, trimmed, non-empty lines.
    pub lines: Vec<String>,
}

impl Cursor {
    pub fn at_start() -> Self {
        Self::default()
    }

    /// Starts at the current end of the file (or at 0 when it does not exist yet).
    pub fn at_end(path: &Path) -> Self {
        Self {
            offset: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            partial: Vec::new(),
        }
    }

    /// Bytes consumed so far (complete lines plus any buffered partial line).
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Reads whatever was appended since the last call. A half-written last line is kept until
    /// its newline arrives; a truncated or replaced file is followed from the start.
    pub fn poll(&mut self, path: &Path) -> Poll {
        let none = Poll { grew: false, lines: Vec::new() };
        let Ok(len) = std::fs::metadata(path).map(|m| m.len()) else {
            return none;
        };
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset {
            return none;
        }
        let Ok(mut file) = File::open(path) else {
            return none;
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return none;
        }
        let want = (len - self.offset).min(MAX_READ_PER_TICK);
        let mut buf = Vec::with_capacity(want as usize);
        if file.take(want).read_to_end(&mut buf).is_err() {
            return none;
        }
        self.offset += buf.len() as u64;
        self.partial.extend_from_slice(&buf);

        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(len) = self.partial[start..].iter().position(|b| *b == b'\n') {
            let text = String::from_utf8_lossy(&self.partial[start..start + len]);
            let text = text.trim();
            if !text.is_empty() {
                lines.push(text.to_owned());
            }
            start += len + 1;
        }
        // One move of the unfinished tail, not one per line: a 4 MiB read of short lines stays linear.
        self.partial.drain(..start);
        if self.partial.len() > MAX_PARTIAL_BYTES {
            self.partial.clear();
        }
        Poll { grew: true, lines }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("agent-radar-lf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join(name), dir)
    }

    fn append(path: &Path, s: &str) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        f.write_all(s.as_bytes()).unwrap();
    }

    #[test]
    fn returns_only_complete_lines_and_keeps_the_rest() {
        let (p, dir) = temp_file("a.jsonl");
        let mut c = Cursor::at_start();
        append(&p, "one\ntwo\nthr");
        assert_eq!(c.poll(&p).lines, vec!["one", "two"]);
        append(&p, "ee\n");
        assert_eq!(c.poll(&p).lines, vec!["three"]);
        assert!(!c.poll(&p).grew);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn at_end_skips_existing_content() {
        let (p, dir) = temp_file("a.jsonl");
        append(&p, "old\n");
        let mut c = Cursor::at_end(&p);
        assert!(c.poll(&p).lines.is_empty());
        append(&p, "new\n");
        assert_eq!(c.poll(&p).lines, vec!["new"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn truncation_restarts_from_the_top_and_blank_lines_are_dropped() {
        let (p, dir) = temp_file("a.jsonl");
        append(&p, "aaaa\nbbbb\ncccc\n"); // longer than the replacement, so it counts as truncated
        let mut c = Cursor::at_end(&p);
        std::fs::write(&p, "x\n\n  \ny\n").unwrap();
        assert_eq!(c.poll(&p).lines, vec!["x", "y"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_large_read_returns_every_line_in_order_and_keeps_the_partial_tail() {
        let (p, dir) = temp_file("big.jsonl");
        let body: String = (0..20_000).map(|i| format!("{{\"n\":{i}}}\n")).collect();
        append(&p, &format!("{body}  \n{{\"tail\""));
        let mut c = Cursor::at_start();
        let lines = c.poll(&p).lines;
        assert_eq!(lines.len(), 20_000);
        assert_eq!((lines[0].as_str(), lines[19_999].as_str()), ("{\"n\":0}", "{\"n\":19999}"));
        append(&p, ":1}\n");
        assert_eq!(c.poll(&p).lines, vec!["{\"tail\":1}"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_file_is_quietly_empty() {
        let (p, dir) = temp_file("missing.jsonl");
        let mut c = Cursor::at_start();
        let r = c.poll(&p);
        assert!(!r.grew && r.lines.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
