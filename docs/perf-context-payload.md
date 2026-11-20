# Aether chat: retain recent evidence without resending oversized output

Aether now puts reusable history before changing machine state, and caps tool output without shortening the current request. In the offline oversized-output fixture, the DeepSeek JSON body fell from **98,827 to 66,419 bytes (32.8%)**. The initial-turn body was unchanged. These are fixture sizes, not a production average, cache hit, or latency prediction.

## Reproduce offline

From the worktree, run `(cd src-tauri && cargo run --locked --example context_payload)`. The example calls the public `aether::build_prompt` and DeepSeek's pure `request_body` helper, then measures compact UTF-8 JSON (`Value::to_string()`). It does not start Aether, look up credentials, or call a provider. For a baseline, copy the same example into an exported tree, not into a working branch:

```bash
# Run from the repository root, with the same Rust toolchain and cached dependencies.
baseline=$(mktemp -d)
git archive b3b3fde | tar -x -C "$baseline"
mkdir -p "$baseline/src-tauri/examples"
cp src-tauri/examples/context_payload.rs "$baseline/src-tauri/examples/"
(cd "$baseline/src-tauri" && cargo run --locked --example context_payload)
```

| Synthetic request | Prompt bytes before → after | DeepSeek JSON bytes before → after | Prompt characters before → after | Estimated input proxy (chars/4) before → after |
|---|---:|---:|---:|---:|
| Turn 1, initial | 27,866 → 27,866 | 28,809 → 28,809 | 27,765 → 27,765 | 6,941.25 → 6,941.25 |
| Turn 10, initial | 28,987 → 28,606 | 29,948 → 29,561 | 28,868 → 28,493 | 7,217.00 → 7,123.25 |
| Turn 10, after tool | 96,264 → 64,605 | 98,827 → 66,419 | 94,541 → 63,634 | 23,635.25 → 15,908.50 |

| Request pair | Common prompt prefix bytes before → after | Common JSON prefix bytes before → after |
|---|---:|---:|
| Turn 1 initial vs. turn 10 initial | 27,664 → 27,655 | 28,466 → 28,457 |
| Turn 10 initial vs. turn 10 after tool | 28,940 → 28,559 | 29,769 → 29,382 |

The prefix is shorter in these pairs: turn 1 has no history, and turn 10's two requests now share fewer history entries. The ordering helps when requests **do** share retained history but their world differs; a unit test covers that case. A shift in the sliding window can still end reuse immediately after the rules. JSON prefix bytes are a serialization measurement, not a provider cache key or token count. The original local debug run averaged 8.748 ms before and 7.601 ms after for assembling and serializing all three requests (32 batches, wall time for local CPU work only). A fresh exported-tree comparison measured 8.737 ms before and 8.794 ms after: there is no established CPU speedup. No network, inference, TTFT, or bill was measured.

The fixture deliberately passes 18 previous entries and a 67 KB synthetic log directly to the public builder. The live path already fetched only 12 entries and dropped old results to fit the selected engine. It now also caps each result before bundling. The fixture isolates the builder's safeguards; its oversized baseline is not a claim about what the live path sent.

## What goes where

| Layer | Placement and policy |
|---|---|
| Static | Inference marker, then byte-identical `RULES`, including the textual tool catalog in fixed order. No padding, native tool definitions, or provider cache fields. |
| Reusable when unchanged | Newest 12 history **entries**, in chronological order. Prior user text retains its 2,000-character limit; other text retains its 800-character limit. Role labels are sanitized and limited to 32 characters. Storage is unchanged. |
| Volatile | The world follows history intact: snapshot, settings, roots, selected session, current project selection, and evidence. Recency, IDs, timestamps, and permission/scope observations remain available. Tools follow world, then the existing 2,000-character current user limit and the last-step instruction when applicable. |

`think` and `world_with` in `src-tauri/src/aether.rs` render one world string before the steps. Roots and settings are typed inputs to `world_text`, but the resulting world also includes live state, and `ProjectState::context` selects material using the current request and events. The public builder only sees an opaque string. It does not parse that string to promote workspace text into the prefix. If a separate semi-dynamic layer is needed later, extract only verified stable roots and policy from typed inputs before rendering; preserve their scope and invalidate that prefix when the values change. Do not move inferred project selection, permission state, or timestamps there.

### Output limits

- Live envelopes: **12,000 UTF-8 bytes each** after escaping. The live loop drops the oldest whole envelopes first to honor the **36,000-byte** aggregate and the existing engine input limit; omitted envelopes retain the existing notice.
- Public tool-result block: **36,000 UTF-8 bytes** including the marker and escaping, excluding delimiters. When exceeded, the clip retains roughly one-quarter head (tool identity and setup) and three-quarters tail (latest evidence), aligned to UTF-8 boundaries, with `[tool output truncated: middle omitted]` between them. LF and tabs remain; other control characters are removed. This is clipping, not a semantic summary or structured JSON page rewrite.
- There is no new global clipping rule for world scope, the user, or instructions. The existing engine limit still applies and can reject an oversized prompt even with no tool results. No persisted history is removed and no summary call is made.

## Cache controls and review

The common-prefix change applies to Aether chat's shared prompt, not to separate Assistant commands or provider request formats. [DeepSeek's prefix cache](https://api-docs.deepseek.com/guides/kv_cache) is automatic and best effort; identical bytes are not evidence of cache hits. The Anthropic [`cache_control`](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) property is part of its API payload, while [OpenAI prefix caching](https://platform.openai.com/docs/guides/prompt-caching) is automatic on eligible API requests. Aether's Claude and OpenAI adapters use CLIs, not those direct API request bodies, so this change does not add controls or assume the CLI's cache behavior.

Review the public-builder tests in `src-tauri/src/aether/context_tests.rs` first: stable prefix and retained history, byte clipping with Unicode, delimiter/control safety, and unchanged current user and final-step instruction.
