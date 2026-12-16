# Public web research in AETHER

Try **«Investiga sobre Node.js»** or **«¿Puedes averiguar qué cambió en Node.js?»** in normal chat.

You can also write **«Sí, por favor, búscalo, quiero saber cuándo empieza el eclipse»**.
The card shows only **«cuándo empieza el eclipse»**. The opening *sí* is not approval.
Include the public question in that message: a bare *búscalo* does not send previous turns.

1. Check the card: it shows exactly which topic will leave the machine and who will receive it. The short form needs no model turn. A chat question without a card is not a request for approval.
2. Type **sí** within one minute to send it once, or **no** to cancel. Voice replies, unattended grants and plan mode cannot authorize research. With `AETHER_OFFLINE=1`, research is blocked. Switching the selected engine, model or search destination invalidates the card.
3. Review **Fuentes**. AETHER displays up to five public links from structured search results. It does not use links from model prose, open pages, or treat results as tool instructions. If the summary fails validation, the sources are still shown.

## Which provider receives my question?

AETHER resolves `auto` first. When the selected provider offers an isolated search transport, that provider handles the search with its own credentials, **without Tavily**. Only the approved topic is supplied as user content, with fixed search instructions. The provider can formulate its own search terms from that topic. AETHER does not add history, project data, attachments or other tools to the search. The provider's account limits and charges may apply.

If the engine lacks that capability, AETHER offers **Exa** without a key, or **Tavily** if
`TAVILY_API_KEY_FILE` names an absolute path. The card names the destination **before**
anything is sent. The selected chat model summarizes the excerpts. If it cannot, you
still get the sources; AETHER does not forward them to a fallback model.

You can choose a destination explicitly without switching the chat engine:

- `Investiga con Exa sobre <tema>` / `Research with Exa about <topic>`
- `Investiga con Claude Code sobre <tema>` / `Research with Claude Code about <topic>`
- `Investiga con OpenAI API sobre <tema>` / `Research with OpenAI API about <topic>`
- `Investiga con Anthropic API sobre <tema>` / `Research with Anthropic API about <topic>`

Approval is bound to the chat engine and model and the search adapter, model and destination. Declining sends nothing. A failure never triggers another search provider: to try another destination, ask again and review a new card. The audit records the destination, approval and outcome, not the query, snippets or keys. See [agent web-search guidance](aether-agent-web-search.md) for launched-agent search.

### Exa without an API key

AETHER sends only the approved topic and fixed result limits to
[Exa's hosted search service](https://github.com/exa-labs/exa-mcp-server#authentication)
at `https://mcp.exa.ai/mcp?tools=web_search_advanced_exa`. The service can see the
topic and your IP address, and anonymous use is rate-limited. No Exa login, MCP server
installation or chat tool permissions are required. AETHER requests at most five
results, uses only the structured search data, and never follows the returned links.

### Direct APIs

| Selected engine | What AETHER requests | Source of links |
| --- | --- | --- |
| OpenAI API (`openai-api`) | [Responses](https://developers.openai.com/api/docs/guides/tools-web-search) with only `web_search`, a one-call limit and `store: false` | Search action sources and URL citation annotations |
| Anthropic API (`anthropic-api`) | [Messages](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool) with only `web_search_20250305`, one use and no code execution | Matching server search result and web citations |

The selected model and account must support the feature. AETHER uses the provider's existing key only after approval. If the provider rejects search, change engines or explicitly request Tavily; AETHER will not retry against a different model. The HTTP request has a 25-second deadline. If you cancel while it is in progress, its result is discarded once the call returns.

### Claude Code

The CLI (`claude`) uses its existing login and the chosen model in a separate, restricted print session. Only WebSearch is offered, with no MCP servers, user customizations or session persistence. AETHER requests [host permission checks](https://code.claude.com/docs/en/permissions) and grants exactly one WebSearch call with the confirmed query. An unexpected tool, a second request or a different topic stops the session. This does not enable web access in ordinary chat.

The installed CLI must support the restricted flags, the SDK permission protocol and the [structured WebSearch result](https://code.claude.com/docs/en/agent-sdk/typescript). AETHER checks both the tool call and the permission request against the exact confirmed query. The only optional input is `mode: "standard"`; other modes and additional fields are rejected. A `thinking_tokens` notice after initialization is neither permission nor evidence. AETHER requires a matching result rather than guessing from text. The CLI timeout is 60 seconds; the CLI and direct API response limits are 256 KiB.

### Other engines

- **Codex CLI (`openai`)** is not the OpenAI API. Its own search switch is not enough: AETHER cannot restrict the CLI to a single approved tool and reliably bind source URLs to a search through this adapter. Regular Codex turns keep web search disabled.
- **Antigravity (`agy`)** has a restricted agent for AETHER tools. The current ACP integration does not establish both a search-only permission boundary and a structured source contract for `search_web`. AETHER leaves that built-in disabled.
- **OpenCode, DeepSeek, local and other compatible endpoints** do not inherit search just because they support tools or a compatible chat format.

For these engines, you can search through AETHER without switching via `/provider`.
For example, **«Busca en internet las fechas del próximo eclipse solar»** opens a
confirmation card. An earlier approval is never reused.

## Use Tavily explicitly

Type **«Investiga con Tavily el calendario de eclipses»** (`Research with Tavily …` also works). The destination is [Tavily's search endpoint](https://docs.tavily.com/documentation/api-reference/endpoint/search), `https://api.tavily.com/search`. The prefix is not sent. Tavily receives the topic in basic search mode; AETHER asks the configured assistant to summarize excerpts of up to 1,200 characters, not full pages.

Set `TAVILY_API_KEY_FILE` in AETHER’s launch environment to the path of a dedicated, private file containing only the Tavily key. Keep the file outside the project and restrict access to your account. Do not put the key itself in the environment or paste it into chat. AETHER sends only the approved query as search input; the adapter uses the key for provider authentication. Avoid private topics entirely. Use one standalone public question; keep local work in its own message. The conservative checks may leave a mixed request in ordinary chat or ask you to state the public topic separately. They catch common credentials, local paths, URLs, private wording and multi-part requests, but cannot recognize every confidential phrase. Always review the exact query before approving.

AETHER removes `TAVILY_API_KEY_FILE` from the environment of AGY, Claude Code, Codex, and OpenCode inference children and related CLI tools using the same launcher. This keeps the configured path out of those child environments; it is not a filesystem sandbox and does not prevent a process with file access from finding or opening the file.

## Privacy limits

Only use one public topic of at most 400 UTF-8 bytes. Keep local work in its own message. No filter can recognize every confidential phrase. Cancellation before sending prevents the request; it cannot recall a request the provider has already received.

## Evaluate the evidence

- Check that the cited source supports the specific claim. Prefer the original announcement, official documentation, study, or dataset to a recap, and corroborate consequential claims independently.
- Compare the source's publication or update date with the question's timeframe. Retrieval date only says when AETHER found the result; it does not make an undated or outdated source current.
- Treat snippets as partial evidence, not complete page reviews. If results disagree or omit dates, say so and check the original source before relying on them.

## Verification

The web research tests use local simulated responses. They verify routing, confirmation, cancellation, offline mode, auditing and source handling, not account availability or live results.
