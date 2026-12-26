# Aether Cloud runner

The checked-in `.aether/cloud.json` is a recipe, not permission to publish or integrate. This manual-only GitHub Actions workflow merges exact published commits into `aether-cloud/<batch>` and checks that immutable candidate on the configured platforms. It never updates `develop`, `main`, or another target branch.

## Dispatch

Enable repository Actions and protect the profile's `control` default branch. A maintainer dispatches **Aether Cloud** from that branch with:

| Input | Value |
| --- | --- |
| `batch` | New 32-character lowercase hexadecimal batch id |
| `attempt` | Dispatch index within the batch, starting at 0; separate from the retry budget and GitHub run number |
| `control` | Full lowercase SHA of the selected control revision; must equal the workflow's `github.sha` |
| `base` | Current full lowercase SHA of the configured target branch |
| `sources` | JSON array of 1–10 `{ "branch": "...", "sha": "..." }` entries, each at its currently published tip |
| `revision` | Empty for a new batch; otherwise the current full lowercase SHA at `aether-cloud/<batch>` |

The workflow rejects non-dispatch events, an unprotected or non-default control ref, another repository, stale target/source tips, protected source branches, duplicate sources, malformed input, and a revision that is not the current batch ref tip. Branch names and commands are passed as data/argument vectors, never interpolated into shell command text.

The equivalent GitHub CLI dispatch (replace every placeholder; use a new attempt index for each dispatch of a batch) is:

```sh
gh workflow run aether-cloud.yml --ref main \
  -f batch=0123456789abcdef0123456789abcdef \
  -f attempt=0 \
  -f control='<full-control-sha>' \
  -f base='<current-develop-sha>' \
  -f sources='[{"branch":"feature/example","sha":"<full-source-sha>"}]' \
  -f revision=
```

## What runs

Only the runner itself needs Node 24. The trusted profile selects project tools;
the Aether pilot selects stable Rust through the hosted image's rustup. Child
commands get the runner's temporary directory and not its workflow command files
or login tokens. Console workflow commands are suspended during each invocation.
This limits accidental interference, **not** a sandbox against hostile code on the
same VM. Use disposable hosted runners, no secrets, no deployment environments,
and review untrusted changes before authorizing the run. Artifact files must be
regular, nonempty files, with relative slash-separated paths.

`Prepare` checks out only the trusted control SHA, validates its profile and dispatch, fetches exact refs, and composes commits with `git merge-tree --write-tree` and `git commit-tree`. It uses a short-lived write token only to make a non-force push to `aether-cloud/<batch>`. It does not check out or run candidate code. The matrix jobs are read-only, fail independently, and check the pushed candidate SHA. The configured setup, `test`, and `build` argv run in the candidate directory; `Test` and `Build` are separate visible steps. Configured artifact paths must exist and are uploaded as `aether-<platform-id>-<candidate-sha>`.

Platform setup/build commands come from the profile at the trusted control SHA, while candidate contents are untrusted. Matrix jobs have only read permission, do not persist checkout credentials, and clear token environment variables before running configured commands. Do not put credentials or secrets in the profile. Configure any additional required toolchain explicitly in trusted runner setup; the workflow supplies Node.js 24 and Rust tooling for this project.

## Conflicts and reconciliation

A merge conflict is a failed run, not a green candidate. Prepare attempts to preserve the partial head on the temporary batch ref and prints Git's conflict details. A maintainer can resolve the conflict on that candidate, commit the resolution with the exact source commits represented as parents, then dispatch again using the current target SHA, exact current source tips, a new unique `attempt`, and the temporary branch's exact tip as `revision`. The runner starts at the supplied revision, then merges only missing ancestors: the current target first, then each exact source in order. A completed conflict resolution is not replayed. Pushes are non-force, so races fail closed and require refreshing the batch state.

Retries are an orchestration policy for the external fixer, not automatic retries by this workflow. Keep attempts within the profile's `retries` limit outside the runner; exhausted attempts require a human decision. Candidate checks and downloadable artifacts are evidence for review, not authorization to promote anything. Promotion to a target branch remains a separate explicitly authorized operation.

External runner tests (Node 24): `node --test .github/aether-cloud/runner.test.mjs`. These tests use fixtures and do not dispatch a workflow.

## Trust and recovery

Only workflow dispatch from the protected default control revision is accepted. The profile, workflow, and runner scripts are loaded from that exact control SHA; they are not taken from a submitted source branch. Review profile changes before protecting/dispatching them: its configured argv will execute on hosted runners against candidate contents. If target or source tips move, start again with their current exact SHAs. If a temporary-ref push races or is rejected, read its current tip and reconcile explicitly; never force-push or reuse a stale revision. Logs and artifacts belong to a GitHub Actions run and remain subject to repository retention settings.
