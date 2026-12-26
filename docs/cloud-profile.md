# Choose what runs off the developer PC

A project can ship a [cloud profile](../.aether/cloud.json) without activating it.
It is separate from the strict, local [worktree recipe](../.aether/project.json):
a checkout, an agent branch and a chat suggestion cannot opt your machine in.
Review the file before confirming activation. Leave credentials out of both files.

| Field | Meaning |
| --- | --- |
| `provider`, `repository` | `github-actions`, then the GitHub `owner/repo` matching the push destination of `origin`. |
| `control`, `target`, `main` | Trusted default branch holding the workflow; existing integration branch, case preserved; literal `manual`. Do not use the default branch, main, master or the temporary namespace as a target. |
| `localPolicy` | `git-only` blocks local integration, builds and checks by default. A [one-time explicit request](cloud-local-policy.md) plus written confirmation can allow one local build or check, never integration. `standard` keeps the existing project behavior. |
| `fixer`, `reviewer`, `retries` | Distinct display names for external briefs (not identities or API grants); 0–10 correction attempts after the initial run. |
| `platforms` | 1–12 distinct IDs (lowercase letters, digits, hyphens). Use GitHub-hosted Ubuntu, Windows or macOS labels. Each platform has optional `setup`, required nonempty `test` and `build` lists of argument vectors. Optional `artifacts` are explicit relative file paths, not globs. |

For example, a JVM service can use this platform instead of the pilot's Rust and Node commands:

```json
{
  "id": "jvm",
  "runner": "ubuntu-latest",
  "test": [["./gradlew", "test"]],
  "build": [["./gradlew", "assemble"]],
  "artifacts": ["build/libs/service.jar"]
}
```

Choose commands and toolchain setup in the trusted profile, not in workflow inputs.
These commands run code from the candidate on a disposable runner: never add
signing, deployment, publishing or login steps. Only the control revision's
recipe is authoritative. See [the provider assessment](cloud-integration-research.md).
