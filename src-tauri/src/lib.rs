pub mod agent_digest;
pub mod mcp;
mod tool_time;
pub mod agent_feed;
pub mod adapters;
pub mod aether;
pub(crate) mod live_test;
pub mod away;
pub mod assistant;
pub mod assistant_agy;
pub(crate) mod assistant_agy_native;
pub mod assistant_claude;
pub(crate) mod assistant_claude_native;
pub(crate) mod assistant_codex_native;
pub mod assistant_codex;
pub mod assistant_deepseek;
pub mod assistant_opencode;
pub(crate) mod assistant_opencode_native;
pub mod assistant_anthropic_api;
pub mod assistant_openai_api;
pub mod assistant_compat;
pub mod assistant_local;
pub mod agy_session;
pub mod agy_watcher;
pub mod native_transcript;
pub mod session_timeline;
pub mod opencode_process;
pub mod opencode_transcript;
pub mod opencode_session;
pub mod opencode_watcher;
pub mod codex_usage;
pub mod deepseek_balance;
mod engram;
pub mod deepseek_usage;
pub mod offline;
pub mod observer;
pub mod file_diff;
pub mod codex_watcher;
pub mod agy_statusline;
pub mod agy_usage;
pub mod backfill;
pub mod opencode_go_usage;
pub mod opencode_usage;
pub mod claude_origin;
pub mod claude_oauth_usage;
pub mod collector;
pub mod console_link;
pub mod jarvis;
pub mod linefeed;
pub mod measure;
pub mod model;
pub mod monitor;
pub mod notify;
pub mod persistence;
pub(crate) mod platform_paths;
pub(crate) mod sweep;
pub(crate) mod voice;
pub mod pi_live;
pub mod pty_wait;
pub mod pi_session;
pub mod pi_watcher;
pub mod pi_transcript;
mod saved_session;
pub mod store;
pub mod tailer;
pub mod terminal;
pub mod timeutil;
pub mod version;
pub mod transcript;
mod setup;
mod tui;
pub mod usage;
pub mod verify;
mod web_research;

// Preserve the existing entry point for callers sharing the live event path.
pub use observer::event_sink;

/// Radar session ids linked to hosted terminals (running or exited).
pub fn linked_session_ids(list: &[terminal::protocol::SessionInfo]) -> Vec<String> {
    list.iter().filter_map(|s| s.linked_session_id.clone()).filter(|id| !id.is_empty()).collect()
}

/// The hosted terminal linked to a Radar session id: a running one first, else the latest started.
pub fn hosted_id_for(list: &[terminal::protocol::SessionInfo], session_id: &str) -> Option<String> {
    if session_id.is_empty() {
        return None;
    }
    let linked = list.iter().filter(|s| s.linked_session_id.as_deref() == Some(session_id));
    linked
        .max_by_key(|s| (s.alive, s.started_ms))
        .map(|s| s.id.clone())
}

/// First argument that makes the executable run the headless observer instead of its normal entry.
pub const OBSERVER_FLAG: &str = "--observer";

/// Helper mode that stops the observer of a data root: `--observer-stop [--data-root <absolute path>]`.
pub const OBSERVER_STOP_FLAG: &str = "--observer-stop";

/// Helper mode of the guided setup: `--setup` runs it on the console and goes on to the TUI when the user asks.
pub const SETUP_FLAG: &str = "--setup";

/// Helper mode of the Antigravity quota reading: `--agy-quota [status|install|uninstall|refresh]`.
pub const AGY_QUOTA_FLAG: &str = "--agy-quota";

/// Entry of the headless observer (`aether-observer` binary and `aether-tui --observer`); returns its process exit code.
pub fn run_observer(args: &[std::ffi::OsString]) -> i32 {
    if matches!(args, [flag] if flag == aether::workbench::night::daemon::FLAG) {
        return tui::night_worker(args.len());
    }
    if let Some(code) = aether::agent_integration::worker::dispatch(args) { return code; }
    if let Some(code) = aether::orders::checks::dispatch(args).or_else(|| aether::orders::worker::dispatch(args)) { return code; }
    observer::cli::main(args)
}

/// Helper-mode dispatch of `aether-tui`, which is copied and respawned as the observer and the terminal host.
/// `args` is the full argv (program name first). If argv[1] selects a helper, including
/// `--cli <provider> --root <folder>`, pass the remaining arguments through unconverted and
/// return its exit code. Otherwise return `None` to run the normal entry. Call before starting the UI or watchers.
pub fn dispatch_helper(args: &[std::ffi::OsString]) -> Option<i32> {
    let first = args.get(1)?;
    if first == aether::native_cli::FLAG {
        return Some(aether::native_cli::main(&args[2..]));
    }
    if first == "--aether-cloud-terminal" {
        return Some(aether::compute::attach::main(&args[2..]));
    }
    if first == aether::workbench::night::daemon::FLAG {
        return Some(tui::night_worker(args.len() - 1));
    }
    if let Some(code) = aether::agent_integration::worker::dispatch(&args[1..]) { return Some(code); }
    if let Some(code) = aether::orders::checks::dispatch(&args[1..]).or_else(|| aether::orders::worker::dispatch(&args[1..])) { return Some(code); }
    #[cfg(windows)]
    if first == "--computer-worker" {
        return Some(if args.len() == 2 { aether::computer::entry() } else { 2 });
    }
    // The eyes and hands of a desktop session, and the MCP server through which other agents reach the open one.
    #[cfg(windows)]
    if first == aether::pilot::WORKER_FLAG {
        return Some(if args.len() == 2 { aether::pilot::worker_entry() } else { 2 });
    }
    #[cfg(windows)]
    if first == aether::pilot::shim::FLAG {
        return Some(if args.len() == 2 { aether::pilot::shim::main() } else { 2 });
    }
    // The terminal host is the same executable; it must never reach the terminal UI or watchers.
    if first == terminal::HOST_FLAG {
        return Some(terminal::host::main());
    }
    // So is the stop helper. Checked before `--observer`: it is a different flag, not a prefix match.
    if first == OBSERVER_STOP_FLAG {
        return Some(tui::observer_stop(&args[2..]));
    }
    // The guided setup: reads and writes only what the user confirms, then may continue into the terminal UI.
    if first == SETUP_FLAG {
        return Some(tui::setup(&args[2..]));
    }
    // The Antigravity quota reading: its status, and the opt-in install of the status line hook.
    if first == AGY_QUOTA_FLAG {
        return Some(tui::agy_quota(&args[2..]));
    }
    // Spike: AETHER's read-only tools as a stdio MCP server (`--mcp-serve --root <folder>`).
    #[cfg(windows)]
    if first == aether::mcp_serve::FLAG {
        return Some(aether::mcp_serve::main(&args[2..]));
    }
    // The file picker of «+ Adjuntar», apart from the terminal UI: prints the images chosen.
    #[cfg(windows)]
    if first == tui::attachments::dialog::FLAG {
        return Some(tui::attachments::dialog::main());
    }
    // The MCP bridge of a native-tools turn: relays the CLI's stdio to the engine (`--mcp-bridge --pipe <name> --token-file <private-path>`).
    if first == aether::mcp_bridge::FLAG {
        return Some(aether::mcp_bridge::main(&args[2..]));
    }
    // So is the headless observer: `--observer --data-root <root>`.
    if first == OBSERVER_FLAG {
        return Some(run_observer(&args[2..]));
    }
    None
}

/// Entry of the standalone terminal client (`aether-tui` binary); returns its process exit code.
pub fn run_tui() -> i32 {
    tui::run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use observer::runtime::NativeWorkers;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn native_owner_stops_and_joins_retained_handles() {
        let sink: collector::Sink = Arc::new(|_| panic!("no synthetic activity"));
        let capture = Arc::new(AtomicBool::new(false));
        let agy = agy_watcher::AgyWatcher::new(sink.clone(), capture.clone(), vec![]);
        let opencode = opencode_watcher::OpenCodeWatcher::new(sink.clone(), capture.clone());
        let codex = codex_watcher::CodexWatcher::new(sink, capture, vec![]);
        opencode.stop(); // No real CLI invocation in this lifecycle check.
        let handles = vec![agy.spawn(), opencode.spawn(), codex.spawn()];
        let mut owner = NativeWorkers { agy, opencode, codex, feed: None, handles, oauth: None, codex_usage: None, ticker: None };
        owner.stop();
        std::thread::spawn(move || { owner.join(); assert!(owner.handles.is_empty()); }).join().unwrap();
    }

    fn hosted(id: &str, linked: Option<&str>, started_ms: u64, alive: bool) -> terminal::protocol::SessionInfo {
        terminal::protocol::SessionInfo {
            id: id.into(), program: "gentle-shell".into(), title: id.into(), cwd: "C:\\work".into(),
            linked_session_id: linked.map(str::to_string), started_ms, alive, exit_code: if alive { None } else { Some(0) }, idle_ms: None, agents: Vec::new(),
        }
    }

    #[test]
    fn hosted_id_prefers_a_running_session_then_the_latest_exited_one() {
        let list = vec![
            hosted("old", Some("s1"), 10, false),
            hosted("live", Some("s1"), 5, true),
            hosted("newer-exit", Some("s1"), 20, false),
            hosted("other", Some("s2"), 30, false),
            hosted("unlinked", None, 40, true),
        ];
        assert_eq!(hosted_id_for(&list, "s1").as_deref(), Some("live"));
        assert_eq!(hosted_id_for(&list[..1], "s1").as_deref(), Some("old"));
        let exited = vec![hosted("a", Some("s1"), 10, false), hosted("b", Some("s1"), 20, false)];
        assert_eq!(hosted_id_for(&exited, "s1").as_deref(), Some("b"));
        assert_eq!(hosted_id_for(&list, "s2").as_deref(), Some("other"));
        assert_eq!(hosted_id_for(&list, "nope"), None);
        assert_eq!(hosted_id_for(&list, ""), None, "an empty id never matches an unlinked session");
    }

    #[test]
    fn linked_ids_skip_unlinked_sessions() {
        let list = vec![hosted("a", Some("s1"), 1, true), hosted("b", None, 2, true), hosted("c", Some(""), 3, false), hosted("d", Some("s2"), 4, false)];
        assert_eq!(linked_session_ids(&list), vec!["s1".to_string(), "s2".to_string()]);
    }
}

/// Run the isolated interactive target used by supervised local tests.
pub fn run_live_test_target() -> i32 { tui::run_live_test_target() }
