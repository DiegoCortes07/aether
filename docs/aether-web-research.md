# Public web research in AETHER

In normal chat, try **«¿Puedes averiguar qué cambió en Node.js?»**. There is no required wording, URL, or slash command. Short requests like `Investiga sobre …` also work without a model step. AETHER takes the topic only from your current typed message, never from history or local tools, and shows the exact query and destination (`https://api.tavily.com/search`). Review what will leave your machine, then type **sí** within one minute to send it once, or **no** to cancel. Voice approval, plan mode, and unattended grants cannot send it. A question in chat without a confirmation card is not an approval request. Ask for subsequent actions in a separate turn.

Set `TAVILY_API_KEY_FILE` in AETHER’s launch environment to the path of a dedicated, private file containing only the Tavily key. Keep the file outside the project and restrict access to your account. Do not put the key itself in the environment or paste it into chat. AETHER sends only the approved query as search input; the adapter uses the key for provider authentication. Avoid private topics entirely. Use one standalone public question; keep local work in its own message. The conservative checks may leave a mixed request in ordinary chat or ask you to state the public topic separately. They catch common credentials, local paths, URLs, private wording and multi-part requests, but cannot recognize every confidential phrase. Always review the exact query before approving.

AETHER removes `TAVILY_API_KEY_FILE` from the environment of AGY, Claude Code, Codex, and OpenCode inference children and related CLI tools using the same launcher. This keeps the configured path out of those child environments; it is not a filesystem sandbox and does not prevent a process with file access from finding or opening the file.

The only option is `query`: a one-line public topic of at most 400 UTF‑8 bytes. Search uses Tavily's basic mode, with up to five citations and at most 1,200 characters per excerpt. There is no provider picker, page opening, deep search, raw content, or automatic follow-up. Your model provider synthesizes the excerpts as untrusted data; code never executes instructions from the results. AETHER adds source titles, URLs and dates from the response itself even if synthesis fails.

## Why a search API first?

A [fixed search endpoint](https://docs.tavily.com/documentation/api-reference/endpoint/search) can discover sources from a topic without giving the model a browser. A URL reader would require a known link, and a release feed would cover only its publisher. Delegating to an external agent would make it harder for AETHER to show exactly what leaves the machine. The trade-off is a provider account and its usage limits; no other provider is contacted on failure.

## Evaluate the evidence

- Check that the cited source supports the specific claim. Prefer the original announcement, official documentation, study, or dataset to a recap, and corroborate consequential claims independently.
- Compare the source's publication or update date with the question's timeframe. Retrieval date only says when AETHER found the result; it does not make an undated or outdated source current.
- Treat snippets as partial evidence, not complete page reviews. If results disagree or omit dates, say so and check the original source before relying on them.

Useful next tools: permissioned retrieval of one cited public page, with separate URL approval; then optional time/domain filters and a cross-source comparison view. Arbitrary URL fetching and browser automation are not part of this feature.

## Verification

Eight adapter tests, fourteen chat tests, and three subprocess probes passed. These offline checks cover cited success, unavailable synthesis, empty results, provider failure, denial with no outbound call, and isolation of the credential path. No live Tavily query was sent.

`node scripts/verify.mjs quick` and `node scripts/verify.mjs full` both exited 0. The final full run used a fresh Cargo target directory on Windows and four Rust test threads. Both Rust suites and the npm tests passed; the project's ignored and skipped tests were not run.
