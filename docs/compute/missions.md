# Mission launch and recovery

An approved mission is reserved under a fresh id before AETHER asks the terminal host to start its agent. A collision refuses launch; the legacy idempotent brief-save API still keeps its first row. If the reservation write fails, launch stops. A terminal launch failure leaves a visible intent without a terminal id or start time; it is not reported as running and is never relaunched automatically because a crash after reservation is indistinguishable. A missing store blocks launch too.

After spawn succeeds, the launch checkpoint records the terminal id but leaves `host_started_at` empty. The watcher fills it only after observing the PTY session; this is distinct from the mission's creation timestamp, which remains attached to the brief and every later stage checkpoint.

Pipeline recovery ownership is an OS file lock held by one `Memory` handle for that handle's lifetime. A second window cannot pause a live owner's pipeline or claim its pending steps; when the owner handle closes, a later opener may recover. Pipeline steps are claimed in the shared SQLite store with the normal readiness checks and a compare-and-swap, so one owner moves a ready pending step to running with its mission id. A running step whose owning mission is not known to a process is ambiguous; that process leaves it alone rather than retrying the launch.
