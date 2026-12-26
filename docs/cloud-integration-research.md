# Cloud Integration: what can actually run unattended?

**Decision · 2026-12-26.** Use GitHub Actions as the runner, not a chat session.
Prepare work for a person or an external agent. Never interpret a conversation,
a green badge on another commit or possession of an AI subscription as approval.
This assessment uses published documentation only, not a live account test.

## Who can do what?

| Surface | Assignment, writes and tracking | Access and cost |
| --- | --- | --- |
| [ChatGPT dots](https://help.openai.com/en/articles/20001530-getting-started-with-your-dot) | A persistent assistant with a cloud computer, connected apps and activity. A user can [delegate a Codex task](https://developers.openai.com/training/walkthroughs/dots/work-and-codex) to a cloud project or connected computer. Choose a cloud project here, **not** a computer connected to the developer PC. The dot can follow up with its user. | ChatGPT account; availability depends on region, plan, seat and workspace controls. Includes eligible adult Plus/Pro users and eligible Business and managed workspaces. Daily and downstream tool limits apply. [Enterprise terms](https://help.openai.com/en/articles/20001641-pricing-and-billing-for-dots-in-chatgpt-enterprise) distinguish the dot fee (scheduled from 2027-01-14) from delegated Work/Codex use. |
| [Claude Duet](https://support.claude.com/en/articles/17631495-get-started-with-claude-duet) | A proactive cloud assistant using Claude connectors and account controls. A user can ask it to start and follow [Claude Code sessions](https://academy.claude.com/tutorials/use-claude-duet). It can report back; this is not a signed GitHub review. Confirm that the execution location is external. | Claude account, supported countries; Pro, Max, Ultra and Team include access; Enterprise private beta by request. It shares the plan's session and weekly usage, including background work. Seat, model and connector restrictions matter. |
| [Codex on GitHub](https://learn.chatgpt.com/docs/third-party/github) | A connected repository can use PR review by mention or automatic review. The separate [Codex Action](https://learn.chatgpt.com/docs/github-action) can consume event data, run a prompt, produce patches or publish feedback depending on its grants. | Repository connection and review settings for the app; the documented Action uses an OpenAI API key stored as a secret. API billing and runner costs are not a personal dot entitlement. |
| [Claude Code GitHub Actions](https://code.claude.com/docs/en/github-actions) | An installed GitHub App/workflow can act on issues and PR mentions, commit fixes and open PRs or respond to configured events. Inspect the workflow run and resulting commit. It is **not** the Duet product. | The documented setup uses an API key or supported Claude Code subscription token as a GitHub secret. Provider use/limits and Actions usage are separate. Never put a chat login or token into a repository profile. |

I found no documented public interface for a third-party app to assign a GitHub
issue to a specific personal dot or Duet, track that assistant by job ID, and
receive an authenticated fix or review decision back. This is a limit of the
evidence, not a claim that the assistants cannot write or review code. Aether
therefore treats “Dots” and “Duet” as replaceable **handoff labels**. Copy the
brief into an authorized external session or issue; do not scrape the UI, infer
a connector grant, or silently enable either vendor's coding action.

## What counts as evidence?

1. Confirm the repository, account/session, source object IDs and operation before
   crossing the network. A local commit is not a published branch.
2. Dispatch a [trusted workflow](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_dispatch)
   already installed on the default branch. The [REST dispatch endpoint](https://docs.github.com/en/rest/actions/workflows#create-a-workflow-dispatch-event)
   in version `2026-03-10` returns a run ID. Do not guess the latest run.
3. Check [run](https://docs.github.com/en/rest/actions/workflow-runs),
   [job and step](https://docs.github.com/en/rest/actions/workflow-jobs) and
   [artifact](https://docs.github.com/en/rest/actions/artifacts) evidence for
   the same attempt. A writable merge job must not execute candidate code.
   Re-run all platforms after a fix; retry limits bound spend, not correctness.
4. Seek an independent [PR review](https://docs.github.com/en/rest/pulls/reviews)
   of the exact head. A comment is not an approval. Recheck target freshness.
   GitHub's [atomic ref updates](https://docs.github.com/en/graphql/reference/git#updaterefs)
   can require the old tip and refuse non-fast-forward writes. Keep release
   and merging into the default branch separate human decisions.

[GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions)
depends on repository visibility, plan, runner class, time and artifact storage.
Private repositories can exhaust the included allowance; Windows and Linux
rates differ. Failed runs and retries consume resources too. Check the current
account's budgets, token permissions, rulesets, artifact retention and
[API rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)
before a pilot. No account, quota, entitlement, or remaining balance was probed.
