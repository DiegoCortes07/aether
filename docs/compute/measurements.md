# Local Compute measurements

Existing deliberate quick/full verification and build launches can append one bounded, non-secret row per completed step to `compute/runs.db`. Recording is best-effort: a database error never changes the result of the verification or build.

## Recorded fields

| Field | Meaning |
|---|---|
| `kind`, `status`, `exit_code` | Selected verify/build level and the existing step result |
| `observed_at_ms`, `duration_ms` | Local observation time and elapsed step duration |
| `peak_memory_bytes` | `NULL` until a trustworthy child-process-tree measurement exists |
| `memory_state`, `memory_reason` | Explicit `unknown` / `process_tree_not_sampled`; never infer zero |

The table is created on demand without changing the database schema version. A daily database snapshot follows the existing seven-copy retention policy. The record omits command text, paths, environment, output tails, and failed-test names. It never launches a monitor or process and does not claim that the Aether runner's RSS is the maximum memory of a build's child tree.

## Scope

Only already-existing product verification/build paths call the best-effort recorder. This session did not execute a build or verification. Cloud results and any later worker-provided resource claims are separate evidence and are not written as local measurements.
