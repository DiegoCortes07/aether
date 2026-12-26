# Choose what runs off the developer PC

A project can ship a [cloud profile](../.aether/cloud.json) without activating it.
It is separate from the strict, local [worktree recipe](../.aether/project.json):
a checkout, an agent branch and a chat suggestion cannot opt your machine in.
Review the file before confirming activation. Leave credentials out of both files.

## Ask an agent to draft it

After creating a project, or when inspecting a saved project card without the file, Aether offers to have an agent prepare it. Asking to activate a project with no profile opens the same offer. Reply **sí** to see the launch proposal or **no** to leave the project alone. To ask again later, say “Que un agente prepare `.aether/cloud.json` para este proyecto”.

1. Choose the agent if prompted and **confirm the launch in writing**. Even automatic project creation and agent autonomy do not grant this approval. Declining starts nothing.
2. In Git the agent works on its own branch from the current commit. A repository with no commits needs an initial commit first. In a saved folder outside Git the card warns that the agent will work directly in the folder. The assignment is to create only the missing file, using local manifests and asking you about unknown commands, branches or repository details. No build, test, credentials or publication is part of the task.
3. Inspect the draft and its recipes. For Git, bring the reviewed file into the primary checkout through the normal authorized delivery process. Aether will not start a draft over an existing, malformed or linked profile. A launch guard is not a sandbox for an independent agent.
4. Once the Git project, origin and hosted workflow are ready, explicitly ask to enable Cloud. Confirming activation is separate from creating the file.

## Profile fields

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
