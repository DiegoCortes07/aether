//! The world model: what AETHER knows at the start of every turn without being told.
//!
//! One compact text, rebuilt each turn from what Radar already observes. It is DATA (events can be
//! forged by any local process), so the prompt marks it as untrusted and no tool is ever triggered by
//! its contents. Sizes are bounded so the prompt always fits the provider's input limit.
use super::ambient::Ambient;
use crate::assistant::{self, fmt_utc};
use crate::assistant::actions::{targets, Terminals};
use crate::model::{AgentEvent, Kind, Status};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use crate::monitor::Alert;
use crate::persistence::{AuditEntry, AutonomySettings, ProjectMemory};
use crate::terminal::protocol::{ProgramInfo, SessionInfo};

const WORLD_CHARS: usize = 9_000;
const MAX_TERMINALS: usize = 12;
const MAX_ALERTS: usize = 8;
const MAX_PROJECTS: usize = super::ambient::MAX_PROJECT_MEMORIES;
const MAX_EDITED_FILES: usize = 5;
const WORLD_TRUNCATED_NOTICE: &str = "\n[World truncated: limit reached; use session_list, agent_status, or list_projects for omitted details]";

/// Compact RAM mission metadata passed into `<world>` so live mission sessions inline
/// their recorded objective directly instead of prompting extra `agent_tree`/`mission_status` rounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorldMissionHint {
    pub id: String,
    pub slug: String,
    pub objective: String,
}

/// Append volatile per-turn UI/purpose context at the tail of `<world>` instead of
/// prepending at byte 0, keeping the static + semi-stable prefix KV-cacheable across turns.
pub(crate) fn append_volatile_tail(
    world: &mut String,
    ui_hint: Option<&str>,
    view: Option<&super::visible_context::ChatView>,
    purpose: Option<&str>,
) {
    let ensure_nl = |s: &mut String| {
        if !s.is_empty() && !s.ends_with('\n') {
            s.push('\n');
        }
    };
    if let Some(purpose) = purpose.filter(|p| !p.is_empty()) {
        ensure_nl(world);
        world.push_str(purpose);
    }
    if let Some(view) = view {
        view.append_to(world);
    }
    if let Some(hint) = ui_hint.filter(|h| !h.is_empty()) {
        ensure_nl(world);
        world.push_str(hint);
    }
}

/// Discovery polls host, links and digests independently of this event ring.
/// A recently answered poll can still carry a backlog or only old activity.
pub(super) fn event_pulse(events: &[AgentEvent], now: u64, progress: Option<crate::store::MirrorProgress>) -> String {
    // Every turn pays for this line. That session_read may hold newer evidence is said under «Observation limits».
    let link = match progress {
        None => String::new(),
        Some(p) if !p.live || p.last_ok_ms.is_none_or(|at| now.saturating_sub(at) > crate::store::MIRROR_STALE_MS) => "Event mirror: stale or incomplete; ".to_owned(),
        Some(p) if p.behind > 0 => format!("Event mirror: catching up ({} pending); ", p.behind),
        Some(_) => "Event mirror: caught up; ".to_owned(),
    };
    let own = assistant::inference_sessions(events);
    let newest = events.iter().filter(|e| !own.contains(e.session_id.as_str()) && !assistant::pi_metadata(e))
        .map(|e| e.ts).filter(|at| *at <= now).max();
    let last = newest.map_or_else(|| "sin datos".to_owned(), |ts| {
        let age = if now - ts > 5 * 60_000 { "stale" } else { "recent" };
        format!("{age} · {}", fmt_utc(ts))
    });
    format!("{link}Last activity: {last}\n\n")
}

#[cfg(test)]
#[path = "world_tests.rs"]
mod world_tests;

pub struct WorldInput<'a> {
    pub events: &'a [AgentEvent],
    pub terminals: &'a [SessionInfo],
    pub programs: &'a [ProgramInfo],
    pub alerts: &'a [Alert],
    pub settings: AutonomySettings,
    /// How free this chat is (`Aether::freedom_of_turn`); `None` in a supervised host, where the switches decide.
    pub freedom: Option<&'a str>,
    pub roots: &'a [String],
    pub audit: &'a [AuditEntry],
    pub memory: &'a [ProjectMemory],
    /// Provider-reported quota, already bounded and labelled with source and confidence.
    pub quota: &'a str,
    pub now: u64,
}

fn cap(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

fn cap_world(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let notice_chars = WORLD_TRUNCATED_NOTICE.chars().count();
    if max <= notice_chars {
        return WORLD_TRUNCATED_NOTICE.chars().take(max).collect();
    }
    let keep = max - notice_chars;
    let head: String = s.chars().take(keep).collect();
    format!("{head}{WORLD_TRUNCATED_NOTICE}")
}

/// A session id as the model must copy it back into `session_read`: whole, not run through `line` (which would mask a UUID as
/// a token). Only id characters pass, so a forged id cannot carry text; anything else is left out and the short tag stands alone.
fn id_text(id: &str) -> Option<&str> {
    let id_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':');
    (!id.is_empty() && id.len() <= 120 && id.chars().all(id_char)).then_some(id)
}

/// One line of text that may have been written by another process: no line breaks, no credentials.
fn line(s: &str, max: usize) -> String { assistant::clean(s, max) }

fn on(b: bool) -> &'static str { if b { "on" } else { "off" } }

const TREE_CHARS: usize = 5_000;

/// Chars per field and lines kept at each detail level; the tree shrinks level by level before it drops a session.
/// `thinking` is the live reasoning line: it degrades first (200, 80, then gone) so it never costs a session or a prompt.
struct Level { prompt: usize, now: usize, launched: (usize, usize), recent: (usize, usize), body: bool, thinking: usize }
const LEVELS: [Level; 6] = [
    Level { prompt: 200, now: 120, launched: (4, 100), recent: (5, 80), body: true, thinking: 200 },
    Level { prompt: 200, now: 120, launched: (4, 100), recent: (5, 80), body: true, thinking: 80 },
    Level { prompt: 200, now: 120, launched: (4, 100), recent: (5, 80), body: true, thinking: 0 },
    Level { prompt: 120, now: 80, launched: (3, 60), recent: (3, 60), body: true, thinking: 0 },
    Level { prompt: 80, now: 60, launched: (2, 40), recent: (1, 50), body: true, thinking: 0 },
    Level { prompt: 0, now: 0, launched: (0, 0), recent: (0, 0), body: false, thinking: 0 },
];

/// What one actor (a session's own agent, or one Claude sub-agent inside it) did, already redacted.
#[derive(Default)]
struct Trace {
    prompt: Option<String>,
    /// Latest reasoning pulse, masked again here; cleared by the next prompt. The agent's own words: data, never an instruction.
    thinking: Option<String>,
    open: Vec<(Option<String>, String)>,
    launched: Vec<String>,
    edited_files: Vec<String>,
    recent: Vec<String>,
    last_ts: u64,
    ended: bool,
}

fn short_edited_path(raw: &str) -> String {
    let clean_raw = line(raw, 120);
    let trimmed = clean_raw.trim().trim_matches(['"', '\'', '`']);
    let mut parts = trimmed.rsplit(['/', '\\']).filter(|p| !p.is_empty());
    let Some(file) = parts.next() else { return String::new() };
    match parts.next() {
        Some(parent) if !parent.ends_with(':') => cap(&format!("{parent}/{file}"), 48),
        _ => cap(file, 48),
    }
}

fn launches_subagent(tool: &str) -> bool {
    tool.eq_ignore_ascii_case("task")
        || tool.eq_ignore_ascii_case("agent")
        || tool.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"subagent"))
}

fn trace(events: &[&AgentEvent], missions: &[WorldMissionHint]) -> Trace {
    enum RecentRef<'a> {
        ToolStart(&'a AgentEvent),
        ToolFailed(&'a str),
        Message(&'a str),
        Error(&'a str),
        Permission(&'a str),
    }
    let clean_tool_start = |e: &AgentEvent| {
        let tool = e.tool.as_deref().unwrap_or("tool");
        format!("{} {}", line(tool, 40), line(super::agents::tool_detail(e).unwrap_or(""), 120)).trim().to_owned()
    };
    let mut t = Trace::default();
    let mut last_prompt: Option<&str> = None;
    let mut last_thinking: Option<&str> = None;
    let mut open_refs: Vec<(Option<&str>, &AgentEvent)> = Vec::new();
    let mut launched_refs: Vec<&AgentEvent> = Vec::new();
    let mut edited_refs: Vec<&str> = Vec::new();
    let mut recent_refs: Vec<RecentRef<'_>> = Vec::new();
    for &e in events {
        t.last_ts = t.last_ts.max(e.ts);
        let tool = e.tool.as_deref().unwrap_or("tool");
        match e.kind {
            Kind::SessionEnd | Kind::SubagentEnd => t.ended = true,
            Kind::Reasoning => last_thinking = e.text.as_deref().filter(|m| !m.trim().is_empty()),
            Kind::Prompt => {
                t.ended = false;
                last_thinking = None;
                if let Some(p) = e.text.as_deref().or(e.detail.as_deref()) { last_prompt = Some(p); }
            }
            Kind::ToolStart => {
                t.ended = false;
                open_refs.push((e.call_id.as_deref(), e));
                if launches_subagent(tool) { launched_refs.push(e); }
                if super::agents::is_edit(tool) {
                    if let Some(detail) = super::agents::tool_detail(e).map(str::trim).filter(|s| !s.is_empty()) {
                        edited_refs.push(detail);
                    }
                }
                recent_refs.push(RecentRef::ToolStart(e));
            }
            Kind::ToolEnd => {
                match e.call_id.as_deref().and_then(|c| open_refs.iter().rposition(|(id, _)| *id == Some(c))) {
                    Some(i) => { open_refs.remove(i); }
                    None => { open_refs.pop(); }
                }
                if e.status == Some(Status::Error) { recent_refs.push(RecentRef::ToolFailed(tool)); }
            }
            Kind::TurnEnd => open_refs.clear(),
            Kind::Message => if let Some(m) = e.text.as_deref().filter(|m| !m.trim().is_empty()) { recent_refs.push(RecentRef::Message(m)); },
            Kind::Error => recent_refs.push(RecentRef::Error(e.text.as_deref().or(e.detail.as_deref()).unwrap_or(""))),
            Kind::PermissionRequest => recent_refs.push(RecentRef::Permission(tool)),
            _ => {}
        }
    }
    // Redact only the entries that `render` can actually display (at most 1 open, 4 launched, 5 recent, 1 prompt, 1 thinking).
    if let Some(p) = last_prompt {
        // AETHER's pointer to a mission's handoff is no prompt to show, and its path is nobody's business.
        t.prompt = Some(match super::agents::handoff_mission(p) {
            Some(id) => match missions.iter().find(|m| m.id == id && !m.objective.trim().is_empty()) {
                Some(m) => {
                    let slug = line(&m.slug, 40);
                    let obj = line(&m.objective, 180);
                    if slug.is_empty() {
                        format!("misión {id}: {obj}")
                    } else {
                        format!("misión {slug} ({id}): {obj}")
                    }
                }
                None => format!("handoff de la misión {id} (su objetivo y su motivo: agent_tree y mission_status)"),
            },
            None => line(p, 200),
        });
    }
    t.thinking = last_thinking.map(|m| line(m, 240));
    if let Some((call_id, e)) = open_refs.last() {
        t.open.push((call_id.map(str::to_owned), clean_tool_start(e)));
    }
    let keep_launched = LEVELS[0].launched.0;
    let skip_launched = launched_refs.len().saturating_sub(keep_launched);
    t.launched = launched_refs[skip_launched..].iter().map(|e| clean_tool_start(e)).collect();
    if !edited_refs.is_empty() {
        let mut seen_edited = HashSet::new();
        let mut newest = Vec::with_capacity(MAX_EDITED_FILES);
        for raw in edited_refs.into_iter().rev() {
            let short = short_edited_path(raw);
            if !short.is_empty() && seen_edited.insert(short.clone()) {
                newest.push(short);
                if newest.len() == MAX_EDITED_FILES { break; }
            }
        }
        newest.reverse();
        t.edited_files = newest;
    }
    let keep_recent = LEVELS[0].recent.0;
    let skip_recent = recent_refs.len().saturating_sub(keep_recent);
    t.recent = recent_refs[skip_recent..].iter().map(|r| match r {
        RecentRef::ToolStart(e) => clean_tool_start(e),
        RecentRef::ToolFailed(tool) => format!("{} failed", line(tool, 40)),
        RecentRef::Message(m) => format!("said: {}", line(m, 80)),
        RecentRef::Error(d) => format!("error: {}", line(d, 80)),
        RecentRef::Permission(tool) => format!("waiting permission: {}", line(tool, 40)),
    }).collect();
    t
}

struct Node {
    head: String,
    compact_head: String,
    live: bool,
    last: u64,
    trace: Trace,
    children: Vec<Node>,
}

fn append_bounded(out: &mut String, chars: &mut usize, budget: usize, write: impl FnOnce(&mut String)) -> bool {
    let start = out.len();
    write(out);
    *chars += out[start..].chars().count();
    *chars <= budget
}

impl Node {
    fn any_live(&self) -> bool { self.live || self.children.iter().any(Node::any_live) }
    fn any_thinking(&self) -> bool { (self.live && self.trace.thinking.is_some()) || self.children.iter().any(Node::any_thinking) }
    fn count(&self) -> usize { 1 + self.children.iter().map(Node::count).sum::<usize>() }
    fn live_count(&self) -> usize { self.live as usize + self.children.iter().map(Node::live_count).sum::<usize>() }

    fn priority(&self) -> (bool, std::cmp::Reverse<u64>) {
        let own = (!self.live, std::cmp::Reverse(self.last));
        self.children.iter().map(Node::priority).fold(own, std::cmp::min)
    }

    /// Only live nodes of a live tree get their body; everything else is one compact line.
    /// Stops early and returns `false` as soon as the accumulated char count exceeds `budget`.
    fn render_bounded(&self, out: &mut String, chars: &mut usize, budget: usize, depth: usize, level: &Level, detailed: bool) -> bool {
        let pad = "  ".repeat(depth);
        let full = detailed && level.body && self.live;
        let head = if detailed && level.body { &self.head } else { &self.compact_head };
        if !append_bounded(out, chars, budget, |s| { let _ = writeln!(s, "{pad}- {head}"); }) {
            return false;
        }
        if full {
            let t = &self.trace;
            if let Some(p) = &t.prompt {
                if !append_bounded(out, chars, budget, |s| { let _ = writeln!(s, "{pad}  prompt: {}", cap(p, level.prompt)); }) {
                    return false;
                }
            }
            if let Some((_, now)) = t.open.last() {
                if !append_bounded(out, chars, budget, |s| { let _ = writeln!(s, "{pad}  now: {}", cap(now, level.now)); }) {
                    return false;
                }
            }
            if let Some(th) = t.thinking.as_ref().filter(|_| level.thinking > 0) {
                if !append_bounded(out, chars, budget, |s| { let _ = writeln!(s, "{pad}  thinking: {}", cap(th, level.thinking)); }) {
                    return false;
                }
            }
            if level.launched.0 > 0 && !t.launched.is_empty() {
                let skip = t.launched.len().saturating_sub(level.launched.0);
                if !append_bounded(out, chars, budget, |s| {
                    s.push_str(&pad);
                    s.push_str("  launched subagents: ");
                    for (i, l) in t.launched[skip..].iter().enumerate() {
                        if i > 0 { s.push_str("; "); }
                        s.push_str(&cap(l, level.launched.1));
                    }
                    s.push('\n');
                }) {
                    return false;
                }
            }
            if level.recent.0 > 0 && !t.edited_files.is_empty() {
                if !append_bounded(out, chars, budget, |s| {
                    s.push_str(&pad);
                    s.push_str("  edited: ");
                    for (i, f) in t.edited_files.iter().enumerate() {
                        if i > 0 { s.push_str(", "); }
                        s.push_str(f);
                    }
                    s.push('\n');
                }) {
                    return false;
                }
            }
            if level.recent.0 > 0 && !t.recent.is_empty() {
                let skip = t.recent.len().saturating_sub(level.recent.0);
                if !append_bounded(out, chars, budget, |s| {
                    s.push_str(&pad);
                    s.push_str("  recent: ");
                    for (i, l) in t.recent[skip..].iter().enumerate() {
                        if i > 0 { s.push_str(" → "); }
                        s.push_str(&cap(l, level.recent.1));
                    }
                    s.push('\n');
                }) {
                    return false;
                }
            }
        }
        for c in &self.children {
            if !c.render_bounded(out, chars, budget, depth + 1, level, detailed) {
                return false;
            }
        }
        true
    }
}

/// When even compact families overflow, pick the most recent activity across
/// the forest, paying for each ancestor once. Emit in tree order, never an
/// orphan or a partial line. One oversized family must not hide every root.
fn compact_tree(roots: &[Node], mut budget: usize, out: &mut String) -> usize {
    let mut stack: Vec<_> = roots.iter().rev().map(|n| (n, 0usize, None::<usize>)).collect();
    let mut flat = Vec::new();
    while let Some((node, depth, parent)) = stack.pop() {
        let index = flat.len();
        flat.push((node, depth, parent, depth * 2 + 3 + node.compact_head.chars().count()));
        stack.extend(node.children.iter().rev().map(|c| (c, depth + 1, Some(index))));
    }
    let mut order: Vec<_> = (0..flat.len()).collect();
    order.sort_by_key(|&i| (!flat[i].0.live, std::cmp::Reverse(flat[i].0.last)));
    let mut keep = vec![false; flat.len()];
    let mut path = Vec::new();
    for index in order {
        path.clear();
        let mut cost = 0;
        let mut next = Some(index);
        while let Some(i) = next {
            if keep[i] { break; }
            cost += flat[i].3;
            path.push(i);
            next = flat[i].2;
        }
        if cost > budget { continue; }
        budget -= cost;
        for &i in &path { keep[i] = true; }
    }
    let mut hidden = 0;
    for ((node, depth, _, _), show) in flat.into_iter().zip(keep) {
        if show {
            out.push_str(&format!("{}- {}\n", "  ".repeat(depth), node.compact_head));
        } else {
            hidden += 1;
        }
    }
    hidden
}

/// The session tree: orchestrators with their subagents nested, live ones in detail, the rest compact.
/// Detail shrinks before sessions are dropped; whatever is still cut is counted.
fn session_tree(
    events: &[AgentEvent],
    rows: &[assistant::SessionRow],
    terminals: &[SessionInfo],
    now: u64,
    waits: &[super::live_wait::Signal],
    scope: &Ambient,
    missions: &[WorldMissionHint],
) -> String {
    let rows: Vec<_> = rows.iter().filter(|r| scope.includes(&r.id)).collect();
    let ids: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let parents: HashMap<&str, &str> = rows.iter().filter_map(|r| r.parent.as_deref().filter(|p| ids.contains(p) && *p != r.id).map(|p| (r.id.as_str(), p))).collect();
    // Depth through known parents; a cycle never settles, so its members stay roots.
    let depth = |id: &str| { let (mut d, mut cur) = (0, id); while let Some(p) = parents.get(cur) { d += 1; cur = p; if d > 8 { return None; } } Some(d) };
    let mut linked_term: HashMap<&str, String> = HashMap::new();
    for term in terminals.iter().filter(|t| t.alive) {
        let Some(tid) = id_text(&term.id) else { continue };
        let tref = format!("t-{tid}");
        if let Some(sid) = term.linked_session_id.as_deref().filter(|s| !s.is_empty()) {
            linked_term.entry(sid).or_insert_with(|| tref.clone());
            let bare = sid.rsplit(':').next().unwrap_or(sid);
            linked_term.entry(bare).or_insert_with(|| tref.clone());
        }
        for a in &term.agents {
            if let Some(sid) = a.session_id.as_deref().filter(|s| !s.is_empty()) {
                linked_term.entry(sid).or_insert_with(|| tref.clone());
                let bare = sid.rsplit(':').next().unwrap_or(sid);
                linked_term.entry(bare).or_insert_with(|| tref.clone());
            }
        }
    }
    let mut by_session: HashMap<&str, Vec<&AgentEvent>> = HashMap::new();
    for e in events.iter().filter(|e| scope.includes(&e.session_id)) {
        by_session.entry(e.session_id.as_str()).or_default().push(e);
    }
    let mut nodes: HashMap<String, Node> = HashMap::new();
    for &r in &rows {
        let mut evs = by_session.remove(r.id.as_str()).unwrap_or_default();
        evs.sort_by_key(|e| e.ts);
        // Gentle Shell child sessions carry the task id on their own events.
        // Don't invent a second, apparently live Claude actor for that id.
        let own = super::agents::own_events(r.parent.is_some(), &evs);
        let mut t = trace(&own, missions);
        let waiting = super::live_wait::for_session(waits, r);
        if waiting.is_some() {
            // A requested command is not necessarily executing.
            t.open.clear();
            t.thinking = None;
        }
        let live = waiting.is_some() || r.live_at(now);
        let state = match (waiting, r.state) {
            (Some(need), _) => need.inferred(),
            (_, "working" | "running-tool" | "waiting-permission" | "waiting-answer") if !live => "observation_lost",
            (_, "running-tool") if t.open.is_empty() => "working",
            (_, state) => state,
        };
        let who = assistant::short_session(&r.id);
        let tag = match id_text(&r.id) { Some(id) => format!("{who} [id: {id}]"), None => who.clone() };
        let agent = format!("{}/{}", line(&r.agent, 20), line(r.source.as_deref().unwrap_or("native"), 24));
        let project = r.project.as_deref().map(|p| line(assistant::base_name(p), 40)).unwrap_or_else(|| "project unknown".into());
        let model = r.model.as_deref().map(|m| line(m, 40)).unwrap_or_else(|| "model unknown".into());
        let role = match parents.get(r.id.as_str()) { Some(p) => format!(" (subagent of {})", assistant::short_session(p)), None => String::new() };
        let term_part = if live {
            linked_term
                .get(r.id.as_str())
                .or_else(|| linked_term.get(r.id.rsplit(':').next().unwrap_or(&r.id)))
                .map(|tr| format!(" · term {tr}"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut actors: Vec<(&str, Vec<&AgentEvent>)> = Vec::new();
        for e in evs.iter().copied().filter(|e| r.parent.is_none() && e.parent_session_id.is_none() && e.actor_id.is_some()) {
            let id = e.actor_id.as_deref().unwrap_or_default();
            match actors.iter_mut().find(|(a, _)| *a == id) { Some((_, v)) => v.push(e), None => actors.push((id, vec![e])) }
        }
        let children = actors.into_iter().map(|(id, aev)| {
            let at = trace(&aev, missions);
            let kind = line(aev.iter().find_map(|e| e.actor.as_deref()).unwrap_or("subagent"), 30);
            let live = !at.ended && now.saturating_sub(at.last_ts) <= assistant::LIVE_WINDOW_MS;
            let st = if live { "working" } else if at.ended { "ended" } else { "observation_lost" };
            // The whole actor id: `session_read` matches `actorId` exactly, so a cut one reads nothing.
            let shown = id_text(id).map_or_else(|| line(id, 12), str::to_owned);
            Node {
                head: format!("{kind} {} (Claude subagent of {who}) · {st} · last {}", shown, fmt_utc(at.last_ts)),
                compact_head: format!("{kind} {} (Claude subagent of {who}) · {st}", shown),
                live, last: at.last_ts, trace: at, children: vec![],
            }
        }).collect();
        nodes.insert(r.id.clone(), Node {
            head: format!("{tag}{role} {agent} · {project} · {model} · {state}{term_part} · started {} · last {}", fmt_utc(r.first_ts), fmt_utc(r.last_ts)),
            compact_head: format!("{tag}{role} {agent} · {project} · {state} · last {}", fmt_utc(r.last_ts)),
            live, last: r.last_ts, trace: t, children,
        });
    }
    // Deepest first, so a child is already complete when it joins its parent.
    let mut by_depth: Vec<(usize, &str)> = rows.iter().filter_map(|r| depth(&r.id).filter(|d| *d > 0).map(|d| (d, r.id.as_str()))).collect();
    by_depth.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
    for (_, id) in by_depth {
        if let (Some(n), Some(p)) = (nodes.remove(id), parents.get(id)) {
            match nodes.get_mut(*p) { Some(parent) => parent.children.push(n), None => { nodes.insert(id.to_owned(), n); } }
        }
    }
    let mut roots: Vec<Node> = rows.iter().filter_map(|r| nodes.remove(&r.id)).collect();
    roots.sort_by_cached_key(Node::priority);
    let total: usize = roots.iter().map(Node::count).sum();
    let live_count: usize = roots.iter().map(Node::live_count).sum();
    let mut out = format!("Session tree ({live_count} live of {total} seen; tags are ID suffixes, NOT names; use full [id: …] as sessionId for session_read)\n");
    let budget = TREE_CHARS.saturating_sub(out.chars().count() + 120);
    let any_thinking = roots.iter().any(Node::any_thinking);
    let mut body = String::new();
    for (idx, level) in LEVELS.iter().enumerate() {
        // LEVELS[0..=2] differ only in `thinking`; when no live node has thinking, levels 1 and 2 are identical to 0.
        if !any_thinking && matches!(idx, 1 | 2) { continue; }
        body.clear();
        let mut chars = 0usize;
        let mut fits = true;
        for n in &roots {
            if !n.render_bounded(&mut body, &mut chars, budget, 0, level, n.any_live()) {
                fits = false;
                break;
            }
        }
        if fits {
            out.push_str(&body);
            return out;
        }
    }
    let hidden = compact_tree(&roots, budget, &mut out);
    out.push_str(&format!("(+{hidden} more sessions not shown: World limit reached; ask session_list for the rest)\n"));
    out
}

/// Whose quota Gentle Shell sessions use; empty when the window has none. The per-harness matrix lives in source_coverage.
fn coverage_section_from_rows(has_gentle: bool, rows: &[assistant::SessionRow]) -> String {
    if !has_gentle { return String::new(); }
    let agents: Vec<crate::model::Agent> = rows.iter()
        .filter(|r| r.source.as_deref() == Some(crate::pi_session::SOURCE))
        .filter_map(|r| serde_json::from_value(serde_json::Value::String(r.agent.clone())).ok())
        .collect();
    format!("{}\n\n", super::quota::gentle_shell_quota(&agents))
}

/// Same waiting-permission semantics as `assistant::waiting_sessions`, reusing `rows` to avoid
/// recomputing `inference_sessions` and short-circuiting when no permission request is present.
#[cfg(test)]
fn waiting_sessions_from_rows(events: &[AgentEvent], rows: &[assistant::SessionRow]) -> Vec<String> {
    if !events.iter().any(|e| e.kind == Kind::PermissionRequest) {
        return Vec::new();
    }
    let visible: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut last: HashMap<&str, (u64, Kind)> = HashMap::new();
    for e in events {
        if !visible.contains(e.session_id.as_str()) { continue; }
        let entry = last.entry(e.session_id.as_str()).or_insert((e.ts, e.kind));
        if e.ts >= entry.0 { *entry = (e.ts, e.kind); }
    }
    rows.iter()
        .filter(|r| last.get(r.id.as_str()).is_some_and(|(_, k)| *k == Kind::PermissionRequest))
        .map(|r| r.id.clone())
        .collect()
}

/// The text put in front of the model at every turn.
pub fn world_text(w: &WorldInput) -> String {
    world_with_waits(w, &[])
}

pub(super) fn world_with_waits(w: &WorldInput, waits: &[super::live_wait::Signal]) -> String {
    world_with_waits_and_rows(w, waits, None, &Ambient::Overview)
}

pub(super) fn world_with_waits_and_rows(w: &WorldInput, waits: &[super::live_wait::Signal], precomputed_rows: Option<&[assistant::SessionRow]>, scope: &Ambient) -> String {
    world_with_events_and_rows_tuned(w, waits, precomputed_rows, scope, &[], false)
}

/// Ordered strictly static → semi-stable → volatile tail so prompt KV prefixes stay byte-identical
/// across turns while keeping priority alerts and remembered project facts ahead of the session tree.
pub(crate) fn world_with_events_and_rows_tuned(
    w: &WorldInput,
    waits: &[super::live_wait::Signal],
    precomputed_rows: Option<&[assistant::SessionRow]>,
    scope: &Ambient,
    missions: &[WorldMissionHint],
    omit_static_boilerplate: bool,
) -> String {
    let s = w.settings.effective();
    let mut out = if let Some(freedom) = w.freedom { format!("## What you may do alone (as the gates answer now; the user reads the same)\n{freedom}\n\n") } else { format!(
        "## What you may do alone (user switches)\nmaster {} | investigate {} | proactive {} | simple messages {} | start agents {} | stop terminals {} | create projects {}\nAnything else waits for the user's yes in the chat.\n\n",
        on(w.settings.enabled), on(s.investigate), on(s.proactive), on(s.auto_message), on(s.auto_spawn), on(s.auto_kill), on(s.auto_create),
    ) };
    if !omit_static_boilerplate {
        out.push_str("## Working roots (you may create folders, projects and agents inside them)\n");
        if w.roots.is_empty() { out.push_str("(none)\n"); }
        for r in w.roots { out.push_str(&format!("- {}\n", line(r, 200))); }
        out.push('\n');
        out.push_str("## Programs you can start\n");
        let progs: Vec<String> = w.programs.iter().filter(|p| p.available && p.id != "shell" && p.id != "test-shell").map(|p| format!("{} ({})", line(&p.id, 30), line(&p.label, 30))).collect();
        // Observed unavailable rows are negative facts, not missing discovery data.
        out.push_str(&if w.programs.is_empty() { "sin datos de programas disponibles en esta instantánea.\n\n".to_owned() }
            else if progs.is_empty() { "(none available)\n\n".to_owned() }
            else { format!("{}\n\n", progs.join(", ")) });
        out.push_str("## Observation limits\nWorld/Hilo summarize the captured observation window, not lifetime history: unobserved means sin datos, not zero activity. source_coverage has capabilities and per-harness live coverage; session_list/session_read, retained or newer evidence; external terminal buffers are not attached.\n\n");
    }
    if !w.memory.is_empty() {
        out.push_str("## Remembered about projects\n");
        for m in w.memory.iter().take(MAX_PROJECTS) {
            out.push_str(&format!("- {}: {}\n", line(&m.project_key, 80), line(&m.summary, 200)));
        }
        if w.memory.len() > MAX_PROJECTS {
            let _ = writeln!(out, "(+{} more remembered projects not shown)", w.memory.len() - MAX_PROJECTS);
        }
        out.push('\n');
    }
    let owned_rows;
    let rows: &[assistant::SessionRow] = match precomputed_rows {
        Some(rows) => rows,
        None => {
            owned_rows = if w.events.is_empty() { Vec::new() } else { assistant::session_rows(w.events) };
            &owned_rows
        }
    };
    let has_gentle = w.events.iter().any(|e| e.source.as_deref() == Some(crate::pi_session::SOURCE));
    out.push_str("## Open alerts\n");
    if w.alerts.is_empty() { out.push_str("(none)\n"); }
    for a in w.alerts.iter().take(MAX_ALERTS) {
        let sessions: Vec<String> = a.sessions.iter().map(|s| assistant::short_session(s)).collect();
        out.push_str(&format!("- {:?} on {} (agent {})", a.kind, sessions.join(" + "), line(&a.agent, 20)));
        if let Some(d) = a.detail() { out.push_str(&format!(": {d}")); }
        out.push('\n');
    }
    if w.alerts.len() > MAX_ALERTS {
        let _ = writeln!(out, "(+{} more open alerts not shown)", w.alerts.len() - MAX_ALERTS);
    }
    out.push('\n');
    out.push_str(&coverage_section_from_rows(has_gentle, rows));
    out.push_str("## Agents and sessions\n");
    if w.events.is_empty() {out.push_str("sin datos: no captured agent events in this observation window.\n");}
    else {
        if !scope.overview() {
            let _ = writeln!(out, "Topic view: {} sessions observed. Only relevant details shown; omitted does not mean idle. Use agent_status or session_list for more.", rows.len());
            let questions: Vec<_> = rows.iter().filter(|r| r.live_at(w.now) && r.state == "waiting-answer" && !scope.includes(&r.id))
                .map(|r| line(&assistant::short_session(&r.id), 8)).collect();
            if !questions.is_empty() { let _ = writeln!(out, "Other sessions waiting for an answer: {}", questions.join(", ")); }
        }
        if scope.has_detail() {
            out.push_str(&session_tree(w.events, rows, w.terminals, w.now, waits, scope, missions));
        }
        if has_gentle && scope.has_detail() {
            out.push_str("Note: source=gentle-shell is the Gentle Shell/Pi harness, whatever its agent says: read those sessions with source \"pi\" (or \"gentle-shell\"), never the native codex or claude store.\n");
        }
    }
    let tags: Vec<_> = rows.iter().filter(|r| r.live_at(w.now) && r.state == "waiting-permission")
        .map(|r| line(&assistant::short_session(&r.id), 8)).collect();
    if !tags.is_empty() {
        out.push_str(&format!("Waiting at their own permission prompt (never type into them): {}\n", tags.join(", ")));
    }
    out.push('\n');
    out.push_str("## Terminals Radar hosts (use the ref as target)\n");
    let mut t = targets(w.terminals);
    let wait = |id: &str| waits.iter().find(|s| s.source.hosted == id).map(|s| s.prompt.need);
    t.sort_by_key(|t| (wait(&t.hosted_id).is_none(), !scope.includes_project(&t.cwd)));
    if t.is_empty() {
        out.push_str("sin datos de terminales alojadas en esta instantánea; no informa de terminales externas.\n");
    } else if scope.overview() {
        for term in t.iter().take(MAX_TERMINALS) {
            let status = match wait(&term.hosted_id) {
                Some(need) => format!("{}; possible dialog, never type into it", need.inferred()),
                None if term.owner.is_some() => "can receive text and be stopped".into(),
                None => "can only be stopped".into(),
            };
            out.push_str(&format!("- {}: {} · {} ({status})\n", term.reference, line(&term.agent, 30), line(&term.cwd, 80)));
        }
        if t.len() > MAX_TERMINALS {
            let _ = writeln!(out, "(+{} more hosted terminals not shown)", t.len() - MAX_TERMINALS);
        }
    } else {
        let mut other_projects = 0usize;
        let mut matching_total = 0usize;
        for term in &t {
            let waiting = wait(&term.hosted_id);
            if scope.includes_project(&term.cwd) || waiting.is_some() {
                if matching_total < MAX_TERMINALS {
                    let status = match waiting {
                        Some(need) => format!("{}; possible dialog, never type into it", need.inferred()),
                        None if term.owner.is_some() => "can receive text and be stopped".into(),
                        None => "can only be stopped".into(),
                    };
                    out.push_str(&format!("- {}: {} · {} ({status})\n", term.reference, line(&term.agent, 30), line(&term.cwd, 80)));
                }
                matching_total += 1;
            } else {
                other_projects += 1;
            }
        }
        if matching_total > MAX_TERMINALS {
            let _ = writeln!(out, "(+{} more hosted terminals not shown)", matching_total - MAX_TERMINALS);
        }
        if other_projects > 0 {
            let _ = writeln!(out, "(+{other_projects} hosted terminals in other projects)");
        }
    }
    out.push('\n');
    if scope.overview() {
        out.push_str("## What you did recently (audit)\n");
        if w.audit.is_empty() { out.push_str("(nothing yet)\n"); }
        for a in w.audit.iter().take(6) {
            out.push_str(&format!("- {} {} {}\n", fmt_utc(a.timestamp), line(&a.action_kind, 30), line(&a.execution_status, 20)));
        }
        out.push('\n');
    }
    // Volatile tail: provider quota and current clock sit at the end so static/semi-stable prefixes stay KV-cacheable.
    if !w.quota.is_empty() {
        out.push_str(w.quota);
        if !w.quota.ends_with('\n') { out.push('\n'); }
        out.push('\n');
    }
    let _ = writeln!(out, "## Now\n{}\n", fmt_utc(w.now));
    cap_world(&out, WORLD_CHARS)
}

/// Programs and terminals as the host reports them right now (empty when it is not running).
pub fn host_snapshot(term: Option<&dyn Terminals>) -> (Vec<SessionInfo>, Vec<ProgramInfo>) {
    match term {
        Some(t) => (t.list().unwrap_or_default(), t.programs().unwrap_or_default()),
        None => (vec![], vec![]),
    }
}

#[cfg(test)]
mod opencode_world_tests {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind, Status};

    #[test]
    fn opencode_open_shell_command_and_subagent_appear_in_world_session_tree() {
        let now = 10_000;
        let mut p = AgentEvent::new(Agent::Opencode, "opencode:root", now - 2_000, Kind::Prompt);
        p.source = Some("OpenCode CLI".into());
        p.text = Some("Arregla scroll".into());
        let mut t = AgentEvent::new(Agent::Opencode, "opencode:root", now - 1_000, Kind::ToolStart);
        t.source = Some("OpenCode CLI".into());
        t.call_id = Some("call_1".into());
        t.tool = Some("shell".into());
        t.status = Some(Status::Pending);
        t.text = Some("node scripts/verify.mjs quick".into());
        let mut sub = AgentEvent::new(Agent::Opencode, "opencode:child", now - 500, Kind::Prompt);
        sub.source = Some("OpenCode CLI".into());
        sub.parent_session_id = Some("opencode:root".into());
        sub.actor = Some("general".into());
        sub.text = Some("Revisa mouse.rs".into());

        let events = [p, t, sub];
        let rendered = session_tree(&events, &assistant::session_rows(&events), &[], now, &[], &Ambient::Overview, &[]);
        assert!(rendered.contains("shell node scripts/verify.mjs quick"), "open shell command missing in world tree:\n{rendered}");
        assert!(rendered.contains("opencode:child") || rendered.contains("child"), "subagent missing in world tree:\n{rendered}");
    }

    #[test]
    fn world_text_single_pass_matches_waiting_coverage_and_budget_bounds() {
        let now = 20_000;
        let mut gs = AgentEvent::new(Agent::Claude, "gs-11111111", now - 2_000, Kind::Prompt);
        gs.source = Some(crate::pi_session::SOURCE.into());
        gs.text = Some("revisa permisos".into());
        let mut perm = AgentEvent::new(Agent::Claude, "gs-11111111", now - 1_000, Kind::PermissionRequest);
        perm.source = Some(crate::pi_session::SOURCE.into());
        perm.tool = Some("Bash".into());
        let mut resolved = AgentEvent::new(Agent::Claude, "done-22222222", now - 1_500, Kind::PermissionRequest);
        resolved.tool = Some("Bash".into());
        let after = AgentEvent::new(Agent::Claude, "done-22222222", now - 500, Kind::ToolStart);
        let mut own = AgentEvent::new(Agent::Claude, "own-33333333", now - 800, Kind::Prompt);
        own.text = Some(format!("{}\nsummarise", assistant::INFERENCE_MARKER));
        let own_perm = AgentEvent::new(Agent::Claude, "own-33333333", now - 400, Kind::PermissionRequest);

        let events = vec![gs, perm, resolved, after, own, own_perm];
        let rows = assistant::session_rows(&events);
        let mut expected_waiting = assistant::waiting_sessions(&events);
        expected_waiting.sort();
        let mut got_waiting = waiting_sessions_from_rows(&events, &rows);
        got_waiting.sort();
        assert_eq!(got_waiting, expected_waiting);
        assert_eq!(got_waiting, vec!["gs-11111111".to_owned()]);

        let input = WorldInput {
            events: &events, terminals: &[], programs: &[], alerts: &[],
            settings: AutonomySettings::default(), freedom: None, roots: &[], audit: &[], memory: &[], quota: "", now,
        };
        let rendered = world_text(&input);
        assert!(rendered.contains("Gentle Shell: usa la cuota de Claude Code"), "{rendered}");
        assert!(rendered.contains("Waiting at their own permission prompt (never type into them): 11111111"), "{rendered}");
        assert!(rendered.contains("Note: source=gentle-shell is the Gentle Shell/Pi harness"), "{rendered}");
        assert!(!rendered.contains("own-33333333"), "own inference must stay excluded:\n{rendered}");
        assert!(rendered.chars().count() <= WORLD_CHARS);
    }
}
