//! Durable, redacted metadata for supervised live tests. Never stores plan values or screens.

use super::{agent_digest, Memory};
use crate::{assistant::fmt_utc, collector::now_ms};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

const LIVE_JOURNAL_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS live_test_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  objective TEXT NOT NULL,
  target TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  finished_at INTEGER,
  current_step INTEGER
);
CREATE TABLE IF NOT EXISTS live_test_steps (
  run_id INTEGER NOT NULL REFERENCES live_test_runs(id),
  position INTEGER NOT NULL,
  label TEXT NOT NULL,
  action TEXT NOT NULL,
  outcome TEXT NOT NULL DEFAULT 'pending',
  reason TEXT,
  started_at INTEGER,
  finished_at INTEGER,
  PRIMARY KEY (run_id, position)
);
CREATE TABLE IF NOT EXISTS live_test_notes (
  id INTEGER PRIMARY KEY,
  run_id INTEGER NOT NULL REFERENCES live_test_runs(id),
  step INTEGER,
  body TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  FOREIGN KEY (run_id, step) REFERENCES live_test_steps(run_id, position)
);
CREATE INDEX IF NOT EXISTS live_test_notes_run ON live_test_notes(run_id, id);
";

const LIVE_JOURNAL_UNAVAILABLE: &str = "Live test journal unavailable.";
const LIVE_RUN_NOT_FOUND: &str = "Live test run not found.";
const LIVE_STEP_TRANSITION: &str = "Invalid live test step transition.";
const LIVE_MAX_STEPS: usize = 20;
const LIVE_MAX_NOTES: usize = 20;
const LIVE_NOTE_CHARS: usize = 240;

/// Positions are zero-based. An unset cursor means no step was attempted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveRunHeader {
    pub(crate) id: i64,
    pub(crate) objective: String,
    pub(crate) target: String,
    pub(crate) started_at: u64,
    pub(crate) finished_at: Option<u64>,
    pub(crate) current_step: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveStep {
    pub(crate) label: String,
    pub(crate) action: String,
    pub(crate) outcome: String,
    pub(crate) reason: Option<String>,
    pub(crate) started_at: Option<u64>,
    pub(crate) finished_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiveStepOutcome<'a> {
    Running,
    Passed,
    KeySent,
    /// An app-created screenshot basename, never a path or image data.
    Captured(&'a str),
    /// Only a diagnostic reason, never raw response, terminal output, or step values.
    Failed(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveNote {
    pub(crate) step: Option<usize>,
    pub(crate) text: String,
    pub(crate) created_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveRun {
    pub(crate) header: LiveRunHeader,
    pub(crate) steps: Vec<LiveStep>,
    pub(crate) notes: Vec<LiveNote>,
}

impl LiveRun {
    /// Metadata only, bounded by the storage limits for steps, notes, and fields.
    pub(crate) fn summary(&self) -> String {
        use std::fmt::Write as _;

        let run = &self.header;
        let mut out = format!(
            "Live test #{} — {}\nTarget: {} · Started: {}",
            run.id,
            run.objective,
            run.target,
            fmt_utc(run.started_at)
        );
        if let Some(finished) = run.finished_at {
            let count = |state| {
                self.steps
                    .iter()
                    .filter(|step| step.outcome == state)
                    .count()
            };
            let _ = write!(
                out,
                "\nFinished: {} passed, {} keys sent, {} failed · {}",
                count("passed"),
                count("key_sent"),
                count("failed"),
                fmt_utc(finished)
            );
        } else {
            out.push_str(" · Not marked finished");
            if let Some(current) = run.current_step.filter(|&i| {
                self.steps
                    .get(i)
                    .is_some_and(|step| step.outcome == "running")
            }) {
                let _ = write!(
                    out,
                    "\nCurrent: {}/{} (last recorded)",
                    current + 1,
                    self.steps.len()
                );
            }
        }
        for (index, step) in self.steps.iter().enumerate() {
            let _ = write!(
                out,
                "\n{}. {} ({}): {}",
                index + 1,
                step.label,
                step.action,
                step.outcome
            );
            if let Some(reason) = &step.reason {
                let _ = write!(out, " — {reason}");
            }
        }
        if !self.notes.is_empty() {
            out.push_str("\nUser notes:");
            for note in &self.notes {
                let body = note.text.replace('\n', "\n  ");
                if let Some(index) = note.step {
                    let _ = write!(out, "\n- Step {}: {}", index + 1, body);
                } else {
                    let _ = write!(out, "\n- Run: {}", body);
                }
            }
        }
        out
    }
}

pub(super) fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(LIVE_JOURNAL_SCHEMA)
        .map_err(live_journal_error)
}

pub(super) fn clear(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(live_journal_error)?;
    // Do not reset the run sequence. A worker on a wiped run may still hold its ID.
    tx.execute_batch(
        "DELETE FROM live_test_notes; DELETE FROM live_test_steps; DELETE FROM live_test_runs;",
    )
    .map_err(live_journal_error)?;
    tx.commit().map_err(live_journal_error)
}

fn live_journal_error(_: rusqlite::Error) -> String {
    LIVE_JOURNAL_UNAVAILABLE.into()
}

fn live_journal_text(raw: &str, max: usize) -> String {
    agent_digest::finish_redacted(&redact_journal_field(raw), max)
}

fn redact_journal_field(raw: &str) -> String {
    // URL queries and fragments are not necessary for identifying a checked page and can contain
    // opaque credentials without a recognizable key name. Do this before generic redaction and
    // before truncation, while the original URLs and any multiline private keys are still intact.
    let mut text = String::with_capacity(raw.len());
    for chunk in raw.split_inclusive(char::is_whitespace) {
        if let Some(start) = chunk.find(['?', '#']) {
            let prefix = &chunk[..start];
            if prefix.contains('/')
                || prefix.contains("localhost:")
                || prefix.contains("127.0.0.1:")
                || prefix.contains("[::1]:")
            {
                text.push_str(prefix);
                text.push_str(&chunk[chunk.trim_end().len()..]);
                continue;
            }
        }
        text.push_str(chunk);
    }
    let visible = text.replace(
        [
            '\u{061c}', '\u{200b}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}',
            '\u{202d}', '\u{202e}', '\u{2060}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
            '\u{feff}',
        ],
        "",
    );
    agent_digest::store_redact(&visible)
}

/// Notes are the user's words, not compact action labels. Redact the complete string first
/// (including multiline secrets), then preserve printable text and ordinary line breaks.
fn live_note_text(raw: &str) -> String {
    let redacted = redact_journal_field(raw).replace("\r\n", "\n");
    let mut text: String = redacted
        .chars()
        .map(|c| if c != '\n' && c.is_control() { ' ' } else { c })
        .take(LIVE_NOTE_CHARS + 1)
        .collect();
    if text.chars().count() > LIVE_NOTE_CHARS {
        text.pop();
        text.pop();
        text.push('…');
    }
    text
}

fn live_header_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<LiveRunHeader> {
    Ok(LiveRunHeader {
        id: row.get(0)?,
        objective: row.get(1)?,
        target: row.get(2)?,
        started_at: row.get(3)?,
        finished_at: row.get(4)?,
        current_step: row.get(5)?,
    })
}

fn live_read_header(conn: &Connection, id: Option<i64>) -> Result<Option<LiveRunHeader>, String> {
    conn.query_row(
        "SELECT id, objective, target, started_at, finished_at, current_step
         FROM live_test_runs WHERE id = COALESCE(?1, (SELECT MAX(id) FROM live_test_runs))",
        [id],
        live_header_from,
    )
    .optional()
    .map_err(live_journal_error)
}

impl Memory {
    /// App-owned directory for optional local artifacts; in-memory journals cannot host them.
    pub(crate) fn live_data_dir(&self) -> Option<PathBuf> {
        let conn = self.conn.lock().ok()?;
        let path = Path::new(conn.path()?);
        if !path.is_absolute() {
            return None;
        }
        path.parent().map(Path::to_path_buf)
    }

    fn live_journal_write<T>(
        &self,
        write: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut conn = self.conn.lock().map_err(|_| LIVE_JOURNAL_UNAVAILABLE)?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(live_journal_error)?;
        let result = write(&tx)?;
        tx.commit().map_err(live_journal_error)?;
        Ok(result)
    }

    /// Takes labels and action names only, never the plan's step values.
    pub(crate) fn live_run_start(
        &self,
        objective: &str,
        target: &str,
        steps: &[(&str, &str)],
    ) -> Result<i64, String> {
        if steps.is_empty() || steps.len() > LIVE_MAX_STEPS {
            return Err("Invalid live test step count.".into());
        }
        let objective = live_journal_text(objective, 160);
        let target = live_journal_text(target, 240);
        let labels = steps
            .iter()
            .map(|(label, action)| (live_journal_text(label, 100), live_journal_text(action, 24)))
            .collect::<Vec<_>>();
        if objective.is_empty()
            || target.is_empty()
            || labels
                .iter()
                .any(|(label, action)| label.is_empty() || action.is_empty())
        {
            return Err("Missing live test metadata.".into());
        }
        self.live_journal_write(|tx| {
            tx.execute(
                "INSERT INTO live_test_runs (objective, target, started_at) VALUES (?1, ?2, ?3)",
                params![objective, target, now_ms()],
            )
            .map_err(live_journal_error)?;
            let id = tx.last_insert_rowid();
            let mut insert = tx
                .prepare("INSERT INTO live_test_steps (run_id, position, label, action) VALUES (?1, ?2, ?3, ?4)")
                .map_err(live_journal_error)?;
            for (index, (label, action)) in labels.iter().enumerate() {
                insert.execute(params![id, index, label, action]).map_err(live_journal_error)?;
            }
            Ok(id)
        })
    }

    pub(crate) fn live_run_step(
        &self,
        id: i64,
        index: usize,
        outcome: LiveStepOutcome<'_>,
    ) -> Result<(), String> {
        let (state, reason) = match outcome {
            LiveStepOutcome::Running => ("running", None),
            LiveStepOutcome::Passed => ("passed", None),
            LiveStepOutcome::KeySent => ("key_sent", None),
            LiveStepOutcome::Captured(name) => {
                let valid = name
                    .strip_prefix("live-test-")
                    .and_then(|stem| stem.strip_suffix(".png"))
                    .is_some_and(|id| {
                        uuid::Uuid::parse_str(id).is_ok_and(|uuid| {
                            uuid.get_version_num() == 4 && uuid.hyphenated().to_string() == id
                        })
                    });
                if !valid {
                    return Err("Invalid live test capture name.".into());
                }
                ("passed", Some(format!("Captura: {name}")))
            }
            LiveStepOutcome::Failed(reason) => ("failed", Some(live_journal_text(reason, 120))),
        };
        let running = outcome == LiveStepOutcome::Running;
        let required_action =
            matches!(outcome, LiveStepOutcome::Captured(_)).then_some("screenshot");
        self.live_journal_write(|tx| {
            let run = live_read_header(tx, Some(id))?.ok_or(LIVE_RUN_NOT_FOUND)?;
            let in_order = if running {
                index == run.current_step.map_or(0, |step| step + 1)
            } else {
                Some(index) == run.current_step
            };
            if run.finished_at.is_some() || !in_order {
                return Err(LIVE_STEP_TRANSITION.into());
            }
            let now = now_ms();
            let changed = if running {
                tx.execute(
                    "UPDATE live_test_steps SET outcome = 'running', started_at = ?3
                     WHERE run_id = ?1 AND position = ?2 AND outcome = 'pending'
                       AND NOT EXISTS (
                         SELECT 1 FROM live_test_steps WHERE run_id = ?1 AND outcome = 'running'
                       )",
                    params![id, index, now],
                )
            } else {
                tx.execute(
                    "UPDATE live_test_steps SET outcome = ?3, reason = ?4, finished_at = ?5
                     WHERE run_id = ?1 AND position = ?2 AND outcome = 'running'
                       AND (?6 IS NULL OR action = ?6)",
                    params![id, index, state, reason, now, required_action],
                )
            }
            .map_err(live_journal_error)?;
            if changed != 1 {
                return Err(LIVE_STEP_TRANSITION.into());
            }
            if running {
                tx.execute(
                    "UPDATE live_test_runs SET current_step = ?2 WHERE id = ?1",
                    params![id, index],
                )
                .map_err(live_journal_error)?;
            }
            Ok(())
        })
    }

    /// Closes an explicitly owned run, not other processes' unfinished runs.
    pub(crate) fn live_run_finish(&self, id: i64) -> Result<(), String> {
        self.live_journal_write(|tx| {
            let run = live_read_header(tx, Some(id))?.ok_or(LIVE_RUN_NOT_FOUND)?;
            if run.finished_at.is_some() {
                return Ok(());
            }
            let now = now_ms();
            tx.execute(
                "UPDATE live_test_steps
                 SET outcome = 'failed', reason = 'test worker stopped before completing the step', finished_at = ?2
                 WHERE run_id = ?1 AND outcome IN ('pending', 'running')",
                params![id, now],
            )
            .map_err(live_journal_error)?;
            tx.execute(
                "UPDATE live_test_runs SET finished_at = ?2 WHERE id = ?1",
                params![id, now],
            )
            .map_err(live_journal_error)?;
            Ok(())
        })
    }

    /// Binds the note to the selected run's cursor in the same transaction as the insert.
    pub(crate) fn live_run_note(&self, id: i64, raw: &str) -> Result<LiveNote, String> {
        if raw.chars().take(LIVE_NOTE_CHARS + 1).count() > LIVE_NOTE_CHARS {
            return Err(format!(
                "Live test notes are limited to {LIVE_NOTE_CHARS} characters."
            ));
        }
        let text = live_note_text(raw);
        if text.trim().is_empty() {
            return Err("Live test note is empty.".into());
        }
        self.live_journal_write(|tx| {
            let run = live_read_header(tx, Some(id))?.ok_or(LIVE_RUN_NOT_FOUND)?;
            let count: usize = tx
                .query_row("SELECT COUNT(*) FROM live_test_notes WHERE run_id = ?1", [id], |r| r.get(0))
                .map_err(live_journal_error)?;
            if count >= LIVE_MAX_NOTES {
                return Err(format!("Live test runs can store up to {LIVE_MAX_NOTES} notes."));
            }
            let note = LiveNote {
                step: run.current_step,
                text,
                created_at: now_ms(),
            };
            tx.execute(
                "INSERT INTO live_test_notes (run_id, step, body, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, note.step, note.text, note.created_at],
            )
            .map_err(live_journal_error)?;
            Ok(note)
        })
    }

    /// With no id, reads the latest run. All parts are read from the same SQLite snapshot.
    pub(crate) fn live_run(&self, id: Option<i64>) -> Result<Option<LiveRun>, String> {
        let mut conn = self.conn.lock().map_err(|_| LIVE_JOURNAL_UNAVAILABLE)?;
        let tx = conn.transaction().map_err(live_journal_error)?;
        let Some(header) = live_read_header(&tx, id)? else {
            return Ok(None);
        };
        let steps = {
            let mut stmt = tx
                .prepare(
                    "SELECT label, action, outcome, reason, started_at, finished_at
                 FROM live_test_steps WHERE run_id = ?1 ORDER BY position",
                )
                .map_err(live_journal_error)?;
            let rows = stmt
                .query_map([header.id], |r| {
                    Ok(LiveStep {
                        label: r.get(0)?,
                        action: r.get(1)?,
                        outcome: r.get(2)?,
                        reason: r.get(3)?,
                        started_at: r.get(4)?,
                        finished_at: r.get(5)?,
                    })
                })
                .map_err(live_journal_error)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(live_journal_error)?
        };
        let notes = {
            let mut stmt = tx.prepare(
                "SELECT step, body, created_at FROM live_test_notes WHERE run_id = ?1 ORDER BY id",
            ).map_err(live_journal_error)?;
            let rows = stmt
                .query_map([header.id], |r| {
                    Ok(LiveNote {
                        step: r.get(0)?,
                        text: r.get(1)?,
                        created_at: r.get(2)?,
                    })
                })
                .map_err(live_journal_error)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(live_journal_error)?
        };
        Ok(Some(LiveRun {
            header,
            steps,
            notes,
        }))
    }

    pub(crate) fn live_recent_runs(&self, limit: usize) -> Result<Vec<LiveRunHeader>, String> {
        let conn = self.conn.lock().map_err(|_| LIVE_JOURNAL_UNAVAILABLE)?;
        let mut stmt = conn
            .prepare(
                "SELECT id, objective, target, started_at, finished_at, current_step
             FROM live_test_runs ORDER BY id DESC LIMIT ?1",
            )
            .map_err(live_journal_error)?;
        let rows = stmt
            .query_map([limit.min(20)], live_header_from)
            .map_err(live_journal_error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(live_journal_error)
    }
}
