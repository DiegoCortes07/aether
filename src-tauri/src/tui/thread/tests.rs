use super::*;
use crate::model::{Agent, AgentEvent, Kind, Status};

fn ev(kind: Kind, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, "s", ts, kind);
    e.id = format!("e{ts}-{kind:?}");
    e
}
fn tool(kind: Kind, ts: u64, name: &str, call: &str) -> AgentEvent {
    let mut e = ev(kind, ts);
    e.tool = Some(name.into());
    e.call_id = Some(call.into());
    e
}
fn actor(mut e: AgentEvent, kind: &str, id: &str) -> AgentEvent {
    e.actor = Some(kind.into());
    e.actor_id = Some(id.into());
    e
}
fn text_of(events: &[AgentEvent]) -> Vec<String> {
    lines(&thread(events, "s", 0))
}

// ---------- ordering and format ----------

#[test]
fn events_are_in_ts_order_even_when_they_arrive_out_of_order() {
    let events = vec![tool(Kind::ToolStart, 3_000, "Bash", "c"), ev(Kind::Prompt, 1_000)];
    let out = text_of(&events);
    assert_eq!(out, vec!["── turno 00:00:01", "  00:00:01 prompt", "  00:00:03 herramienta Bash"]);
}

#[test]
fn only_the_selected_session_is_shown() {
    let mut other = ev(Kind::Prompt, 1_000);
    other.session_id = "t".into();
    let out = text_of(&[other, ev(Kind::Prompt, 2_000)]);
    assert_eq!(out, vec!["── turno 00:00:02", "  00:00:02 prompt"]);
}

#[test]
fn each_kind_has_its_fixed_spanish_word_and_detail_follows_the_tool() {
    let mut start = tool(Kind::ToolStart, 1_000, "Bash", "c1");
    start.detail = Some("cargo test".into());
    let mut perm = ev(Kind::PermissionRequest, 2_000);
    perm.tool = Some("Write".into());
    let mut msg = ev(Kind::Message, 3_000);
    msg.detail = Some("resumen".into());
    let obs = ev(Kind::Observation, 4_000);
    let mut sub = ev(Kind::SubagentStart, 5_000);
    sub.tool = Some("Explore".into());
    sub.call_id = Some("sa".into());
    let out = text_of(&[start, perm, msg, obs, sub, ev(Kind::TurnEnd, 6_000)]);
    assert_eq!(
        out,
        vec![
            "── turno 00:00:01",
            "  00:00:01 herramienta Bash cargo test",
            "  00:00:02 permiso Write",
            "  00:00:03 mensaje resumen",
            "  00:00:04 observación",
            "  00:00:05 subagente Explore",
            "  00:00:06 fin de turno",
        ]
    );
}

#[test]
fn events_without_a_desktop_feed_item_are_not_listed() {
    // ui/app.js updateFeed (:454-532): session.start, session.end, model.call and an empty message make no feed item.
    let out = text_of(&[ev(Kind::SessionStart, 1_000), ev(Kind::ModelCall, 2_000), ev(Kind::Message, 3_000), ev(Kind::SessionEnd, 4_000)]);
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn time_is_local_hh_mm_ss_using_the_given_offset() {
    let events = vec![ev(Kind::Prompt, 3_723_000)];
    assert_eq!(lines(&thread(&events, "s", 0))[1], "  01:02:03 prompt");
    assert_eq!(lines(&thread(&events, "s", -60))[1], "  00:02:03 prompt");
    assert_eq!(lines(&thread(&events, "s", 90))[1], "  02:32:03 prompt");
}

// ---------- turns: the desktop's boundaries (ui/app.js feedGroups :648-689) ----------

#[test]
fn a_prompt_always_opens_a_new_turn_and_turn_end_closes_it() {
    // :659 `!cur || cur.closed || it.type === 'prompt'`, :670 turn closes.
    let events = vec![
        ev(Kind::Prompt, 1_000),
        tool(Kind::ToolStart, 2_000, "Bash", "a"),
        tool(Kind::ToolEnd, 3_000, "Bash", "a"),
        ev(Kind::TurnEnd, 4_000),
        ev(Kind::Prompt, 5_000),
        ev(Kind::Prompt, 6_000), // a second prompt in an open turn still starts another turn
        ev(Kind::Error, 7_000),
    ];
    let turns = thread(&events, "s", 0);
    let shape: Vec<usize> = turns.iter().map(|t| t.items.len()).collect();
    assert_eq!(shape, [4, 1, 2]);
    assert_eq!(turns.iter().map(|t| t.start).collect::<Vec<_>>(), [1_000, 5_000, 6_000]);
}

#[test]
fn work_after_a_closed_turn_without_a_prompt_opens_a_new_turn() {
    // :659 `cur.closed`.
    let events = vec![ev(Kind::Prompt, 1_000), ev(Kind::TurnEnd, 2_000), tool(Kind::ToolStart, 3_000, "Bash", "a"), ev(Kind::Error, 4_000)];
    let turns = thread(&events, "s", 0);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].items.len(), 2);
}

#[test]
fn work_with_no_prompt_at_all_opens_a_turn_of_its_own() {
    // :659 `!cur`.
    let turns = thread(&[tool(Kind::ToolStart, 1_000, "Bash", "a")], "s", 0);
    assert_eq!(turns.len(), 1);
}

#[test]
fn a_tool_end_joins_the_turn_of_its_start_and_never_opens_one() {
    // updateFeed :484-499: the end updates the start's feed item; no new item, so no new turn.
    let events = vec![
        ev(Kind::Prompt, 1_000),
        tool(Kind::ToolStart, 2_000, "Bash", "a"),
        ev(Kind::TurnEnd, 3_000),
        tool(Kind::ToolEnd, 4_000, "Bash", "a"),
    ];
    let turns = thread(&events, "s", 0);
    assert_eq!(turns.len(), 1, "no turn for the late end");
    let out = lines(&turns);
    assert_eq!(out.last().unwrap(), "  00:00:04 herramienta fin Bash");
}

#[test]
fn an_unmatched_tool_end_is_its_own_item_in_the_current_turn() {
    // updateFeed :508-512.
    let events = vec![ev(Kind::Prompt, 1_000), tool(Kind::ToolEnd, 2_000, "Bash", "zzz")];
    let turns = thread(&events, "s", 0);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].items.len(), 2);
}

#[test]
fn a_subagent_has_its_own_turns_inside_the_same_session() {
    // skey (:284-285): a Claude actor id is part of the key, so its turns do not mix with the main one.
    let events = vec![
        ev(Kind::Prompt, 1_000),
        actor(tool(Kind::ToolStart, 2_000, "Read", "t1"), "Explore", "agent-7"),
        ev(Kind::TurnEnd, 3_000),
        actor(tool(Kind::ToolEnd, 3_500, "Read", "t1"), "Explore", "agent-7"),
        actor(tool(Kind::ToolStart, 4_000, "Grep", "t2"), "Explore", "7"), // "agent-" prefix is normalised (:283)
    ];
    let turns = thread(&events, "s", 0);
    assert_eq!(turns.len(), 2, "main turn + one subagent turn");
    assert_eq!(turns[0].actor, None);
    assert_eq!(turns[1].actor.as_deref(), Some("Explore"));
    assert_eq!(turns[1].items.len(), 3, "start, end and the second start");
    let out = lines(&turns);
    assert!(out.contains(&"── turno 00:00:02 · Explore".to_string()), "{out:?}");
}

#[test]
fn a_finished_subagent_closes_its_own_turn_only() {
    // updateFeed :504-507 pushes a `turn` item with the sub-agent's sk when the call ends and it has items.
    let mut start = ev(Kind::SubagentStart, 2_000);
    start.tool = Some("Explore".into());
    start.call_id = Some("agent-9".into());
    let mut end = ev(Kind::SubagentEnd, 5_000);
    end.tool = Some("Explore".into());
    end.call_id = Some("agent-9".into());
    let events = vec![
        ev(Kind::Prompt, 1_000),
        start,
        actor(tool(Kind::ToolStart, 3_000, "Read", "r"), "Explore", "agent-9"),
        end,
        actor(tool(Kind::ToolStart, 6_000, "Read", "r2"), "Explore", "agent-9"),
        tool(Kind::ToolStart, 7_000, "Bash", "main"),
    ];
    let turns = thread(&events, "s", 0);
    let starts: Vec<u64> = turns.iter().map(|t| t.start).collect();
    assert_eq!(starts, [1_000, 3_000, 6_000], "the sub-agent's later work is a new turn; the main turn stayed open");
    assert_eq!(turns[0].items.len(), 4, "prompt, subagent start, its end, and the main tool");
}

#[test]
fn child_sessions_are_not_merged_into_their_parent_thread() {
    // They are separate radar rows; the thread shows exactly one session id.
    let mut sub = ev(Kind::Prompt, 2_000);
    sub.session_id = "child".into();
    sub.parent_session_id = Some("s".into());
    let out = text_of(&[ev(Kind::Prompt, 1_000), sub]);
    assert_eq!(out.len(), 2);
}

// ---------- errors, privacy ----------

#[test]
fn errors_and_failed_tool_ends_are_marked() {
    let mut failed = tool(Kind::ToolEnd, 3_000, "Bash", "a");
    failed.status = Some(Status::Error);
    let mut ok = tool(Kind::ToolEnd, 2_000, "Read", "b");
    ok.status = Some(Status::Ok);
    let events = vec![ev(Kind::Prompt, 1_000), tool(Kind::ToolStart, 1_500, "Read", "b"), ok, tool(Kind::ToolStart, 2_500, "Bash", "a"), failed, ev(Kind::Error, 4_000)];
    let out = lines(&thread(&events, "s", 0));
    assert!(out.contains(&"! 00:00:03 herramienta fin Bash falló".to_string()), "{out:?}");
    assert!(out.contains(&"! 00:00:04 error".to_string()), "{out:?}");
    assert!(out.contains(&"  00:00:02 herramienta fin Read".to_string()), "{out:?}");
}

#[test]
fn text_is_never_shown_only_the_filtered_detail() {
    let mut prompt = ev(Kind::Prompt, 1_000);
    prompt.text = Some("SECRET PROMPT TEXT".into());
    let mut msg = ev(Kind::Message, 2_000);
    msg.text = Some("SECRET ASSISTANT TEXT".into());
    msg.detail = Some("visible detail".into());
    let mut obs = ev(Kind::Observation, 3_000);
    obs.text = Some("SECRET OBSERVATION".into());
    let out = text_of(&[prompt, msg, obs]).join("\n");
    assert!(!out.contains("SECRET"), "{out}");
    assert!(out.contains("mensaje visible detail"));
}

#[test]
fn a_message_with_only_text_still_gets_its_line_without_the_text() {
    // updateFeed :463 skips a message only when text, detail and tool are all empty.
    let mut msg = ev(Kind::Message, 1_000);
    msg.text = Some("SECRET".into());
    let out = text_of(&[msg]);
    assert_eq!(out, vec!["── turno 00:00:01", "  00:00:01 mensaje"]);
}

#[test]
fn control_characters_in_mirrored_fields_are_neutralised_and_long_detail_is_cut() {
    let mut e = tool(Kind::ToolStart, 1_000, "Ba\u{1b}sh", "a");
    e.detail = Some(format!("echo \u{1b}[2J\n{}", "x".repeat(400)));
    let out = text_of(&[e]);
    assert!(out.iter().all(|l| !l.chars().any(char::is_control)), "{out:?}");
    assert!(out[1].chars().count() < 200 && out[1].ends_with('…'), "{}", out[1]);
}

// ---------- fit to height ----------

#[test]
fn fit_keeps_the_newest_lines_at_the_bottom() {
    let all: Vec<String> = (1..=10).map(|i| format!("l{i}")).collect();
    assert_eq!(tail(&all, 3), ["l8", "l9", "l10"]);
    assert_eq!(tail(&all, 10), &all[..]);
    assert_eq!(tail(&all, 99), &all[..]);
    assert!(tail(&all, 0).is_empty());
}

// ---------- styled lines (S19; `lines()` text is untouched) ----------

fn plain(line: &ratatui::text::Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn styled_lines_carry_exactly_the_text_of_lines() {
    let mut failed = tool(Kind::ToolEnd, 6_000, "Bash", "c");
    failed.status = Some(Status::Error);
    failed.detail = Some("exit 1".into());
    let mut with_detail = tool(Kind::ToolStart, 3_000, "Bash", "c");
    with_detail.detail = Some("cargo test".into());
    let events = vec![
        ev(Kind::Prompt, 1_000),
        actor(tool(Kind::ToolStart, 2_000, "Read", "x"), "Explore", "agent-1"),
        with_detail,
        failed,
        ev(Kind::Error, 7_000),
        ev(Kind::TurnEnd, 8_000),
    ];
    let turns = thread(&events, "s", 0);
    let styled = styled_lines(&turns, crate::tui::theme::identity("claude"));
    assert_eq!(styled.iter().map(plain).collect::<Vec<_>>(), lines(&turns));
}
