//! T8e: the whole terminal client end to end, in process (Windows only, like the observer it joins).
//! A real `observer::server::serve` on a temporary root's pipe label feeds a real `Session` (fake launcher answering
//! `AlreadyRunning`), and the screen is drawn from the session's own `hud`/`mirror` through the board, as the loop does.

#[cfg(test)]
mod tests;
