# Opt-in focused verification

Focused selection is an optional optimization, not a replacement for a project's normal verification policy. Without a valid `.aether/test-map.json`, on any unclassified change, or whenever its evidence is incomplete, run the ordinary project verification instead.

## Quick path

1. Add a reviewed `.aether/test-map.json` that maps project files to direct dependencies and affected tests.
2. Ask `selectTests(root, base)` for an impact set. A `null` result means use the normal fallback; `[]` means no mapped files changed.
3. If a command has a strong deterministic/pure contract, explicitly list it under `reusableCommands`. Call `runFocused` with the exact declared command and args; otherwise call the normal command without reuse.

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
  }
}
```
