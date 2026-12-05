# Public web research in AETHER

In normal chat, try **«¿Puedes averiguar qué cambió en Node.js?»**. This and explicit requests such as `¿Puedes investigar en internet sobre la skin de Ahri de League of Legends?` go straight to confirmation, even when the selected model is unavailable. Bare commands keep their query syntax: `Investiga About Time` proposes `About Time`, and `Investiga sobre Oklahoma!` proposes `Oklahoma!`. A factual question without an explicit research request, such as `¿Qué cambió en Node.js?`, may instead go through the model to identify the intent. Neither path needs a URL or slash command.

AETHER takes the topic only from your current typed message, never from history, model output, or local tools, and shows the exact query and destination (`https://api.tavily.com/search`). Review what will leave your machine, then type **sí** within one minute to send it once, or **no** to cancel. Voice approval, plan mode, and unattended grants cannot send it. A question in chat without a confirmation card is not an approval request. Ask for subsequent actions in a separate turn.

Set `TAVILY_API_KEY_FILE` in AETHER’s launch environment to the path of a dedicated, private file containing only the Tavily key. Keep the file outside the project and restrict access to your account. Do not put the key itself in the environment or paste it into chat. AETHER sends only the approved query as search input; the adapter uses the key for provider authentication. Avoid private topics entirely. Use one standalone public question; keep local work in its own message. The conservative checks may leave a mixed request in ordinary chat or ask you to state the public topic separately. They catch common credentials, local paths, URLs, private wording and multi-part requests, but cannot recognize every confidential phrase. Always review the exact query before approving.

AETHER removes `TAVILY_API_KEY_FILE` from the environment of AGY, Claude Code, Codex, and OpenCode inference children and related CLI tools using the same launcher. This keeps the configured path out of those child environments; it is not a filesystem sandbox and does not prevent a process with file access from finding or opening the file.

The only option is `query`: a one-line public topic of at most 400 UTF‑8 bytes. Search uses Tavily's basic mode, with up to five citations and at most 1,200 characters per excerpt. There is no provider picker, page opening, deep search, raw content, or automatic follow-up. Your model provider synthesizes the excerpts as untrusted data; code never executes instructions from the results. AETHER adds source titles, URLs and dates from the response itself even if synthesis fails. If the selected model cannot summarize the results, the chat reports the failure, keeps the citations, and shows a short plain-text quotation where available. Each quotation belongs to its cited source, not to AETHER. Excerpts with markup or unsafe text are omitted. No fallback model receives the search results.

## Why a search API first?

A [fixed search endpoint](https://docs.tavily.com/documentation/api-reference/endpoint/search) can discover sources from a topic without giving the model a browser. A URL reader would require a known link, and a release feed would cover only its publisher. Delegating to an external agent would make it harder for AETHER to show exactly what leaves the machine. The trade-off is a provider account and its usage limits; no other provider is contacted on failure.

## Evaluate the evidence

- Check that the cited source supports the specific claim. Prefer the original announcement, official documentation, study, or dataset to a recap, and corroborate consequential claims independently.
- Compare the source's publication or update date with the question's timeframe. Retrieval date only says when AETHER found the result; it does not make an undated or outdated source current.
- Treat snippets as partial evidence, not complete page reviews. If results disagree or omit dates, say so and check the original source before relying on them.

Useful next tools: permissioned retrieval of one cited public page, with separate URL approval; then optional time/domain filters and a cross-source comparison view. Arbitrary URL fetching and browser automation are not part of this feature.

## Verification

The offline `cargo test --lib web_research` suite (from `src-tauri`) covers exact query capture, cited success, unavailable synthesis, empty results, provider failure, and denial without an outbound call. The repository's `node scripts/verify.mjs quick` and `node scripts/verify.mjs full` run broader checks. No live Tavily key or query is needed for these research tests.
