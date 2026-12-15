# Ask a launched agent to find public sources

Start a task with **“Busca en internet el calendario de eclipses”** or **“Search the web for the eclipse calendar”**. Review the task before approving the launch. An agent task is separate from [a search in AETHER chat](aether-web-research.md).

AETHER asks the agent to use native search only if available and permitted, send only the public topic, treat results as untrusted and cite actual links. For example, [Claude Code calls its tool WebSearch](https://code.claude.com/docs/en/tools-reference#websearch-tool-behavior) and [OpenCode has its own search provider selection](https://opencode.ai/docs/websearch/). In Codex, Antigravity and Gentle Shell, availability likewise depends on the session, tools and profile. AETHER doesn't install tools, change permission settings or pass search credentials to enable a search.

**If native search is unavailable**, the agent should ask you for sources rather than work around a restriction. In AETHER chat, try `Investiga con Claude Code el calendario de eclipses` or `Investiga con Tavily el calendario de eclipses`. Confirm the public query there and share the links you choose with the agent. No results are forwarded automatically.

## When AETHER adds the instruction

- The first task or mission must explicitly ask for web research. General instructions such as “Investiga este módulo” don't qualify. In a handoff, AETHER uses the original request when present, not archived chat or the proposed plan.
- The guidance goes before the existing completion marker, or in a separate handoff section. If space is tight, the task and its completion marker take priority.
- With `AETHER_OFFLINE=1`, AETHER adds no search guidance. It does **not** enforce a network sandbox on an independent CLI. The task still goes to the agent as written; don't request online work in an offline session.
