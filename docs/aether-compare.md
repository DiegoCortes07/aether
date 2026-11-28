# Comparing answers with and without Aether

`scripts/aether-compare.mjs` compares answers that were already captured from two sessions asking the same questions
with the same model: one with Aether and one without. It only reads files and computes metrics. It launches no agent,
calls no provider and reads no tool folder of its own: you pass it the files to read.

```sh
node scripts/aether-compare.mjs with-aether.jsonl without-aether.jsonl        # text report
node scripts/aether-compare.mjs answers.json --json                           # the same, as JSON
```

Exit code `0` when the files were read (even if some records were not compared), `2` without files or when a file
cannot be read. Its tests: `node --test scripts/aether-compare.test.mjs` (also part of `npm test` and
`node scripts/verify.mjs quick`).

## Input

JSON Lines (one record per line) or a JSON array of records, in one or several files. One record is one answer:

| Field | Required | Meaning |
| --- | --- | --- |
| `question` | yes | The question asked. Pairing ignores case and runs of whitespace. |
| `model` | yes | The model that answered. Answers of different models are never paired. |
| `condition` | yes | `"aether"` (session with Aether) or `"baseline"` (session without it). |
| `answer` | yes | The answer text, as captured. |
| `durationMs` | no | How long the answer took, in milliseconds. |
| `startedAt`, `endedAt` | no | When the question was sent and the answer finished (ISO 8601); used when `durationMs` is absent. |
| `source` | no | Where the answer came from (session id, transcript path); only echoed in the report. |
| `expected` | no | Points a good answer mentions (strings). Used for coverage. |
| `score` | no | A quality score you gave the answer by hand (any number). |

```json
{"question": "What did the agent in mission 12 change?", "model": "claude-opus-5-5", "condition": "aether",
 "answer": "It edited src/main.rs ...", "durationMs": 4200, "source": "session 3f2a", "expected": ["main.rs", "tests"]}
```

## Pairing

Records are grouped by `model` plus `question`. A group with exactly one `aether` and one `baseline` answer is a pair.
A group with a condition missing, or with the same condition more than once, is not compared and is listed under
"Not compared" with where its records came from (`file:line` for JSON Lines, `file[index]` for arrays). So are records
that are not valid JSON or lack a required field.

## Metrics

Per answer:

- **Time**: `durationMs`, else `endedAt - startedAt`. The harness does not time anything itself: the time is what the
  capture recorded, wall clock from question to finished answer. Missing, negative or unreadable values are reported as
  `not measured`, never as zero.
- **Detail**: words, non-empty lines, list items, Markdown headings, fenced code blocks, inline code spans outside code
  blocks, and distinct file references (paths with a separator and extension, or names with a known source extension).
- **Coverage** (quality): the share of `expected` points the answer mentions (case-insensitive substring), with the
  missing ones. The expected points of both records of a pair are merged and applied to both answers. Without expected
  points coverage is `not evaluated`.
- **Score** (quality): the manual `score`, when given.

Per pair, the difference aether minus baseline for time, words, file references, coverage and score.

Summary: for each metric, over the pairs where both answers have a value, the mean and median of each condition and how
many pairs each condition wins (lower time wins; more words, file references, coverage and score win) or ties.

Detail is a measure of how much an answer says, not of whether it is right: a longer answer is not a better one.
Quality is only what coverage and the manual score measure.
