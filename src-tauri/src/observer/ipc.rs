//! The one local-IPC interface the observer's server (`server`), its mirror (`mirror::transport`) and the stop command
//! (`control`) consume: an endpoint the observer listens on, the stream of one connection, and the default deadline.
//!
//! Windows delegates to the private named pipe (`windows_pipe`) and Unix to the private Unix domain socket
//! (`unix_socket`); the protocol above them (`protocol`, `api`) is the same bytes on both. Both streams give the same
//! error kinds to their callers: `TimedOut` for a deadline, `NotFound` for no observer, `PermissionDenied` for a peer
//! or a location that fails the security checks, `InvalidInput` for a bad label, and EOF as `Ok(0)`.
use super::ownership::Guard;
use std::io;

#[cfg(unix)]
pub(crate) use super::unix_socket::{LocalSocketEndpoint as LocalIpcEndpoint, SocketStream as IpcStream, DEFAULT_TIMEOUT};
#[cfg(windows)]
pub(crate) use super::windows_pipe::{LocalPipeEndpoint as LocalIpcEndpoint, PipeStream as IpcStream, DEFAULT_TIMEOUT};

/// The endpoint of `label`, never two per label. `owner` is the ownership guard of the process that serves the data
/// root: on Unix it alone lets the endpoint replace a socket file a dead observer left behind (a pipe has no such
/// leftover, so Windows ignores it).
pub(crate) fn bind(label: &str, owner: Option<&Guard>) -> io::Result<LocalIpcEndpoint> {
    #[cfg(unix)]
    return match owner {
        Some(owner) => LocalIpcEndpoint::create_reclaiming(label, owner),
        None => LocalIpcEndpoint::create(label),
    };
    #[cfg(windows)]
    {
        let _ = owner;
        LocalIpcEndpoint::create(label)
    }
}

/// True when an error of this kind during the hello means the peer closed the connection. A pipe the server closed is
/// still writable (its endpoint keeps the instance), so the client's hello goes through and the following read finds
/// the end of the stream; a socket closed by the server refuses the hello write itself. Callers read both as "the peer
/// vanished during the hello" (`Rejected`), as the pipe does, never as a mid-exchange failure (`Broken`).
pub(crate) fn peer_closed(kind: std::io::ErrorKind) -> bool {
    cfg!(unix) && matches!(kind, std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset)
}
