# Local Compute measurements

Existing deliberate quick/full verification and build launches can append one bounded, non-secret row per completed step to `compute/runs.db`. Recording is best-effort: a database error never changes the result of the verification or build.

## Recorded fields

| Field | Meaning |
|---|---|
| `kind`, `status`, `exit_code` | Selected verify/build level and the existing step result |
| `observed_at_ms`, `duration_ms` | Local observation time and elapsed step duration |
| `peak_memory_bytes` | Peak bytes for the command process and descendants when the host can account for the complete process tree; otherwise `NULL` |
| `memory_state`, `memory_reason` | `measured`, `unknown`, or `unsupported`, with a non-empty reason when no value is recorded; never infer zero |

On Windows, the already-requested command is launched suspended into a private Job Object, then resumed; the Job Object's `PeakJobMemoryUsed` supplies the peak. If job creation/accounting or process assignment is unavailable, the run is explicitly `unknown`. On platforms without a safe process-tree collector (currently Linux), it is `unsupported`; runner RSS and zero are never substitutes. Closing the private job cleans up any remaining descendants when a timed-out step ends.

The table is created on demand without changing the database schema version. Existing rows are preserved when its constraint is widened to admit `measured` and `unsupported`. A daily database snapshot follows the existing seven-copy retention policy. The record omits command text, paths, environment, output tails, and failed-test names. It never starts a separate monitor or process: collection is opt-in at existing deliberate verification/build call sites only.

## Scope

Only already-existing product verification/build paths call the best-effort recorder. This session did not execute a build or verification. Cloud results and any later worker-provided resource claims are separate evidence and are not written as local measurements.
