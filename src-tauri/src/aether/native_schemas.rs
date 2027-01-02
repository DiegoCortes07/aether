//! The declared JSON Schema of every tool the native list always offers (`native_tools`): what each argument is, the
//! values it takes, what is required and the shape of nested ones. The RULES catalog stays the text the envelope engines
//! read; a tool that only some turns have (pull requests, pipelines, MCP servers) keeps the schema inferred from its line.
//!
//! A schema describes a call, it never authorizes one: every handler still checks its own arguments and applies the host policy.
//! Limits a handler clamps are said in words, so a client that enforces schemas does not refuse what the handler takes.
use serde_json::{json, Map, Value};

/// What the native list says of one tool.
pub(super) struct Declared {
    /// One sentence for a tool whose RULES lines and bullets say nothing about it; unused otherwise.
    pub purpose: &'static str,
    pub properties: Map<String, Value>,
    /// What every call carries: the handler refuses without it, or would have to guess.
    pub required: &'static [&'static str],
}

const SOURCES: &[&str] = &["pi", "claude", "codex", "agy", "opencode", "gentle-shell"];
const PROGRAMS: &str = "claude|codex|opencode|agy|gentle-shell";
const REPOSITORY: &str = "Absolute repo path";
const RECEIPT_SCOPE: &str = "Saved receipts, newest first (prefer sessionId).";
const RECORD_OPS: &str = "upsert_goal: title, optional status (no summary); add_entry: entry_type+summary, id=purposeId (no title/status); supersede_entry: supersedes_id=entryId+summary.";

fn text(about: &str) -> Value { json!({"type": "string", "description": about}) }
fn one_of(values: &[&str], about: &str) -> Value { json!({"type": "string", "enum": values, "description": about}) }
fn whole(about: &str) -> Value { json!({"type": "integer", "description": about}) }
fn flag(about: &str) -> Value { json!({"type": "boolean", "description": about}) }
fn list(of: Value, about: &str) -> Value { json!({"type": "array", "items": of, "description": about}) }
/// An opaque cursor object whose fields depend on the source: copied unchanged from `next`, never hand-written.
fn opaque(about: &str) -> Value { json!({"type": "object", "additionalProperties": true, "description": about}) }
fn object(required: &[&str], fields: &[(&str, Value)], about: &str) -> Value {
    json!({"type": "object", "properties": map(fields), "required": required, "description": about})
}
fn map(fields: &[(&str, Value)]) -> Map<String, Value> { fields.iter().map(|(name, schema)| ((*name).to_owned(), schema.clone())).collect() }

/// The brief for an agent, in place of a raw text.
fn instruction(instead_of: &str) -> Value {
    instruction_brief(&format!("Agent brief; use instead of {instead_of}, never both"))
}
fn instruction_brief(about: &str) -> Value {
    object(&[], &[
        ("objective", text("Desired outcome (required unless verbatim)")),
        ("context", text("Background, decisions and key locations")),
        ("constraints", text("Explicit user limits only")),
        ("format", text("Explicit output format only")),
        ("verbatim", text("Exact quoted text to send alone")),
    ], about)
}

fn launch(program: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("program", text(program)),
        ("model", text("Exact model id; omit for default")),
        ("effort", text("Reasoning effort (not for agy)")),
        ("profile", text("Gentle Shell profile only")),
    ]
}

/// The arguments of a plan to integrate branches, dry or applied.
fn integration() -> Vec<(&'static str, Value)> {
    vec![
        ("folder", text(REPOSITORY)),
        ("base", text("Target branch; default branch if omitted")),
        ("strategy", one_of(&["merge", "rebase"], "Join strategy; project default if omitted")),
        ("verify", one_of(&["full", "quick", "none"], "Checks before advancing base (default full)")),
        ("only", list(text("Local branch"), "Specific branches; all ready if omitted")),
        ("all_branches", flag("Include local branches without worktree")),
        ("keep", flag("Keep worktrees and branches after merge")),
        ("discard_ignored", flag("Allow removing worktree with ignored files")),
        ("rebuild", flag("Run project build steps after integrating")),
    ]
}

/// The declared schema of `name`; `None` for a tool only some turns have, whose schema is inferred from its line.
pub(super) fn declared(name: &str) -> Option<Declared> {
    let agent = "Session id, t-... ref, or mission id/slug";
    let mission = "Exact mission id or unique slug";
    let hours_since = "Last N hours (0-720)";
    let (purpose, required, fields): (&'static str, &'static [&'static str], Vec<(&str, Value)>) = match name {
        "web_search" => ("Public web search; no secrets/paths.", &["query"], vec![
            ("query", text("Plain public keywords (<=400 bytes; no /, \\, =, %, backticks, URLs, secrets)")),
        ]),
        "web_fetch" => ("Fetch public HTTPS URL from user/web_search.", &["url"], vec![
            ("url", text("Public HTTPS URL without credentials, query or fragment")),
        ]),
        "batch_actions" => ("Prepare 2-16 independent actions together; terminal removals require one decision.", &["actions"], vec![
            ("actions", list(object(&["tool", "args"], &[
                ("tool", one_of(super::batch::TOOLS, "Action tool name")),
                ("args", json!({"type":"object","description":"Full arguments for this action"})),
            ], "Independent action"), "2-16 distinct actions in order")),
        ]),
        // Sessions and evidence.
        "session_list" => ("List agent sessions, newest first.", &[], vec![
            ("source", one_of(SOURCES, "Store: pi (default, Gentle Shell), claude, codex, agy, opencode")),
            ("machine", text("User's Google VM (name from cloud_machine status); this PC if omitted")),
            ("query", text("Words in id, label or folder (<=8)")),
            ("folder", text("Path or project name filter")),
            ("sinceHoursAgo", whole(hours_since)),
            ("limit", whole("Per page (1-50, default 20)")),
            ("skip", whole("Offset for source pi only")),
            ("cursor", opaque("Previous next cursor (not pi)")),
        ]),
        "session_read" => ("Read session index, text, file history or search.", &["sessionId"], vec![
            ("sessionId", text("Session id (World, cloud-…, session_list, user)")),
            ("machine", text("VM from session_list (source/query/at only)")),
            ("source", one_of(SOURCES, "Store; pi (Gentle Shell) by default")),
            ("actorId", text("Claude subagent id; omit for main")),
            ("view", one_of(&["index", "text"], "index: milestones; text: content (no query)")),
            ("kinds", list(one_of(&crate::session_timeline::KINDS, "Milestone kind"), "Filter index kinds")),
            ("query", text("Required entry words (alone or with fromTs/toTs/at)")),
            ("fromTs", text("Start ISO-8601 time with offset")),
            ("toTs", text("End ISO-8601 time with offset")),
            ("at", whole("Entry # or previous next")),
            ("atChar", whole("nextChar inside long entry (view=text + at)")),
            ("file", text("Edit history of one file (alone)")),
            ("tail", flag("Read end of session (no at/cursor)")),
            ("pageChars", whole("Page size 1-16384 (default 4000)")),
            ("cursor", opaque("Previous plain next; no view/query/at/tail")),
        ]),
        "source_coverage" => ("Readable sources and capture limits.", &[], vec![]),
        "agent_status" | "last_failure" => {
            let sources: &[&str] = if name == "agent_status" { SOURCES } else { &["claude", "codex", "pi", "gentle-shell"] };
            ("Derived local command/error/file evidence.", &[], vec![
                ("source", one_of(sources, "Filter by source")),
                ("sessionId", text("Filter by session")),
                ("actorId", text("Claude subagent filter")),
                ("sinceHoursAgo", whole(hours_since)),
                ("untilHoursAgo", whole("At least N hours ago")),
                ("limit", whole("Rows 1-50 (default 20)")),
            ])
        }
        "agent_tree" => ("Orchestrators and subagents from events + digests.", &[], vec![
            ("sessionId", text("Single orchestrator session")),
            ("limit", whole("Orchestrators 1-12 (default 6)")),
        ]),
        "verification_status" => (RECEIPT_SCOPE, &[], vec![
            ("sessionId", text("Exact session id")),
            ("project", text("Exact project path, not basename")),
            ("limit", whole("Receipts 1-10 (default 5)")),
        ]),
        "conversation_recall" => ("Referenced original user messages.", &[], vec![
            ("offset", whole("Previous nextOffset (0 to start)")),
        ]),
        "purpose_read" => ("Prior goals/decisions (reuse items[].detail).", &[], vec![
            ("view", one_of(&["all", "pending", "closed"], "all (default), pending, or closed")),
            ("query", text("Topic words; omit to browse")),
            ("before", whole("nextBefore to continue search")),
            ("cursor", text("nextCursor to continue")),
            ("id", whole("Record id (no query/before/cursor). Reuse items[].detail.")),
            ("offset", whole("With id: nextOffset in chars")),
        ]),
        "purpose_record" => (RECORD_OPS, &["op"], vec![
            ("op", one_of(&["upsert_goal", "add_entry", "supersede_entry", "set_status", "link_dep"], RECORD_OPS)),
            ("id", whole("Existing purpose id")),
            ("title", text("Goal title (upsert_goal)")),
            ("entry_type", one_of(&["goal_step", "decision", "preference", "constraint", "correction", "commitment", "semantic", "procedural", "blocker", "progress", "hypothesis"], "Entry kind")),
            ("epistemic", one_of(&["user_direct", "user_confirmed", "user_preference", "hypothesis", "assistant_suggestion", "agent_claim"], "Epistemic tier")),
            ("summary", text("Concise summary; no secrets/grants")),
            ("rationale", text("Reason for choice")),
            ("discarded", list(object(&["option", "why"], &[
                ("option", text("Rejected option")),
                ("why", text("Reason discarded")),
            ], "Rejected alternative"), "Up to 4 rejected options")),
            ("supersedes_id", whole("Entry id to supersede/update")),
            ("status", one_of(&["active", "paused", "blocked", "completed", "abandoned", "superseded", "lifted"], "Status for set_status/upsert_goal")),
            ("due_at", text("tomorrow or RFC3339 date")),
            ("depends_on", whole("Target purpose id (link_dep)")),
            ("relation", one_of(&["blocks", "requires", "related"], "Dependency relation")),
        ]),
        "ui_read" => ("Current AETHER UI state (untrusted).", &[], vec![
            ("mode", one_of(&["semantic", "visual"], "semantic (default) or visual (/vision ui on)")),
            ("question", text("Visual question (mode=visual)")),
            ("compare_previous", flag("Compare with previous frame (visual)")),
        ]),
        "chat_history" => ("Browse/search saved chat turns.", &[], vec![
            ("query", text("Search words or phrase (1-120 chars; exact first, else all words). Keep when paging; omit for id/browse.")),
            ("before", whole("nextBefore for older turns, even if empty")),
            ("id", whole("Open one turn by id")),
            ("offset", whole("With id: matchOffset or nextOffset")),
        ]),
        "cloud_integration" => ("Cloud integration ops (status/brief local).", &["action"], vec![
            ("action", one_of(&["status", "brief", "draft", "enable", "disable", "queue", "wait", "remove", "publish", "refresh", "dispatch", "retry", "review", "promote", "cancel", "notify", "unwatch", "download", "main_pr", "recover"], "Cloud op; all except status need folder")),
            ("folder", text("Absolute repo path (optional for status)")),
            ("branches", list(text("Topic branch"), "Selected branches")),
            ("platform", text("Configured platform id")),
        ]),
        "cloud_machine" => ("Run agents, builds, tests, provider auth checks/guided logins or verified deliveries on user's cloud VM.", &["action"], vec![
            ("action", one_of(&["status", "agent", "build", "deliver", "result", "cancel", "prepare", "terminal", "repair", "files", "restart", "auth_status", "auth_login", "auth_cancel"], "status(VMs on/off, specs, CPU/RAM/disk use, jobs)|auth_status(verify real VM provider auth)|auth_login(guided VM provider login)|auth_cancel(stop active VM login)|agent|build|deliver(merge+test+build+return)|result|cancel|prepare|terminal|repair(failed build id+agent)|files|restart(VM)")),
            ("folder", text("Absolute project path (status: omit for all projects, with dates; not needed for auth_*)")),
            ("sinceHoursAgo", whole("status: jobs and deliveries of the last N hours")),
            ("task", text("Agent brief (<=4 KB); no solution")),
            ("agent", one_of(&["claude", "antigravity", "codex", "gentle-shell", "opencode"], "Required for repair/auth_login; optional filter for auth_status; user-named agent")),
            ("provider", text("auth_login: optional sub-provider id for opencode/gentle-shell")),
            ("level", one_of(&["release", "full", "release-windows"], "build level: release-windows|release|full")),
            ("machine", text("Registered machine name from status")),
            ("id", text("Job/build id (8+ chars for repair/files)")),
            ("branches", list(text("Local branch"), "deliver: branches to merge (auto if omitted)")),
            ("target", text("deliver: local target branch")),
            ("platforms", list(one_of(&["windows", "linux"], "Platform"), "deliver: target platforms (default both)")),
            ("repair_agent", one_of(&["claude", "antigravity", "codex", "gentle-shell", "opencode", "none"], "deliver: auto-repair agent or none")),
            ("max_repairs", whole("deliver: auto-repair attempts 0-5 (default 3)")),
            ("deliver_binaries", flag("deliver: download binaries (default true)")),
            ("install_binaries", flag("deliver: replace local executables (default false)")),
            ("integrate_target", flag("deliver: CAS integrate into target (default true)")),
            ("cleanup_worktrees", flag("deliver: remove absorbed worktrees (default false)")),
            ("mode", one_of(&["auto", "script"], "prepare: gcloud auto or script")),
            ("windows", flag("prepare: install Windows x64 toolchain")),
        ]),
        // Engram.
        "memory_status" => ("Engram service health.", &[], vec![]),
        "memory_projects" => ("Engram project keys.", &[], vec![
            ("folder", text("Optional absolute folder path to map key")),
        ]),
        "memory_search" => ("Search Engram memories.", &["project", "query"], vec![
            ("project", text("Exact Engram project key")),
            ("query", text("Search words")),
            ("limit", whole("Max rows 1-10")),
        ]),
        "memory_context" => ("Recent Engram project context.", &["project"], vec![
            ("project", text("Exact Engram project key")),
        ]),
        "memory_observation" => ("Read full Engram memory.", &["project", "id"], vec![
            ("project", text("Exact Engram project key")),
            ("id", whole("Positive memory id")),
        ]),
        "memory_save" => ("Save an explicitly requested Engram memory.", &["project", "type", "title", "content"], vec![
            ("project", text("Exact Engram project key")),
            ("type", one_of(&["decision", "pattern", "discovery"], "Memory kind")),
            ("title", text("Short title")),
            ("content", text("Concise finding; no transcripts/secrets")),
            ("topic_key", text("Optional stable topic key")),
        ]),
        // Running agents.
        "message_agent" => ("Message one, targets, or all live agents.", &[], vec![
            ("target", text("t-..., terminal id, mission id/slug, or all (not with targets)")),
            ("targets", list(text("t-..., terminal id, or mission id/slug"), "Multiple agents instead of target")),
            ("include_waiting", flag("Include waiting agents with all/targets")),
            ("instruction", instruction_brief("Required for tasks or follow-ups; never both with text")),
            ("text", text("ONLY short direct reply (sí/no); never with instruction")),
        ]),
        "stop_agent" => ("Stop LOCAL agent, targets, or target: \"all\" (single confirmation). LOCAL only — NEVER cloud/VM (use cloud_machine files/cancel).", &[], vec![
            ("target", text("Local t-..., terminal id, mission id/slug, or all (never cloud/VM)")),
            ("targets", list(text("Local t-..., terminal id, or mission id/slug"), "Multiple local agents")),
        ]),
        "hide_agent" | "delete_agent" => ("Hide or forget an agent.", &["session"], vec![("session", text(agent))]),
        "unhide_agent" => ("Show a hidden agent again.", &["session"], vec![("session", text("Hidden session id from hidden_agents"))]),
        "hidden_agents" => ("Hidden/deleted agents.", &[], vec![]),
        "terminal_agents" => ("List terminal agents + optional tail(s).", &[], vec![
            ("target", text("Read tail of one agent: t-..., id, or mission")),
            ("targets", list(text("t-..., terminal id, or mission id/slug"), "Batch: read tails of several agents at once")),
            ("mission", text("Mission id/slug alias for target")),
            ("lines", whole("Tail lines 1-120 (default 40)")),
        ]),
        "live_test_status" => ("Live test status and failures.", &[], vec![
            ("run_id", whole("Optional run id; latest if omitted")),
        ]),
        // Projects, files and git.
        "project_card" => ("Project stack, commands, docs and state.", &["path"], vec![
            ("path", text("Absolute project path under root or seen")),
        ]),
        "list_projects" => ("Known projects (no disk scan).", &[], vec![
            ("query", text("Optional name clue (1-80 chars)")),
        ]),
        "scan_projects" => ("Scan a root folder for projects.", &["base"], vec![("base", text("Absolute base under a working root"))]),
        "git_status" => ("Local git state (branch, dirty, ahead/behind, recent 5 commits, branches).", &["folder"], vec![
            ("folder", text(REPOSITORY)),
            ("fetch", flag("Fetch remotes first (default false)")),
            ("includePrs", flag("Lookup GitHub PRs via gh (default false; true only if asked)")),
        ]),
        "git" => ("Run one read-only git command.", &["folder", "args"], vec![
            ("folder", text(REPOSITORY)),
            ("args", list(text("Arg without shell quoting"), "Git args, e.g. [\"log\",\"-n\",\"10\",\"--oneline\"]")),
        ]),
        "list_dir" => ("List a project directory.", &["folder"], vec![
            ("folder", text("Absolute project dir (not file; use read_file)")),
            ("path", text("Relative subdir (not file); omit for root")),
            ("skip", whole("Offset from cut listing")),
        ]),
        "read_file" => ("Read a project file.", &["folder", "path"], vec![
            ("folder", text("Absolute project path")),
            ("path", text("Relative file path")),
            ("line", whole("Anchor line (not with startLine/endLine/cursor)")),
            ("offset", whole("Continuation offset (not with range/cursor)")),
            ("startLine", whole("Range start line (requires endLine)")),
            ("endLine", whole("Range end line, max 199 after startLine (200 lines inclusive).")),
            ("cursor", text("Continuation cursor from ranged read")),
        ]),
        "search" => ("Find literal text (3-100 chars, no regex).", &["folder", "pattern"], vec![
            ("folder", text("Absolute project dir (not file; use read_file)")),
            ("path", text("Optional relative subdir (not file)")),
            ("pattern", json!({"type": "string", "minLength": 3, "maxLength": 100, "description": "Literal text, 3-100 chars"})),
            ("after", text("Cursor from cut search")),
        ]),
        "terminal_tail" => ("Agent terminal tail.", &["target"], vec![("target", text("t-... terminal ref"))]),
        "memory" => ("Past project sessions and results.", &["folder"], vec![("folder", text("Absolute project path"))]),
        "audit" => ("Latest AETHER actions/refusals.", &[], vec![]),
        "add_root" => ("Add a working root.", &["path"], vec![("path", text("Absolute folder path"))]),
        "list_workspaces" => ("Saved working roots.", &[], vec![]),
        "create_project" => ("Create a new project folder.", &["name"], vec![
            ("name", text("Folder name (alnum, ., -, _)")),
            ("description", text("One-line README description")),
            ("root", text("Working root; first if omitted")),
            ("git", flag("Initialize git repo (default true)")),
        ]),
        "create_github_repo" => ("Create and link a GitHub repository.", &["folder"], vec![
            ("folder", text("Absolute local project path")),
            ("visibility", one_of(&["private", "public"], "private (default) or public")),
            ("description", text("Repository description")),
        ]),
        "push_initial" => ("First push to GitHub (when asked).", &["folder"], vec![("folder", text("Absolute project path"))]),
        "publish_branches" => ("Push local branches to origin and open PRs.", &["folder", "branches"], vec![
            ("folder", text(REPOSITORY)),
            ("branches", list(text("Local branch"), "Branches to push")),
            ("pr", flag("Open PR per branch (default true)")),
            ("base", text("Target PR branch")),
            ("title", text("PR title (single branch only)")),
            ("body", text("PR description")),
        ]),
        // Launches and missions.
        "start_agent" => ("Start an agent in a folder.", &["folder"], [vec![
            ("folder", text("Absolute working folder")),
            ("task", text("First task; ask if missing (not with instruction)")),
            ("instruction", instruction("task")),
            ("no_task", flag("Explicit user no-task request only")),
        ], launch(PROGRAMS)].concat()),
        "resume_agent" => ("Resume a saved agent session in an AETHER terminal.", &["session"], vec![
            ("session", text("Full session id from World/session_list")),
            ("task", text("Optional follow-up message")),
            ("permissions", text("same (default) or ask")),
            ("folder", text("Only if prior call reported folder unknown")),
        ]),
        // `task` is not required: a correction of a live test (`live_test_handoff`) may bring its id alone.
        "recommend_agent" => ("Rank runnable agents/models/profiles for a task.", &[], vec![
            ("task", text("User request")),
            ("program", text("Restrict to named program")),
        ]),
        "dispatch_mission" => ("Launch agent in isolated worktree (Git with commits) or folder with warning (no Git or no commits yet). Prefer task + rich outcome-focused handoff.", &["repo"], [vec![
            ("repo", text("Absolute path under root: Git repo (with or without commits yet) or folder without Git")),
            ("task", text("Short task line (preferred with handoff; never combine with instruction)")),
            ("handoff", object(&["objective"], &[
                ("objective", text("Rich outcome-focused goal: what the user wants realized and the expected final result (never dictate low-level steps)")),
                ("context", text("Grounded situation, decisions, literal user quotes and locations; no unverified guesses or solution")),
                ("constraints", text("Explicit user limits only")),
                ("format", text("Explicit output format only")),
                ("plan", text("Explicit user steps only")),
                ("acceptance", text("Explicit acceptance criteria only")),
                ("related_agents", list(object(&["agent", "relation"], &[
                    ("agent", text("Other agent id or slug")),
                    ("relation", text("How its work overlaps")),
                ], "Overlapping agent"), "Only overlapping agents")),
            ], "Rich, outcome-focused mission brief read first by the agent")),
            ("instruction", instruction("task (mutually exclusive alternative to task; omit when passing task + handoff)")),
            ("no_task", flag("Explicit user no-task request only")),
            ("isolation", one_of(&["worktree", "folder"], "worktree (default, Git with commits) or folder (without Git or without commits yet)")),
            ("slug", text("Short slug (a-z, 0-9, dashes)")),
        ], launch("claude|codex|opencode|agy|gentle-shell (default recommended)")].concat()),
        "mission_status" => ("Mission state, diff, verification.", &[], vec![("mission", text("Mission id or slug; latest 5 if omitted"))]),
        "ask_mission_agent" => ("Ask a mission's agent a follow-up.", &["mission", "question"], vec![
            ("mission", text(mission)),
            ("question", text("Specific question")),
        ]),
        "mission_followups" => ("Mission follow-up replies.", &["mission"], vec![("mission", text(mission))]),
        "mission_handoff" => ("Mission launch brief.", &["mission"], vec![("mission", text(mission))]),
        // Worktrees.
        "worktrees_status" => ("Repo worktrees and branches vs base.", &["folder"], vec![
            ("folder", text(REPOSITORY)),
            ("base", text("Comparison branch; default if omitted")),
        ]),
        "worktrees_integrate_plan" => ("Dry-run worktree integration plan (reports managedRestriction/manualAlternative in git-only).", &["folder"], integration()),
        "worktrees_integrate_apply" => ("Integrate ready branches (git-only: single-source verify=none merge only).", &["folder"], integration()),
        "integrate_agent_projects" => ("Integrate agent branches across repos; use projects with exact branches or folders.", &[], vec![
            ("all_projects", flag("Explicit all-projects requests only")),
            ("folders", list(text("Absolute Git repo path"), "Named repos in order")),
            ("projects", list(object(&["folder", "branches"], &[
                ("folder", text("Absolute Git repo path")),
                ("branches", list(text("Exact local branch"), "Exact pending branches to integrate")),
            ], "Repo and exact branches"), "Explicit per-repo scope (not with folders/all_projects)")),
        ]),
        "agent_integration_status" => ("Progress or last verified Git integration result.", &[], vec![]),
        "resolve_worktree_conflicts" => ("Launch conflict-resolution agent in isolated worktree.", &["folder", "branch"], [vec![
            ("folder", text(REPOSITORY)),
            ("branch", text("Conflicting local branch")),
            ("base", text("Base branch")),
        ], launch(PROGRAMS)].concat()),
        "schedule_worktree_integration" => ("Schedule batch branch integration once agents finish.", &[], vec![
            ("branches", list(text("Branch or mission id/slug"), "Branches to integrate; all pending if omitted")),
            ("wait_for", list(text("Branch or mission id/slug"), "Work to wait for without integrating")),
            ("repo", text("Absolute repo path")),
            ("base", text("Target branch")),
            ("strategy", one_of(&["merge", "rebase"], "Join strategy")),
            ("verify", one_of(&["full", "quick", "none"], "Checks (default full)")),
            ("rebuild", flag("Run build steps after integrating")),
            ("mode", one_of(&["confirm_when_ready", "preauthorized"], "preauthorized goes in when due; confirm_when_ready asks")),
        ]),
        "list_scheduled_integrations" => ("List scheduled integrations.", &[], vec![]),
        "cancel_scheduled_integration" => ("Cancel a waiting integration (id or repo, not both).", &[], vec![
            ("id", text("Schedule id")),
            ("repo", text("Absolute repo path")),
        ]),
        // Orders: agents and everything that comes after them (`orders/chat.rs`).
        "start_order" => ("Start an order: agents that work by themselves until all of it is joined, checked and left where the user said.", &["repo", "title", "agents"], vec![
            ("repo", text(REPOSITORY)),
            ("title", text("Few words, in the user's language")),
            ("agents", list(object(&["title", "task"], &[
                ("title", text("Few words")),
                ("task", text("All it has to know; it reads nothing of this chat")),
                ("after", list(whole("Number of an earlier agent, from 1"), "Agents it waits for")),
                ("program", text("Only if the user named it")),
                ("model", text("Only if the user named it")),
                ("effort", text("Only if the user named it")),
                ("profile", text("Gentle Shell profile the user named")),
            ], "One independent part"), "One per independent part")),
            ("order", text("Id of an open order, to add these agents to it")),
            ("into", text("Branch where it ends as you understood it, or apart")),
            ("where", one_of(&["cloud", "here"], "Where it is checked, as you understood it")),
            ("build", flag("They asked to build it")),
            ("ask_before", flag("They want to be asked before it lands")),
            ("then", text("What else they asked for once it ends")),
        ]),
        "order_tell" => ("Give an open order what the user typed in this message.", &["id"], vec![
            ("id", text("Order id or title")),
            ("as", one_of(&["words", "agent", "without"], "words: it answers or changes the order (default); agent: for one of its agents; without: leave a step out")),
            ("step", text("Which agent or step")),
        ]),
        "orders_status" => ("Order steps, agents, status and questions.", &[], vec![
            ("id", text("Order id or title; all if omitted")),
        ]),
        // AETHER's own edits and checks; listed only in a turn that has them on.
        "edit_file" => ("Edit, delete or rename one project file.", &["folder", "path"], vec![
            ("folder", text(REPOSITORY)),
            ("path", text("Relative file path")),
            ("edits", list(object(&["old", "new"], &[
                ("old", text("Unique existing text")),
                ("new", text("Replacement text")),
            ], "Replacement"), "Replacements; any length")),
            ("delete", flag("Delete it instead of editing")),
            ("rename_to", text("New relative path, instead of editing")),
            ("check", text("Optional run_command check (e.g. verify.quick)")),
        ]),
        "write_file" => ("Create one new UTF-8 file, with its folders; never overwrites.", &["folder", "path", "content"], vec![
            ("folder", text("Absolute allowed project folder")),
            ("path", text("Relative new file path")),
            ("content", text("Full UTF-8 content (<=20 MiB)")),
            ("check", text("Optional run_command check (e.g. verify.quick)")),
        ]),
        "project_process" => ("Run supervised server, build or local Git op.", &["folder", "command"], vec![
            ("folder", text("Absolute working directory in Git project")),
            ("command", text("Supported command (npm run dev, cargo build --release, git switch/pull/add/commit/merge); no shell")),
            ("paths", list(text("Repo-relative file path"), "Required for git add/commit only")),
            ("message", text("Single-line message (git commit only)")),
            ("after", one_of(&["continue", "leave"], "continue (default) to resume when ready/done; leave for start-only")),
        ]),
        "stop_process" => ("Stop a chat job (id) or one program of this PC (pid+name).", &[], vec![
            ("id", text("Active chat job (p1); alone. Never a cloud id")),
            ("pid", whole("From pc_status, with name")),
            ("name", text("Program name that pc_status gives for that pid")),
        ]),
        "pc_status" => ("This PC live metrics (rendimiento, CPU, RAM, disks, processes; never run_operation).", &[], vec![]),
        "run_operation" => ("Run a local command (up to 30 min; >8 s runs in background). Never use for PC metrics (use pc_status) or stopping agents.", &["command"], vec![
            ("command", text(if cfg!(windows) {
                "Windows PowerShell 5.1 (no '&&', use ';'), non-interactive; 1 line in supervised mode"
            } else {
                "/bin/sh, non-interactive; 1 line in supervised mode"
            })),
            ("folder", text("Absolute working directory under roots; omit it for the PC itself")),
            ("purpose", text("Short intended effect")),
            ("background", flag("Do not wait for its end")),
        ]),
        "delegate_subagent" => ("Offload deep read-only research or guarded branch integration into main/target without blocking the chat turn.", &["role", "task"], vec![
            ("role", one_of(&["research", "integrate"], "research: strictly read-only background worker returning pN; integrate: guarded async merge/integration into main or target")),
            ("task", text("Concrete research question or integration objective (<=4000 chars)")),
            ("folder", text("Absolute repo path under roots (required for integrate unless a single Git root exists; optional for research)")),
            ("branches", list(text("Local branch name"), "Optional explicit local branches to integrate (integrate role)")),
            ("target", text("Optional target branch such as main or develop (integrate role)")),
        ]),
        "run_command" => ("Run a requested project check; one longer than 8 s goes on and brings you back. Default limit: 10 min. For longer checks, use run_operation (30 min), or verify.quick/verify.full with the project's timeoutSecs per step.", &["folder", "command"], vec![
            ("folder", text(REPOSITORY)),
            ("command", text("verify.quick, verify.full, allowed check, or build (git-only local once)")),
        ]),
        _ => return None,
    };
    Some(Declared { purpose, properties: map(&fields), required })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_list_dir_schemas_enforce_pattern_bounds_and_directory_targets() {
        let search = declared("search").expect("search schema");
        let pattern = &search.properties["pattern"];
        assert_eq!(pattern["type"], "string");
        assert_eq!(pattern["minLength"], 3);
        assert_eq!(pattern["maxLength"], 100);
        assert!(pattern["description"].as_str().unwrap().contains("3 to 100"));
        assert!(search.properties["folder"]["description"].as_str().unwrap().contains("directory"));
        assert!(search.properties["folder"]["description"].as_str().unwrap().contains("read_file"));

        let list_dir = declared("list_dir").expect("list_dir schema");
        assert!(list_dir.properties["folder"]["description"].as_str().unwrap().contains("directory"));
        assert!(list_dir.properties["path"]["description"].as_str().unwrap().contains("not a file path"));
    }

    #[test]
    fn read_file_end_line_documents_inclusive_200_line_span() {
        let read_file = declared("read_file").expect("read_file schema");
        let desc = read_file.properties["endLine"]["description"].as_str().unwrap();
        assert!(desc.contains("199"), "expected 199 offset in endLine description: {desc}");
        assert!(desc.contains("200 lines inclusive"), "expected inclusive 200-line bound: {desc}");
        assert!(!desc.contains("at most 200 after"), "off-by-one prose must be gone: {desc}");
    }

    #[test]
    fn dispatch_mission_schema_covers_git_non_git_and_no_commit_folders() {
        let dispatch = declared("dispatch_mission").expect("dispatch_mission schema");
        assert!(dispatch.purpose.contains("no Git") && dispatch.purpose.contains("no commits yet"), "{}", dispatch.purpose);
        let repo_desc = dispatch.properties["repo"]["description"].as_str().unwrap();
        assert!(repo_desc.contains("without commits yet") && repo_desc.contains("without Git"), "{repo_desc}");
        let iso = &dispatch.properties["isolation"];
        assert_eq!(iso["enum"], json!(["worktree", "folder"]));
        let iso_desc = iso["description"].as_str().unwrap();
        assert!(iso_desc.contains("without Git") && iso_desc.contains("without commits yet"), "{iso_desc}");
    }

    #[test]
    fn project_process_offers_to_go_on_with_it_or_to_leave_it_alone() {
        let process = declared("project_process").expect("project_process schema");
        let after = &process.properties["after"];
        assert_eq!(after["enum"], json!(["continue", "leave"]));
        assert!(after["description"].as_str().unwrap().starts_with("continue (default)"), "{after}");
        assert!(!process.required.contains(&"after"), "a call without it goes on, as always");
    }

    #[test]
    fn message_agent_distinguishes_instruction_from_short_direct_text() {
        let msg = declared("message_agent").expect("message_agent schema");
        let inst_desc = msg.properties["instruction"]["description"].as_str().unwrap();
        assert!(inst_desc.contains("tasks") && inst_desc.contains("follow-ups") && inst_desc.contains("never both"), "{inst_desc}");
        let text_desc = msg.properties["text"]["description"].as_str().unwrap();
        assert!(text_desc.contains("ONLY") && text_desc.contains("never with instruction"), "{text_desc}");
    }

    #[test]
    fn terminal_agents_exposes_mission_alias_and_cursors_declare_object_type() {
        let term = declared("terminal_agents").expect("terminal_agents schema");
        assert_eq!(term.properties["mission"]["type"], "string");
        assert_eq!(term.properties["target"]["type"], "string");
        assert_eq!(term.properties["targets"]["type"], "array");
        assert_eq!(term.properties["targets"]["items"]["type"], "string");
        assert_eq!(term.properties["lines"]["type"], "integer");

        let git_st = declared("git_status").expect("git_status schema");
        assert_eq!(git_st.properties["includePrs"]["type"], "boolean");

        for tool in ["session_list", "session_read"] {
            let schema = declared(tool).unwrap_or_else(|| panic!("{tool} schema"));
            let cursor = &schema.properties["cursor"];
            assert_eq!(cursor["type"], "object", "{tool}.cursor must be an object, not a string");
            assert_eq!(cursor["additionalProperties"], true);
        }
    }

    #[test]
    fn cloud_machine_schema_declares_deliver_action_and_typed_parameters() {
        let cm = declared("cloud_machine").expect("cloud_machine schema");
        assert_eq!(cm.required, &["action"]);
        let actions = cm.properties["action"]["enum"].as_array().unwrap();
        for expected in ["deliver", "auth_status", "auth_login", "auth_cancel"] {
            assert!(actions.iter().any(|a| a == expected), "{expected} missing from {actions:?}");
        }
        assert_eq!(cm.properties["provider"]["type"], "string");
        assert_eq!(cm.properties["branches"]["type"], "array");
        assert_eq!(cm.properties["branches"]["items"]["type"], "string");
        assert_eq!(cm.properties["target"]["type"], "string");
        assert_eq!(cm.properties["platforms"]["type"], "array");
        assert_eq!(cm.properties["platforms"]["items"]["enum"], json!(["windows", "linux"]));
        assert_eq!(
            cm.properties["repair_agent"]["enum"],
            json!(["claude", "antigravity", "codex", "gentle-shell", "opencode", "none"])
        );
        assert_eq!(cm.properties["max_repairs"]["type"], "integer");
        for flag in ["deliver_binaries", "install_binaries", "integrate_target", "cleanup_worktrees", "windows"] {
            assert_eq!(cm.properties[flag]["type"], "boolean", "{flag}");
        }
        assert_eq!(cm.properties["mode"]["enum"], json!(["auto", "script"]));
    }

    #[test]
    fn chat_history_query_and_session_list_source_clarify_matching_and_defaults() {
        let history = declared("chat_history").expect("chat_history schema");
        let query_desc = history.properties["query"]["description"].as_str().unwrap();
        assert!(query_desc.contains("words"), "chat_history.query should document word matching: {query_desc}");
        assert!(!query_desc.starts_with("Optional literal fragment"), "should not imply strictly contiguous literal only: {query_desc}");

        let list = declared("session_list").expect("session_list schema");
        let source_desc = list.properties["source"]["description"].as_str().unwrap();
        for expected in ["pi", "claude", "codex", "agy", "opencode"] {
            assert!(source_desc.contains(expected), "session_list.source missing `{expected}`: {source_desc}");
        }
    }

    #[test]
    fn everyday_tool_schemas_document_search_path_local_git_default_pc_status_and_local_stop() {
        let search = declared("search").expect("search schema");
        assert_eq!(search.properties["path"]["type"], "string");
        assert!(!search.required.contains(&"path"));

        let git_st = declared("git_status").expect("git_status schema");
        let prs_desc = git_st.properties["includePrs"]["description"].as_str().unwrap();
        assert!(prs_desc.contains("default false"), "{prs_desc}");

        let pc = declared("pc_status").expect("pc_status schema");
        assert!(pc.purpose.contains("rendimiento") && pc.purpose.contains("run_operation"), "{}", pc.purpose);

        let stop = declared("stop_agent").expect("stop_agent schema");
        assert!(stop.purpose.contains("LOCAL") && stop.purpose.contains("cloud_machine"), "{}", stop.purpose);
    }
}
