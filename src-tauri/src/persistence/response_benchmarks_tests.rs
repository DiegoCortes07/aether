use super::response_benchmarks::{compare, provider_id, By, CallTotals, CostBasis, Group, Origin, Outcome, ResponseRow};
use super::*;
use crate::assistant::usage::Usage;
use crate::measure::{AnswerShape, CallUsage, Measured};
use crate::model::{Agent, AgentEvent, Kind, Status, TURN_ABORTED};

const T0: u64 = 1_795_000_000_000;

fn row(key: &str) -> ResponseRow {
    ResponseRow {
        ended_ms: T0, origin: Origin::Agent, program: "codex".into(), engine: None, provider: "openai".into(), model: "gpt-6.2-sol".into(),
        effort: Some("high".into()), project_key: Some(r"C:\Work\Proj\sub".into()), mission_id: None, session_id: "s1".into(), actor: None,
        outcome: Outcome::Ok, first_ms: Some(300), total_ms: Some(900), model_calls: Some(2), tool_calls: Some(1), input: Some(100), output: Some(20),
        cache_read: Some(50), cache_write: None, cost: Some((1_500, CostBasis::List)), answer: Some(AnswerShape::of("# Uno\n- dos tres")), dedupe_key: key.into(),
    }
}

fn event(kind: Kind, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, "s1", T0 + ts, kind);
    e.project = Some(r"C:\Work\Proj".into());
    e
}

fn call(key: &str, ts: u64, input: u64, output: u64) -> CallUsage {
    CallUsage { key: key.into(), ts: Some(T0 + ts), provider: Some("anthropic".into()), model: Some("claude-sonnet-5-5".into()),
        usage: Usage { input: Some(input), output: Some(output), cache_read: Some(0), cache_write: Some(0), ..Usage::default() }, ..CallUsage::default() }
}

/// A message with its text measured and the calls that produced it.
fn said(ts: u64, text: &str, calls: Vec<CallUsage>) -> AgentEvent {
    let mut e = event(Kind::Message, ts);
    e.measured = Some(Box::new(Measured { calls, answer: Some(AnswerShape::of(text)), ..Measured::default() }));
    e
}

fn played(events: &[AgentEvent]) -> (Memory, Vec<ResponseRow>) {
    let m = Memory::open_in_memory().unwrap();
    for e in events { m.observe(e); }
    let rows = m.benchmark_rows(0).unwrap();
    assert_eq!(m.failures.load(Ordering::Relaxed), 0);
    (m, rows)
}

#[test]
fn a_row_is_read_back_as_it_was_written_and_the_same_answer_twice_is_one_row() {
    let m = Memory::open_in_memory().unwrap();
    assert!(m.benchmark_record(&row("a")).unwrap().is_some());
    assert_eq!(m.benchmark_record(&row("a")), Ok(None));
    let unknown = ResponseRow { first_ms: None, total_ms: None, model_calls: None, tool_calls: None, input: None, output: None, cache_read: None,
        cost: None, answer: None, effort: None, project_key: None, ended_ms: T0 + 1, ..row("b") };
    m.benchmark_record(&unknown).unwrap();
    let rows = m.benchmark_rows(0).unwrap();
    assert_eq!(rows, [ResponseRow { project_key: Some(norm(r"C:\Work\Proj\sub")), ..row("a") }, unknown], "what is unknown stays unknown, never 0");
    assert_eq!(m.benchmark_rows(T0 + 1).unwrap().len(), 1);
    assert!(m.benchmark_record(&ResponseRow { model: "x\ny".into(), ..row("c") }).is_err());
}

#[test]
fn a_row_knows_the_mission_whose_folder_it_ran_in() {
    let m = Memory::open_in_memory().unwrap();
    m.mission_brief_save(&MissionBrief { id: "m1".into(), created_ms: 1, slug: "s".into(), branch: "b".into(), worktree: r"C:\Work\Proj".into(), objective: "o".into(), why: None }).unwrap();
    m.benchmark_record(&row("a")).unwrap();
    assert_eq!(m.benchmark_rows(0).unwrap()[0].mission_id.as_deref(), Some("m1"));
}

#[test]
fn only_the_newest_rows_are_kept() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..5 { m.benchmark_write(&ResponseRow { ended_ms: T0 + i, ..row(&i.to_string()) }, None, 3).unwrap(); }
    assert_eq!(m.benchmark_rows(0).unwrap().iter().map(|r| r.dedupe_key.as_str()).collect::<Vec<_>>(), ["2", "3", "4"]);
}

#[test]
fn a_memory_reset_keeps_the_rows_and_a_deleted_agent_takes_its_own() {
    let m = Memory::open_in_memory().unwrap();
    m.benchmark_record(&row("a")).unwrap();
    m.benchmark_record(&ResponseRow { session_id: "s2".into(), ..row("b") }).unwrap();
    m.clear().unwrap();
    assert_eq!(m.benchmark_rows(0).unwrap().len(), 2);
    m.observe(&event(Kind::Prompt, 0));
    m.delete_agent("s1", T0).unwrap();
    m.observe(&event(Kind::TurnEnd, 5));
    assert_eq!(m.benchmark_record(&row("late")), Ok(None), "a deleted agent is not measured again");
    assert_eq!(m.benchmark_rows(0).unwrap().iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), ["s2"]);
}

#[test]
fn a_turn_is_measured_from_its_prompt_to_its_end_with_every_call_counted_once() {
    let mut tool = event(Kind::ToolStart, 1_500);
    tool.tool = Some("Bash".into());
    let (_, rows) = played(&[
        event(Kind::Prompt, 0),
        said(1_000, "Miro.", vec![call("m1", 900, 1_000, 10)]),
        tool,
        // The same message read again, now complete, and the next one.
        said(3_000, "# Hecho\n- uno\n- dos", vec![call("m1", 900, 1_000, 30), call("m2", 2_900, 2_000, 70)]),
        event(Kind::TurnEnd, 4_000),
    ]);
    let r = &rows[0];
    assert_eq!((rows.len(), r.origin, r.program.as_str(), r.provider.as_str(), r.model.as_str()), (1, Origin::Agent, "claude-code", "anthropic", "claude-sonnet-5-5"));
    assert_eq!((r.first_ms, r.total_ms, r.outcome), (Some(1_000), Some(4_000), Outcome::Ok));
    assert_eq!((r.model_calls, r.tool_calls, r.input, r.output), (Some(2), Some(1), Some(3_000), Some(100)));
    assert_eq!(r.cost, Some((3_000 * 2 + 100 * 10, CostBasis::List)), "a subscription answer at the list price of its model");
    assert_eq!(r.answer.map(|a| (a.headings, a.list_items)), Some((1, 2)), "the last message is the answer");
}

#[test]
fn what_the_transcript_says_after_the_end_completes_the_same_row() {
    let mut late = said(4_300, "Tres palabras finales", vec![call("m1", 3_900, 500, 5)]);
    late.measured.as_mut().unwrap().at = Some(T0 + 3_950);
    let (_, rows) = played(&[event(Kind::Prompt, 0), said(1_000, "Uno", vec![]), event(Kind::TurnEnd, 4_000), late]);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].input, rows[0].answer.map(|a| a.words), rows[0].total_ms), (Some(500), Some(3), Some(4_000)));
    // Even when nothing had been read before the end.
    let (_, rows) = played(&[event(Kind::Prompt, 0), event(Kind::TurnEnd, 4_000), said(4_100, "Hola", vec![call("m1", 3_900, 500, 5)]), event(Kind::Prompt, 60_000)]);
    assert_eq!(rows.iter().map(|r| (r.input, r.total_ms, r.outcome)).collect::<Vec<_>>(), [(Some(500), Some(4_000), Outcome::Ok)]);
}

#[test]
fn how_a_turn_ended_is_told_apart() {
    let ended = |last: AgentEvent| played(&[event(Kind::Prompt, 0), said(1_000, "Uno", vec![]), last]).1.pop().unwrap();
    let mut aborted = event(Kind::TurnEnd, 2_000);
    aborted.detail = Some(TURN_ABORTED.into());
    let mut failed = event(Kind::TurnEnd, 2_000);
    failed.status = Some(Status::Error);
    assert_eq!(ended(aborted).outcome, Outcome::Cancelled);
    assert_eq!(ended(failed).outcome, Outcome::Error);
    let next = ended(event(Kind::Prompt, 9_000));
    assert_eq!((next.outcome, next.total_ms), (Outcome::Cancelled, None), "another prompt before its end: when it stopped is unknown");
    let (_, rows) = played(&[event(Kind::Prompt, 0), event(Kind::Error, 1_000), event(Kind::TurnEnd, 2_000)]);
    assert_eq!(rows[0].outcome, Outcome::Error);
    let recovered = |source: Option<&str>| {
        let mut events = [event(Kind::Prompt, 0), event(Kind::Error, 1_000), said(1_500, "Ya", vec![]), event(Kind::TurnEnd, 2_000)];
        for e in &mut events { e.source = source.map(str::to_owned); }
        played(&events).1.iter().map(|r| r.outcome).collect::<Vec<_>>()
    };
    assert_eq!(recovered(Some(crate::pi_session::SOURCE)), [Outcome::Ok], "it tried again");
    assert_eq!(recovered(None), [Outcome::Error], "Claude Code tells a failure when it gives up: words read later were said before");
}

/// A failure ends the turn of a program that says nothing else, and is on record before anything follows it.
#[test]
fn a_failure_with_no_end_after_it_is_an_error_and_not_a_cancelled_turn() {
    let outcomes = |events: &[AgentEvent]| played(events).1.iter().map(|r| (r.outcome, r.total_ms)).collect::<Vec<_>>();
    let start = [event(Kind::Prompt, 0), event(Kind::Error, 1_000)];
    assert_eq!(outcomes(&start), [(Outcome::Error, Some(1_000))]);
    for next in [Kind::Prompt, Kind::SessionEnd] {
        assert_eq!(outcomes(&[&start[..], &[event(next, 90_000)]].concat()), [(Outcome::Error, Some(1_000))]);
    }
    // The notice Claude Code writes in place of an answer is not one, and its author is not a model.
    let mut notice = event(Kind::Message, 1_100);
    notice.model = Some("<synthetic>".into());
    notice.measured = Some(Box::new(Measured { failed: true, ..Measured::default() }));
    let (_, rows) = played(&[event(Kind::Prompt, 0), notice, event(Kind::Prompt, 90_000)]);
    assert_eq!(rows.iter().map(|r| (r.outcome, r.model.as_str(), r.first_ms, r.answer)).collect::<Vec<_>>(), [(Outcome::Error, "", None, None)]);
}

#[test]
fn a_program_that_tries_again_after_a_failure_keeps_one_answer() {
    let shell = |mut e: AgentEvent| { e.source = Some(crate::pi_session::SOURCE.into()); e };
    let turn = [event(Kind::Prompt, 0), event(Kind::Error, 1_000), event(Kind::Error, 9_000), said(20_000, "Ya", vec![call("a", 19_000, 10, 1)]), event(Kind::TurnEnd, 21_000)].map(shell);
    let told = |m: &Memory| m.benchmark_rows(0).unwrap().iter().map(|r| (r.outcome, r.first_ms, r.total_ms, r.input)).collect::<Vec<_>>();
    let (m, _) = played(&turn);
    assert_eq!(told(&m), [(Outcome::Ok, Some(20_000), Some(21_000), Some(10))]);
    // Read again from its record, also when AETHER closed between the failure and the end.
    let (m, _) = played(&turn[..2]);
    m.turns.lock().unwrap().forget_all();
    for _ in 0..2 { for e in &turn { m.observe(e); } }
    assert_eq!(told(&m), [(Outcome::Ok, Some(20_000), Some(21_000), Some(10))]);
    // Work that begins by itself long after is another answer.
    let (m, _) = played(&[&turn[..2], &[shell(said(3_600_000, "Aviso", vec![])), shell(event(Kind::TurnEnd, 3_601_000))]].concat());
    assert_eq!(told(&m), [(Outcome::Error, None, Some(1_000), None), (Outcome::Ok, None, None, None)]);
}

/// Antigravity writes an ERROR step for a tool that failed and goes on, however long the tool took.
#[test]
fn a_failed_step_of_antigravity_is_not_the_end_of_its_answer() {
    let turn = |live: bool| {
        let mut events = [event(Kind::Prompt, 0), event(Kind::Error, 10_000), said(190_000, "Ya", vec![]), event(Kind::TurnEnd, 190_000)];
        for (e, at) in events.iter_mut().zip([0, 189_000, 189_000, 200_000]) {
            e.agent = Agent::Agy;
            if live { e.measured.get_or_insert_default().at = Some(T0 + at); }
        }
        events
    };
    let told = |m: &Memory| m.benchmark_rows(0).unwrap().iter().map(|r| (r.outcome, r.first_ms, r.total_ms)).collect::<Vec<_>>();
    let (m, _) = played(&turn(true));
    assert_eq!(told(&m), [(Outcome::Ok, Some(189_000), Some(200_000))]);
    // Read again without its times when AETHER opens: what was measured live stays.
    m.turns.lock().unwrap().forget_all();
    for e in &turn(false) { m.observe(e); }
    assert_eq!(told(&m), [(Outcome::Ok, Some(189_000), Some(200_000))]);
    // Nothing came after the failure.
    let mut next = event(Kind::Prompt, 900_000);
    next.agent = Agent::Agy;
    let (m, _) = played(&[&turn(true)[..2], &[next]].concat());
    assert_eq!(told(&m), [(Outcome::Error, None, None)]);
}

#[test]
fn what_is_read_after_the_next_prompt_still_belongs_to_the_answer_before_it() {
    let mut late = said(4_200, "Tres palabras finales", vec![call("m1", 3_900, 500, 5)]);
    late.measured.as_mut().unwrap().at = Some(T0 + 3_950);
    let next = [said(6_000, "Dos palabras", vec![call("m1", 3_900, 500, 5), call("m2", 5_900, 70, 7)]), event(Kind::TurnEnd, 7_000)];
    let (_, rows) = played(&[&[event(Kind::Prompt, 0), event(Kind::TurnEnd, 4_000), event(Kind::Prompt, 4_100), late.clone()], &next[..]].concat());
    assert_eq!(rows.iter().map(|r| (r.first_ms, r.total_ms, r.input, r.answer.map(|a| a.words))).collect::<Vec<_>>(),
        [(Some(3_950), Some(4_000), Some(500), Some(3)), (Some(1_900), Some(2_900), Some(70), Some(2))]);
    // A call that only the next answer's words brought along is still the earlier answer's.
    let (_, rows) = played(&[&[event(Kind::Prompt, 0), said(1_000, "Uno", vec![]), event(Kind::TurnEnd, 4_000), event(Kind::Prompt, 4_100)], &next[..]].concat());
    assert_eq!(rows.iter().map(|r| r.input).collect::<Vec<_>>(), [Some(500), Some(70)]);
    // The answer before was never seen: its last words are nobody's.
    let (_, rows) = played(&[&[event(Kind::Prompt, 4_100), late], &next[..]].concat());
    assert_eq!(rows.iter().map(|r| (r.first_ms, r.input)).collect::<Vec<_>>(), [(Some(1_900), Some(70))]);
}

#[test]
fn a_session_that_closes_right_after_its_answer_does_not_lose_it() {
    let mut late = said(4_300, "Hola", vec![call("m1", 3_900, 500, 5)]);
    late.measured.as_mut().unwrap().at = Some(T0 + 3_950);
    let (_, rows) = played(&[event(Kind::Prompt, 0), event(Kind::TurnEnd, 4_000), event(Kind::SessionEnd, 4_050), late]);
    assert_eq!(rows.iter().map(|r| (r.outcome, r.first_ms, r.total_ms, r.input)).collect::<Vec<_>>(), [(Outcome::Ok, Some(3_950), Some(4_000), Some(500))]);
}

#[test]
fn an_answer_nobody_saw_begin_has_no_times_and_one_that_never_came_has_no_row() {
    let (_, rows) = played(&[said(1_000, "Uno", vec![]), event(Kind::TurnEnd, 2_000)]);
    assert_eq!(rows.iter().map(|r| (r.first_ms, r.total_ms)).collect::<Vec<_>>(), [(None, None)]);
    let mut asked = event(Kind::ModelCall, 100);
    asked.status = Some(Status::Pending);
    let (_, rows) = played(&[event(Kind::Prompt, 0), asked, event(Kind::TurnEnd, 2_000)]);
    assert_eq!(rows, []);
}

#[test]
fn a_program_that_writes_down_its_own_times_is_believed() {
    let mut end = event(Kind::TurnEnd, 9_000);
    end.measured = Some(Box::new(Measured { first_ms: Some(700), total_ms: Some(5_000), ..Measured::default() }));
    let (_, rows) = played(&[said(4_000, "Uno", vec![]), end.clone()]);
    assert_eq!((rows[0].first_ms, rows[0].total_ms), (Some(700), Some(5_000)));
    end.measured.as_mut().unwrap().first_ms = None;
    let (_, rows) = played(&[said(4_000, "Uno", vec![]), end]);
    assert_eq!((rows[0].first_ms, rows[0].total_ms), (None, Some(5_000)), "nobody saw it begin: its first sign is unknown");
}

#[test]
fn a_compaction_in_the_middle_does_not_split_the_answer() {
    let mut summary = event(Kind::Prompt, 2_000);
    summary.measured = Some(Box::new(Measured { continues: true, ..Measured::default() }));
    let (_, rows) = played(&[event(Kind::Prompt, 0), said(1_000, "Uno", vec![call("a", 900, 10, 1)]), summary.clone(), said(5_000, "Dos", vec![call("b", 4_900, 20, 2)]), event(Kind::TurnEnd, 6_000)]);
    assert_eq!(rows.iter().map(|r| (r.first_ms, r.total_ms, r.input, r.outcome)).collect::<Vec<_>>(), [(Some(1_000), Some(6_000), Some(30), Outcome::Ok)]);
    // Compacted by hand between two turns: nobody is waiting for an answer.
    assert_eq!(played(&[summary, event(Kind::SessionEnd, 9_000)]).1, []);
}

#[test]
fn an_antigravity_step_is_timed_only_when_it_was_read_live() {
    let turn = |live: bool| {
        let mut events = [event(Kind::Prompt, 0), said(0, "Uno", vec![]), event(Kind::TurnEnd, 0)];
        for (e, at) in events.iter_mut().zip([None, Some(3_000), Some(3_000)]) {
            e.agent = Agent::Agy;
            if let (true, Some(at)) = (live, at) { e.measured.get_or_insert_default().at = Some(T0 + at); }
        }
        let r = played(&events).1.pop().unwrap();
        (r.program, r.provider, r.first_ms, r.total_ms)
    };
    assert_eq!(turn(true), ("antigravity".into(), "google".into(), Some(3_000), Some(3_000)));
    assert_eq!(turn(false), ("antigravity".into(), "google".into(), None, None));
}

#[test]
fn a_sub_agent_is_its_own_answer() {
    let mut start = event(Kind::SubagentStart, 1_000);
    (start.call_id, start.tool) = (Some("ag1".into()), Some("Explore".into()));
    let mut inner = said(2_000, "Encontrado", vec![call("sub", 1_900, 10, 1)]);
    (inner.actor_id, inner.actor) = (Some("ag1".into()), Some("subagent".into()));
    let mut end = event(Kind::SubagentEnd, 3_000);
    (end.call_id, end.model) = (Some("ag1".into()), Some("claude-opus-5-5".into()));
    let (_, rows) = played(&[event(Kind::Prompt, 0), start, inner, end, said(4_000, "Listo", vec![call("main", 3_900, 100, 2)]), event(Kind::TurnEnd, 5_000)]);
    assert_eq!(rows.iter().map(|r| (r.input, r.total_ms, r.model.as_str())).collect::<Vec<_>>(),
        [(Some(10), Some(2_000), "claude-sonnet-5-5"), (Some(100), Some(5_000), "claude-sonnet-5-5")]);
    assert!(rows[0].actor.is_some() && rows[1].actor.is_none());
}

#[test]
fn aethers_own_inference_is_not_an_agents_answer() {
    let mut prompt = event(Kind::Prompt, 0);
    prompt.text = Some(format!("{} resume", crate::assistant::INFERENCE_MARKER));
    assert!(crate::assistant::is_own_inference_event(&prompt));
    assert_eq!(played(&[prompt, said(1_000, "Uno", vec![call("m", 900, 1, 1)]), event(Kind::TurnEnd, 2_000)]).1, []);
}

#[test]
fn a_sum_with_a_missing_part_is_unknown_and_says_where_its_cost_comes_from() {
    let used = |input: Option<u64>| Usage { input, output: Some(5), ..Usage::default() };
    let (charged, listed) = ((used(Some(100)), Some((100, CostBasis::Api))), (used(Some(1)), Some((5, CostBasis::List))));
    let sums = CallTotals::of(&[charged, (used(None), None)]);
    assert_eq!((sums.input, sums.output, sums.cost), (None, Some(10), None));
    assert_eq!(CallTotals::of(&[charged]).cost, Some((100, CostBasis::Api)));
    assert_eq!(CallTotals::of(&[charged, listed]).cost, Some((105, CostBasis::List)));
    assert_eq!(CallTotals::of(&[]), CallTotals::default());
}

#[test]
fn the_same_provider_has_one_name() {
    for (raw, id) in [("claude-bridge", "anthropic"), ("anthropic-api", "anthropic"), ("openai-codex", "openai"), ("agy", "google"), ("DeepSeek", "deepseek"), ("opencode-go", "opencode-go")] {
        assert_eq!(provider_id(raw), id, "{raw}");
    }
}

fn labels(groups: &[Group]) -> Vec<(Origin, &str, u64)> { groups.iter().map(|g| (g.origin, g.label.as_str(), g.ok + g.errors + g.cancelled)).collect() }

#[test]
fn one_model_is_one_group_however_it_is_spelled_and_the_chat_is_apart() {
    let named = |model: &str, program: &str, origin: Origin| ResponseRow { model: model.into(), program: program.into(), origin, provider: "anthropic".into(), ..row("x") };
    let rows = [
        named("claude-opus-5-5", "claude-code", Origin::Agent), named("claude-opus-5-5", "claude-code", Origin::Agent), named("Claude Opus 5.5 (High)", "antigravity", Origin::Agent),
        named("opencode-go/glm-5.4", "opencode", Origin::Agent), named("claude-opus-5-5", "aether", Origin::Chat),
    ];
    assert_eq!(labels(&compare(&rows, By::Model)), [(Origin::Chat, "claude-opus-5-5", 1), (Origin::Agent, "claude-opus-5-5", 3), (Origin::Agent, "glm-5.4", 1)]);
    assert_eq!(labels(&compare(&rows, By::Program))[1..], [(Origin::Agent, "claude-code", 2), (Origin::Agent, "antigravity", 1), (Origin::Agent, "opencode", 1)]);
    assert_eq!(labels(&compare(&rows, By::Provider)), [(Origin::Chat, "anthropic", 1), (Origin::Agent, "anthropic", 4)]);
}

#[test]
fn a_group_tells_the_median_of_the_answers_that_ended_well() {
    let timed = |total: u64, outcome: Outcome| ResponseRow { total_ms: Some(total), outcome, ..row("x") };
    let mut rows = vec![timed(100, Outcome::Ok), timed(300, Outcome::Ok), timed(90_000, Outcome::Ok), timed(1, Outcome::Error), timed(2, Outcome::Cancelled)];
    let g = &compare(&rows, By::Program)[0];
    assert_eq!((g.ok, g.errors, g.cancelled, g.total_ms), (3, 1, 1, Some(300)));
    assert_eq!((g.cache_percent, g.cost_micro_usd, g.charged, g.words, g.elements), (Some(50), Some(1_500), false, Some(3), Some(2)));
    rows.push(timed(500, Outcome::Ok));
    assert_eq!(compare(&rows, By::Program)[0].total_ms, Some(400), "between the two in the middle");
    let unknown = ResponseRow { total_ms: None, input: None, cost: None, answer: None, ..row("x") };
    let g = &compare(&[unknown], By::Program)[0];
    assert_eq!((g.total_ms, g.cache_percent, g.cost_micro_usd, g.words), (None, None, None, None));
}
