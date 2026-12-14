# Opt-in focused verification

Focused selection is an optional optimization, not a replacement for a project's normal verification policy. Without a valid `.aether/test-map.json`, on any unclassified change, or whenever its evidence is incomplete, run the ordinary project verification instead. `runFocused` can reuse only a successful command that the project explicitly declares pure and deterministic; the caller still owns executing the approved command and every required full/build/final check.

## Quick path

1. Add a reviewed `.aether/test-map.json` that maps project files to direct dependencies and affected tests.
2. Ask `selectTests(root, base)` for an impact set. A `null` result means use the normal fallback; `[]` means no mapped files changed.
3. If a command has a strong deterministic/pure contract, explicitly list it under `reusableCommands`. Call `runFocused` with the exact declared command and args; otherwise call the normal command without reuse.
4. Keep full verification at the normal closure/integration boundary. Focused results never satisfy it.

```js
import { selectTests, runFocused } from './scripts/focused-verification.mjs';

const tests = await selectTests(projectRoot, baseRef);
if (tests === null) return runNormalVerification();
if (tests.length === 0) return { status: 0, reused: false };
return runFocused({
  root: projectRoot,
  command: absoluteApprovedExecutable,
  args: [...approvedArgs, ...tests],
  env: approvedEnvironmentOverrides,
  cacheDir: privateCacheOutsideProject,
  execute: () => executeApprovedCommand(absoluteApprovedExecutable, [...approvedArgs, ...tests]),
});
```

The caller must ensure that the exact command/args passed to `runFocused` are also what its zero-argument `execute` callback runs. This helper does not launch processes, discover scripts, or choose a command. It does not inspect or run project-defined code during planning.

## Map schema (version 1)

All paths use project-relative `/` separators, are case-sensitive, and must not contain `.`/`..`, absolute paths, or backslashes. Every dependency and test path must also be a key under `files`; this makes missing graph edges explicit rather than guessed.

```json
{
  "version": 1,
  "files": {
    "src/app.js": {
      "dependencies": ["src/shared.js"],
      "tests": ["test/app.test.js"]
    },
    "src/shared.js": {
      "dependencies": [],
      "tests": ["test/shared.test.js"]
    },
    "test/app.test.js": {
      "dependencies": ["src/app.js"],
      "tests": []
    },
    "test/shared.test.js": {
      "dependencies": ["src/shared.js"],
      "tests": []
    }
  },
  "reusableCommands": [
    {
      "id": "app-unit-tests-v1",
      "command": "C:/tools/node.exe",
      "args": ["--test"],
      "appendTests": true,
      "inputs": ["src/app.js", "src/shared.js", "test/app.test.js", "test/shared.test.js"],
      "dependencies": ["src/shared.js"],
      "pure": true
    }
  ]
}
```

`dependencies` is the direct dependency graph used by test selection. A changed file propagates to files that depend on it, transitively, and collects their tests. Test paths are themselves graph nodes, so a changed test is selected. Selection is sorted and deduplicated.

`reusableCommands` is a separate opt-in: command must be a canonical absolute executable path, `args` must exactly match the invocation unless `appendTests: true` allows a unique suffix consisting only of paths listed as mapped tests, `inputs` must enumerate the command's intended project inputs, `dependencies` must enumerate its relevant map dependencies, and `pure: true` is an explicit maintainer assertion. Use a new `id` when semantics change. The ID is not a security boundary; changing command behavior, arguments, environment requirements, or the purity contract requires updating the declaration. These explicit lists do not limit the actual fingerprint: the entire project tree is hashed for safety.

## Safety and fallback behavior

| Evidence | Result |
|---|---|
| Missing/invalid map, unsafe path, unknown changed file, changed map, git failure, or unclassifiable rename | `selectTests` returns `null`; run normal verification. |
| Valid map and no changes against the requested base | `selectTests` returns `[]`. |
| Unsupported filesystem object, symlink, inaccessible project content, unsafe/unavailable cache, or missing executable proof | `runFocused` executes the supplied callback normally and returns `reused: false`. |
| Exact declared command and unchanged fingerprint after a successful run | A later identical call may return `{ status: 0, reused: true }`. |
| Failed command, invalid callback result, or changed project during execution | Do not cache; return the execution status (or `1` if execution failed). |

For reuse, the helper fingerprints every project file and directory (including paths, file/directory mode bits, hidden and ignored files), plus the absolute project scope, OS/architecture, canonical executable contents, exact args, the inherited environment with overrides (excluding only `AETHER_BUILD_SEMAPHORE_HELD`), and map declarations. The root `.git` entry is excluded; it is repository metadata, not a project input. Project symlinks and special filesystem entries fail closed. It snapshots the project before and after execution and only records success when the snapshots match.

Cache entries contain only a schema version, a SHA-256 digest, and success status—not raw commands, arguments, project paths, or environment values. Writes use an exclusive temporary file, restrictive file/directory modes, flush, and atomic rename. The caller must provide a private cache directory outside the project. On Windows, Node's mode bits cannot independently prove an existing directory's ACL; the caller remains responsible for supplying a private cache location.

## Limits

- The graph is opt-in metadata, not automatic language/build-system dependency discovery. Incomplete or stale maps can omit impacted tests; maintainers must review and update it with code/dependency changes.
- Reuse cannot prove semantic purity. Only declare commands whose outputs are deterministic and whose effects do not depend on external services, time, randomness, undeclared files, mutable process state, or side effects. When unsure, omit the declaration.
- The helper runs no project scripts itself, but its caller-provided callback can. Only pass an explicitly approved callback and maintain the same project/mission/permission boundary as any normal command.
- Hashing all project content can cost more than a small test. The cache may be less useful for large trees or when files change during a run; correctness takes precedence over reuse.
- This module is intentionally not a full/build/final verification mechanism and does not cancel jobs, coordinate queues, or prove integration coverage.
