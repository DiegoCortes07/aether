use super::*;
use serde_json::json;

const S: Settle = Settle { active_ms: 100, idle_ms: 1_000, max_ms: 60_000 };
/// When the wait began, in the time of these events.
const BEGAN: u64 = 1_000;

fn event(kind: Kind, ts: u64) -> AgentEvent { AgentEvent::new(model::Agent::Codex, "s1", ts, kind) }

fn with(kind: Kind, ts: u64, change: impl FnOnce(&mut AgentEvent)) -> AgentEvent {
    let mut event = event(kind, ts);
    change(&mut event);
    event
}

/// An agent that was at work when the wait began, and what it did after.
fn worked(after: Vec<AgentEvent>) -> Vec<AgentEvent> {
    [event(Kind::Prompt, 500), event(Kind::ModelCall, 900)].into_iter().chain(after).collect()
}

fn terminal(session: Option<&str>, idle_ms: u64) -> SessionInfo {
    SessionInfo {
        id: "gs1".into(), program: "codex".into(), title: "t".into(), cwd: "C:\\w\\menu".into(), linked_session_id: session.map(Into::into),
        started_ms: 1, alive: true, exit_code: None, idle_ms: Some(idle_ms), agents: vec![],
    }
}

fn agent() -> Agent { Agent { hosted: Some("gs1".into()), session: Some("s1".into()), label: "Codex en menu".into() } }

fn fresh() -> Look { Look::new(agent(), S, BEGAN) }

/// What a wait says of `events` at `now`, looking for the first time, with the agent's terminal open.
fn news(events: &[AgentEvent], now: u64) -> Option<News> {
    fresh().news(BEGAN, Some(&[terminal(Some("s1"), 0)]), events, now)
}

const RESTED: News = News::Rested { asks: false, left: left_running::Waits { subagents: 0, processes: 0 } };

#[test]
fn an_agent_is_heard_once_its_turn_closed_and_it_is_quiet() {
    let events = worked(vec![event(Kind::TurnEnd, 2_000)]);
    assert_eq!(news(&events, 2_099), None, "its last words may still be on their way");
    assert_eq!(news(&events, 2_100), Some(RESTED));
    let asks = worked(vec![with(Kind::TurnEnd, 2_000, |e| e.asks = true)]);
    assert_eq!(news(&asks, 2_100), Some(News::Rested { asks: true, left: Default::default() }));
    // It goes on: the end of the turn before is not the end.
    let again = worked(vec![event(Kind::TurnEnd, 2_000), event(Kind::Prompt, 2_050)]);
    assert_eq!(news(&again, 9_000), None);
}

#[test]
fn what_ended_before_the_wait_is_no_news() {
    let events = vec![event(Kind::Prompt, 500), event(Kind::TurnEnd, 900)];
    assert_eq!(news(&events, 50_000), None);
    for (kind, detail) in [(Kind::TurnEnd, Some(model::TURN_ABORTED)), (Kind::Error, None)] {
        let events = vec![event(Kind::Prompt, 500), with(kind, 900, |e| e.detail = detail.map(Into::into))];
        assert_eq!(news(&events, 50_000), None, "{kind:?}");
    }
}

/// The transcript of an agent is read some time after it is written.
#[test]
fn an_ending_still_on_its_way_when_the_wait_began_is_news() {
    let read = vec![event(Kind::Prompt, 500), event(Kind::ModelCall, 900)];
    let since = read_up_to(&assistant::session_rows(&read)[0], &read).unwrap();
    let late: Vec<_> = read.into_iter().chain([event(Kind::TurnEnd, 990)]).collect();
    assert_eq!(fresh().news(since, Some(&[terminal(Some("s1"), 0)]), &late, 1_200), Some(RESTED));
    // One already read is not, though the wait began right then.
    let since = read_up_to(&assistant::session_rows(&late)[0], &late).unwrap();
    assert_eq!(fresh().news(since, Some(&[terminal(Some("s1"), 0)]), &late, 50_000), None);
}

#[test]
fn what_it_left_running_has_some_time_to_give_it_another_turn() {
    let events = worked(vec![with(Kind::SubagentStart, 1_500, |e| e.call_id = Some("a1".into())), event(Kind::TurnEnd, 2_000)]);
    assert_eq!(news(&events, 2_999), None);
    let heard = news(&events, 3_000).unwrap();
    assert_eq!(heard, News::Rested { asks: false, left: left_running::Waits { subagents: 1, processes: 0 } });
    assert_eq!(heard.says(), "cerró su turno y espera 1 subagente");
}

/// A process it launched for the background in that turn.
fn left_on() -> AgentEvent { with(Kind::ToolStart, 1_500, |e| e.text = Some(r#"{"command":"npm run dev","run_in_background":true}"#.into())) }

/// Its last words: that the work is done.
fn declares() -> AgentEvent { with(Kind::Message, 1_900, |e| e.text = Some("Listo.\n\nRAMA LISTA PARA INTEGRAR: sí".into())) }

#[test]
fn a_server_left_on_by_an_agent_that_is_done_holds_nobody_back() {
    let left = worked(vec![left_on(), event(Kind::TurnEnd, 2_000)]);
    assert_eq!(news(&left, 2_999), None);
    assert_eq!(news(&left, 3_000), Some(News::Rested { asks: false, left: left_running::Waits { subagents: 0, processes: 1 } }));
    let done = worked(vec![left_on(), declares(), event(Kind::TurnEnd, 2_000)]);
    assert_eq!((news(&done, 2_099), news(&done, 2_100)), (None, Some(RESTED)));
}

#[test]
fn a_question_an_interruption_and_an_error_are_news_and_a_permission_is_not() {
    let asks = worked(vec![with(Kind::ToolStart, 2_000, |e| e.tool = Some("request_user_input".into()))]);
    assert_eq!((news(&asks, 2_050), news(&asks, 2_100)), (None, Some(News::Asking)));
    let cut = worked(vec![with(Kind::TurnEnd, 2_000, |e| e.detail = Some(model::TURN_ABORTED.into()))]);
    assert_eq!((news(&cut, 2_050), news(&cut, 2_100)), (None, Some(News::Interrupted)));
    let failed = worked(vec![event(Kind::Error, 2_000)]);
    assert_eq!((news(&failed, 2_599), news(&failed, 2_600)), (None, Some(News::Failed)), "it may try again by itself");
    let permission = worked(vec![event(Kind::PermissionRequest, 2_000)]);
    assert_eq!(news(&permission, 50_000), None, "the chat already says so");
}

#[test]
fn its_terminal_ends_or_goes_away() {
    let events = worked(vec![]);
    let ended = SessionInfo { alive: false, exit_code: Some(3), ..terminal(Some("s1"), 0) };
    let mut look = fresh();
    assert_eq!(look.news(BEGAN, Some(std::slice::from_ref(&ended)), &events, 2_000), None);
    assert_eq!(look.news(BEGAN, Some(std::slice::from_ref(&ended)), &events, 2_100), Some(News::Exited(Some(3))));
    // One missed look, or a host that does not answer, says nothing.
    let mut look = fresh();
    assert_eq!(look.news(BEGAN, Some(&[]), &events, 2_000), None);
    assert_eq!(look.news(BEGAN, None, &events, 2_900), None);
    assert_eq!(look.news(BEGAN, Some(&[terminal(Some("s1"), 0)]), &events, 2_950), None);
    assert_eq!(look.news(BEGAN, Some(&[]), &events, 3_000), None);
    assert_eq!(look.news(BEGAN, Some(&[]), &events, 4_000), Some(News::Gone));
    // Meanwhile its session still tells.
    let closed = worked(vec![event(Kind::TurnEnd, 2_000)]);
    assert_eq!(fresh().news(BEGAN, Some(&[]), &closed, 2_100), Some(RESTED));
}

#[test]
fn a_session_that_ends_in_an_open_terminal_may_be_followed_by_another() {
    let events = worked(vec![event(Kind::SessionEnd, 2_000)]);
    assert_eq!((news(&events, 2_599), news(&events, 2_600)), (None, Some(News::Ended)));
    let nowhere = Agent { hosted: None, ..agent() };
    assert_eq!(Look::new(nowhere, S, BEGAN).news(BEGAN, Some(&[]), &events, 2_100), Some(News::Ended));
    // The new one is the one it looks at.
    let mut look = fresh();
    let other = AgentEvent { session_id: "s2".into(), ..event(Kind::TurnEnd, 2_200) };
    let events: Vec<_> = events.into_iter().chain([other]).collect();
    assert_eq!(look.news(BEGAN, Some(&[terminal(Some("s2"), 0)]), &events, 2_300), Some(RESTED));
    assert_eq!(look.agent.session.as_deref(), Some("s2"));
}

#[test]
fn an_agent_nobody_records_is_heard_when_its_terminal_goes_quiet() {
    let mut look = Look::new(Agent { session: None, ..agent() }, S, BEGAN);
    assert_eq!(look.news(BEGAN, Some(&[terminal(None, 5_000)]), &[], 6_000), None, "it was already quiet");
    assert_eq!(look.news(BEGAN, Some(&[terminal(None, 50)]), &[], 7_000), None);
    assert_eq!(look.news(BEGAN, Some(&[terminal(None, 999)]), &[], 8_000), None);
    assert_eq!(look.news(BEGAN, Some(&[terminal(None, 1_000)]), &[], 8_001), Some(News::Silent));
}

#[test]
fn a_turn_left_open_in_a_silent_terminal_is_news_after_a_long_while() {
    let events = worked(vec![event(Kind::ModelCall, 1_100)]);
    let silent = |now: u64| fresh().news(BEGAN, Some(&[terminal(Some("s1"), 90_000)]), &events, now);
    assert_eq!(silent(BEGAN + 14_999), None, "what was silent before the wait does not count");
    assert_eq!(silent(BEGAN + 15_000), Some(News::Silent));
    assert_eq!(news(&events, 90_000), None, "one that writes is at work");
}

#[test]
fn an_agent_at_rest_says_how_it_stands_and_one_at_work_does_not() {
    let rest = |events: Vec<AgentEvent>| News::at_rest(&assistant::session_rows(&events)[0], &events, 5_000);
    assert_eq!(rest(worked(vec![])), None);
    assert_eq!(rest(worked(vec![event(Kind::PermissionRequest, 2_000)])), None);
    assert_eq!(rest(worked(vec![event(Kind::TurnEnd, 2_000)])), Some((RESTED, false)));
    assert_eq!(rest(worked(vec![event(Kind::Error, 2_000)])), Some((News::Failed, false)));
    assert_eq!(rest(worked(vec![event(Kind::SessionEnd, 2_000)])), Some((News::Ended, false)));
    assert_eq!(rest(worked(vec![with(Kind::ToolStart, 2_000, |e| e.tool = Some("AskUserQuestion".into()))])), Some((News::Asking, false)));
    // What it left running may give it another turn.
    let sub_agent = with(Kind::SubagentStart, 1_500, |e| e.call_id = Some("a1".into()));
    for (left, words) in [(sub_agent, "cerró su turno y espera 1 subagente"), (left_on(), "cerró su turno y espera 1 proceso en segundo plano")] {
        let (news, goes_on) = rest(worked(vec![left, event(Kind::TurnEnd, 2_000)])).unwrap();
        assert_eq!((news.says().as_str(), goes_on), (words, true));
    }
    assert_eq!(rest(worked(vec![left_on(), declares(), event(Kind::TurnEnd, 2_000)])), Some((RESTED, false)));
}

#[test]
fn its_last_words_are_the_newest_since_the_wait_without_secrets() {
    let said_at = |kind: Kind, ts: u64, text: &str| with(kind, ts, |e| e.text = Some(text.to_owned()));
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let events = vec![
        said_at(Kind::Message, 900, "antes"), said_at(Kind::Message, 1_500, "falta la fecha"),
        with(Kind::Message, 1_800, |e| { e.text = Some("de un subagente".into()); e.actor_id = Some("a1".into()); }),
        event(Kind::TurnEnd, 2_000),
    ];
    assert_eq!(said(&events, "s1", BEGAN).as_deref(), Some("falta la fecha"));
    assert_eq!(said(&events[..1], "s1", BEGAN), None);
    assert_eq!(said(&events, "s2", 0), None);
    let events = [said_at(Kind::Message, 1_500, "uno"), said_at(Kind::TurnEnd, 2_000, &format!("usa {secret}"))];
    let last = said(&events, "s1", BEGAN).unwrap();
    assert!(last.starts_with("usa ") && !last.contains(&secret), "a turn may carry its answer in its own end: {last}");
    let long = format!("principio{}final", " y más".repeat(2_000));
    let kept = both_ends(&long, SAID_CHARS);
    assert!(count(&kept) <= SAID_CHARS && kept.starts_with("principio") && kept.ends_with("final"));
}

#[test]
fn the_minutes_are_whole_and_within_reason() {
    for (given, expected) in [(json!({}), Ok(None)), (json!({"minutes": null}), Ok(None)), (json!({"minutes": 5}), Ok(Some(5))),
        (json!({"minutes": "15"}), Ok(Some(15))), (json!({"minutes": 1.5}), Ok(Some(2))), (json!({"minutes": 720}), Ok(Some(720))),
        // Some models fill in every argument.
        (json!({"minutes": 0}), Ok(None)), (json!({"minutes": " "}), Ok(None))] {
        assert_eq!(minutes(&given), expected, "{given}");
    }
    for wrong in [json!(-3), json!(721), json!("mucho"), json!([5])] {
        assert_eq!(minutes(&json!({"minutes": wrong})).unwrap_err(), "«minutes» va de 1 a 720");
    }
}
