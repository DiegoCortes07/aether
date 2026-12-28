# Validating Compute artifacts

`aether::compute::evidence::validate_artifact` checks one downloaded GitHub Actions artifact offline. It binds the ZIP to the trusted run identity and GitHub API digest, checks the receipt and each flat output against its declared SHA-256, and returns test/build/smoke outcomes separately. `aether::compute::download::download` is a bounded raw ZIP transport for a caller that already obtained consent and selected the exact repository, artifact and identity. It does not select an account or project, grant consent, execute binaries, infer a pass from missing files, or authorize publication.

## Caller contract

1. Resolve the expected run, attempt, spec, commit, control workflow SHA, platform and provider run identity from the previously approved request and GitHub API response. The downloader accepts an exact `owner/repo` slug; caller-side allowlisting and consent remain mandatory.
2. Pass the archive path and the API digest as `sha256:<64 lowercase hex>`; an archive without that digest is not accepted.
3. If outputs should be retained, choose a new destination below a trusted parent. The validator refuses an existing destination, creates the directory privately on Unix, and writes only verified flat output files there. Do not pass a user-selected path directly.
4. Display the returned suite, build, dependency and per-file smoke states independently. `format_only`, `not_run`, `not_available`, missing outputs and failures are not passes. Per-file `tested_on` is null unless the exact file passed its runtime probe, in which case it contains `windows-x64` or `linux-x64`. Failed test names preserve null-versus-reported-list, are bounded and have control characters removed. Only bounded scalar `versions` and `step_times_ms` metrics are retained; unknown fields and raw logs are omitted. On Linux, the receiver also requires a canonical `versions.glibc_max` at or below 2.35 before reporting the pair as passed. Missing, malformed or newer values do not block recovery, but cannot qualify the build. This maximum describes the retained binaries, not the toolchain: it never changes which test runs share an environment. A truncated or redacted list cannot establish a baseline; a disk-full or memory failure is infrastructure, not an instruction to fix code.

## Limits and accepted files

The outer ZIP is limited to 100 MiB, expanded content to 100 MiB, receipt JSON to 2 MiB and the archive to six entries: one `receipt.json` plus at most five platform-specific executables. Outputs must be the exact names declared for `windows-x64` or `linux-x64`; paths, links, duplicate/case-colliding entries, Windows-unsafe names and unlisted files are rejected. ZIP entries are hashed while streamed; untrusted binaries are not loaded into memory as a whole and are never executed.

The receipt’s run, attempt, spec SHA, commit, checked commit, control SHA, platform and provider run identity must exactly match the caller’s trusted identity. The GitHub API archive digest, receipt manifest, ZIP content and each smoke-test file digest are separate checks. The downloader caps raw stdout at 100 MiB, uses a 120-second timeout, suppresses stderr and prompts, and removes its own private temporary archive after validation. It never extracts through ZIP path names or runs accepted binaries.

## Download preflight

Before creating the ZIP temporary file or invoking `gh`, the downloader requires an existing private Compute root and, when retaining files, a fresh destination exactly one level below that root. It samples free space for the 100 MiB archive, up to 100 MiB of extracted outputs, and a 512 MiB reserve. Unknown or insufficient free space stops the ZIP request locally. The Actions coordinator may already have read metadata and checked the account; it reports which platform needs space, without changing the destination or losing the other platform’s receipt.

If reading or writing the bounded response fails, the owned `gh` process tree is terminated before the stream workers are joined. Cleanup checks that a temporary archive still identifies the file opened by the downloader. A substituted path is left untouched; existing outputs are never overwritten.
