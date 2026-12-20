//! Per-window access. A model never supplies a window handle or enables a lease.
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

mod policy;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod uia;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod worker;
pub(crate) use policy::{Indicator, STOP_KEY};
pub(super) use policy::{scoped, tools, Access, Operation, State};

#[cfg(windows)]
pub(crate) use worker::entry;

const STOPPED: &str = "Computer Use stopped or expired. Reauthorize the window manually.";
#[cfg(not(windows))]
const UNAVAILABLE: &str = "Computer Use requires an interactive Windows 11 desktop.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Target {
    hwnd: isize,
    pid: u32,
    path: String,
    title: String,
    class: String,
    created: u64,
    owner: u32,
}

// No Debug: a value is never a log field, even for failed requests.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Invoke { id: String },
    SetValue { id: String, value: String },
    Toggle { id: String },
    Select { id: String },
    Scroll { id: String, down: bool },
    Click { x: i32, y: i32 },
}

#[derive(Serialize, Deserialize)]
enum Request {
    Identify(isize),
    Observe(Target, bool),
    Act(Target, Action),
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    text: String,
    sensitive: bool,
    ids: Vec<String>,
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Window(Target),
    Observed(Snapshot),
    Applied,
}

// The private child pipe carries a bounded header followed by raw bytes, never a
// path or an attachment. No worker stderr or raw JSON is used in error messages.
type Response = Result<(Reply, Vec<u8>), String>;

fn run(request: Request, stop: &AtomicBool, until: Instant) -> Response {
    if stop.load(Ordering::SeqCst) || Instant::now() >= until {
        return Err(STOPPED.into());
    }
    #[cfg(windows)]
    {
        worker::exchange(
            request,
            stop,
            until.min(Instant::now() + Duration::from_secs(2)),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = request;
        Err(UNAVAILABLE.into())
    }
}
