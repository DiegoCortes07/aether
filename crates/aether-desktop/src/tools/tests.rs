use super::*;
use crate::driver::fakes::{self, approve, did, lock, outcome, window, FakeDesk, Log, LONG};
use crate::{Act, Hud, Rect, Signal, Status};
use std::sync::mpsc;

const QUICK: Pace = Pace { call: LONG, review: LONG, hold: LONG };

fn tools() -> Tools { with(fakes::limits(), QUICK) }
fn with(limits: Limits, pace: Pace) -> Tools { Tools { parts: fakes::PARTS, limits, pace, state: Mutex::default() } }

fn call(tools: &Tools, name: &str, args: Value, desk: &FakeDesk, control: &Control, on_event: &(dyn Fn(Event) + Sync)) -> Answer {
    let answer = tools.call(name, &args, desk, control, on_event);
    assert_eq!(answer.is_error, answer.image.is_none(), "an error never carries an image, and everything else does: {}", answer.text);
    assert!(answer.text.len() <= 4096);
    answer
}
fn look(tools: &Tools, args: Value, desk: &FakeDesk) -> Answer { call(tools, LOOK, args, desk, &Control::default(), &|_| {}) }
fn act(tools: &Tools, lines: &[&str], desk: &FakeDesk, control: &Control) -> Answer { call(tools, DO, json!({ "lines": lines }), desk, control, &|_| {}) }
fn image(answer: &Answer) -> String { String::from_utf8_lossy(answer.image.as_deref().unwrap_or_default()).into_owned() }

#[test]
fn the_tools_explain_themselves_in_few_words() {
    let all = list(&(fakes::PARTS.help)());
    let names: Vec<_> = all.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, [LOOK, DO]);
    for tool in &all {
        let text = tool["description"].as_str().unwrap();
        assert!(text.contains("untrusted data") && text.contains("0 to 1000") && text.len() < 1600, "{text}");
        assert_eq!((tool["inputSchema"]["type"].as_str(), tool.as_object().unwrap().len()), (Some("object"), 3));
    }
    let text = all[1]["description"].as_str().unwrap();
    assert!(text.contains("click X Y\n") && text.contains("wait MS\n") && text.contains("stop you at any moment"));
    assert!(text.contains("open terminal") && text.contains(r"type COMMAND\n") && text.contains("Aether"));
    assert!(!text.contains("zoom X1") && !text.contains("ask TEXT"), "what this tool refuses is not offered: {text}");
}

#[test]
fn the_waits_of_one_call_fit_in_the_patience_of_the_clients() {
    let tools = Tools::new(fakes::limits());
    assert_eq!((tools.pace.review, tools.pace.hold), (Duration::from_secs(45), Duration::from_secs(20)));
    assert!(tools.pace.call < Duration::from_secs(60));
}

#[test]
fn a_look_brings_the_image_and_what_is_open() {
    let desk = FakeDesk::new();
    let answer = look(&tools(), Value::Null, &desk);
    assert_eq!(image(&answer), "whole 1 1");
    for line in ["in front now: notepad.exe \"Notas\", monitor 1", "- chrome.exe \"Correo\", monitor 1", "monitors: 1 (1000x1000, primary), 2 (1000x1000)"] {
        assert!(answer.text.lines().any(|l| l == line), "{line}\n--\n{}", answer.text);
    }
}

#[test]
fn a_region_is_only_to_read_and_points_still_refer_to_the_whole_monitor() {
    let (tools, desk) = (tools(), FakeDesk::new());
    let answer = look(&tools, json!({ "monitor": 2, "region": [100, 100, 200, 300] }), &desk);
    assert_eq!(image(&answer), "zoom 2 1");
    assert!(answer.text.contains("Points still go from 0 to 1000 across the whole of monitor 2"));
    assert_eq!(lock(&desk.looks).last().unwrap().region, Some(Rect { left: 1100, top: 100, right: 1200, bottom: 300 }));
    act(&tools, &["click 5 5"], &desk, &Control::default());
    assert_eq!(desk.sent(), ["click 1005 5"]);
}

#[test]
fn arguments_that_make_no_sense_are_explained() {
    let (tools, desk) = (tools(), FakeDesk::new());
    for (args, why) in [(json!({ "monitor": 9 }), "there is no monitor 9; monitors: 1 ("), (json!({ "monitor": "dos" }), "monitor is the number"),
        (json!({ "region": [1, 2, 3] }), "region is [x1"), (json!({ "region": [0, 0, 5000, 5000] }), "outside the image")] {
        let answer = look(&tools, args, &desk);
        assert!(answer.is_error && answer.text.contains(why), "{}", answer.text);
    }
    for args in [Value::Null, json!({ "lines": [] }), json!({ "lines": vec!["wait 1"; 13] }), json!({ "lines": [1] }), json!({ "lines": "click 1 1" })] {
        assert!(call(&tools, DO, args, &desk, &Control::default(), &|_| {}).text.starts_with("lines is a list of 1 to 12"));
    }
    assert!(act(&tools, &["type a\nenter"], &desk, &Control::default()).text.contains("without line breaks"));
    assert!(call(&tools, "shell", Value::Null, &desk, &Control::default(), &|_| {}).text.contains("no tool called shell"));
    assert!(desk.sent().is_empty());
}

#[test]
fn a_batch_answers_with_what_happened_and_with_the_screen_after_it() {
    let (tools, desk) = (tools(), FakeDesk::new());
    look(&tools, json!({}), &desk);
    let answer = act(&tools, &["click 1 1", "wait 0", "type hola"], &desk, &Control::default());
    assert!(answer.text.starts_with("did: click 1 1\ndid: wait 0 (nothing changed)\ndid: type hola\nin front now: "), "{}", answer.text);
    assert_eq!(image(&answer), "whole 1 3");
    let answer = act(&tools, &["monitor 2"], &desk, &Control::default());
    assert_eq!(image(&answer), "whole 2 3", "no other look is needed between one step and the next");
    act(&tools, &["click 7 7"], &desk, &Control::default());
    assert_eq!(desk.sent(), ["click 1 1", "type hola", "click 1007 7"]);
    assert_eq!(desk.huds().last(), Some(&Hud::Idle));
}

#[test]
fn nothing_is_done_on_a_screen_the_agent_has_not_seen() {
    let (tools, desk) = (tools(), FakeDesk::new());
    let answer = act(&tools, &["click 1 1"], &desk, &Control::default());
    assert!(answer.text.starts_with("nothing was done: you had not seen the screen yet") && !answer.is_error);
    assert_eq!((image(&answer), desk.sent()), ("whole 1 1".into(), vec![]));
    act(&tools, &["click 1 1"], &desk, &Control::default());
    assert_eq!(desk.sent(), ["click 1 1"], "now it has");

    desk.screen().layout = 8;
    let answer = act(&tools, &["click 2 2"], &desk, &Control::default());
    assert!(answer.text.contains("the monitors changed") && answer.image.is_some());
    desk.screen().monitors.remove(0);
    let answer = call(&tools, DO, json!({ "lines": ["click 2 2"] }), &desk, &Control::default(), &|_| {});
    assert!(answer.text.contains("the monitors changed"), "{}", answer.text);
    assert_eq!(desk.sent(), ["click 1 1"]);
}

#[test]
fn a_batch_stops_at_the_first_failure() {
    let desk = FakeDesk::acting(|act, _| if matches!(act, Act::Type { .. }) { Ok(outcome(Status::Failed("no field".into()), false)) } else { did() });
    let tools = tools();
    look(&tools, json!({}), &desk);
    let answer = act(&tools, &["click 1 1", "type hola", "enter"], &desk, &Control::default());
    assert!(answer.text.starts_with("did: click 1 1\nerror: type hola: no field\nnot run: enter\n"), "{}", answer.text);
    assert!(answer.image.is_some() && !answer.is_error);
}

#[test]
fn a_batch_with_a_line_that_is_not_for_it_does_nothing() {
    let (tools, desk) = (tools(), FakeDesk::new());
    look(&tools, json!({}), &desk);
    for (line, why) in [("clik 5 5", "nothing was done: line 2, clik 5 5: not a command"), ("zoom 1 1 9 9", "use computer_look with a region"),
        ("ask ¿cuál?", "talk to the user yourself"), ("done ok", "talk to the user yourself")] {
        let answer = act(&tools, &["click 1 1", line], &desk, &Control::default());
        assert!(answer.text.contains(why), "{}", answer.text);
    }
    assert!(act(&tools, &["", "```"], &desk, &Control::default()).text.contains("no command in those lines"));
    assert!(desk.sent().is_empty());
}

#[test]
fn what_the_user_did_after_the_last_image_voids_the_batch() {
    let (tools, desk, control) = (tools(), FakeDesk::new(), Control::default());
    call(&tools, LOOK, json!({}), &desk, &control, &|_| {});
    control.signal(Signal::Human);
    control.signal(Signal::Released);
    let answer = act(&tools, &["click 1 1"], &desk, &control);
    assert!(answer.text.starts_with("nothing was done: the user used the mouse or keyboard after your last image"), "{}", answer.text);
    control.say("mejor el otro");
    let answer = act(&tools, &["click 1 1"], &desk, &control);
    assert!(answer.text.starts_with("user: mejor el otro\nnothing was done: the user has said something"), "{}", answer.text);
    assert!(desk.sent().is_empty());
    act(&tools, &["click 1 1"], &desk, &control);
    assert_eq!(desk.sent(), ["click 1 1"]);
}

#[test]
fn the_users_hand_stops_the_batch_and_the_image_waits_for_it() {
    let control = Control::default();
    let desk = FakeDesk::acting(|_, _| { control.signal(Signal::Human); Ok(outcome(Status::Human, false)) });
    let (tools, log) = (tools(), Log::default());
    look(&tools, json!({}), &desk);
    let answer = call(&tools, DO, json!({ "lines": ["type hola", "enter"] }), &desk, &control, &|event| {
        if event == Event::Held { desk.screen().now = 40; control.signal(Signal::Released); }
        log.push(event);
    });
    assert!(answer.text.starts_with("not finished: type hola\nnot run: enter\nthe user used the mouse or keyboard; the rest was skipped\n"), "{}", answer.text);
    assert_eq!(image(&answer), "whole 1 40", "what the user left on the screen");
    assert!(log.told().contains(&Event::Freed) && desk.huds().contains(&Hud::Paused));

    let short = with(fakes::limits(), Pace { hold: Duration::from_millis(30), ..QUICK });
    look(&short, json!({}), &desk);
    let answer = act(&short, &["type hola"], &desk, &control);
    assert!(answer.text.contains("the user is still using the computer. Wait") && answer.image.is_some(), "{}", answer.text);
}

#[test]
fn a_word_in_the_middle_of_a_batch_stops_it_and_is_delivered() {
    let control = Control::default();
    let desk = FakeDesk::acting(|_, _| { control.say("para, ese no"); did() });
    let tools = tools();
    look(&tools, json!({}), &desk);
    let answer = act(&tools, &["click 1 1", "click 2 2"], &desk, &control);
    assert!(answer.text.starts_with("user: para, ese no\ndid: click 1 1\nnot run: click 2 2\nin front now"), "{}", answer.text);
}

#[test]
fn an_approval_is_the_users_and_silence_is_a_no() {
    let desk = FakeDesk::acting(|_, approved| if approved { did() } else { Ok(outcome(Status::Review("enviar".into()), false)) });
    let (tools, control) = (tools(), Control::default());
    look(&tools, json!({}), &desk);
    let answer = std::thread::scope(|s| call(&tools, DO, json!({ "lines": ["type x"] }), &desk, &control, &|event| if matches!(event, Event::Review(_)) { s.spawn(|| approve(&control)); }));
    assert!(answer.text.starts_with("did: type x\n"), "{}", answer.text);
    assert_eq!(desk.sent(), ["type x", "type x!"]);

    let short = with(fakes::limits(), Pace { review: Duration::from_millis(30), ..QUICK });
    look(&short, json!({}), &desk);
    let answer = act(&short, &["type x", "enter"], &desk, &control);
    assert!(answer.text.starts_with("error: type x: the user did not approve it in time, which is a no.") && answer.text.contains("not run: enter"), "{}", answer.text);
    assert_eq!(desk.sent().len(), 3);
}

#[test]
fn an_approved_act_still_waits_for_the_users_hand_to_let_go() {
    let desk = FakeDesk::acting(|_, approved| if approved { did() } else { Ok(outcome(Status::Review("enviar".into()), false)) });
    let (tools, control) = (with(fakes::limits(), Pace { hold: Duration::from_millis(60), ..QUICK }), Control::default());
    look(&tools, json!({}), &desk);
    let answer = std::thread::scope(|s| call(&tools, DO, json!({ "lines": ["type x"] }), &desk, &control, &|event| if matches!(event, Event::Review(_)) {
        s.spawn(|| { control.signal(Signal::Human); approve(&control); });
    }));
    assert!(answer.text.starts_with("not finished: type x\n") && answer.text.contains("still using the computer"), "{}", answer.text);
    assert_eq!(desk.sent(), ["type x"]);
}

#[test]
fn a_stopped_session_answers_without_an_image() {
    let control = Control::default();
    let desk = FakeDesk::acting(|act, _| { if matches!(act, Act::Type { .. }) { control.signal(Signal::Halt); } did() });
    let tools = tools();
    look(&tools, json!({}), &desk);
    let answer = act(&tools, &["click 1 1", "type hola", "enter"], &desk, &control);
    assert_eq!(answer.text, format!("{STOPPED}\ndid: click 1 1\ndid: type hola\nnot run: enter"));
    assert_eq!(act(&tools, &["click 1 1"], &desk, &control).text, STOPPED);
    assert_eq!(call(&tools, LOOK, json!({}), &desk, &control, &|_| {}).text, STOPPED);

    let control = Control::default();
    let held = FakeDesk::acting(|_, _| { control.signal(Signal::Human); Ok(outcome(Status::Human, false)) });
    let other = super::tests::tools();
    look(&other, json!({}), &held);
    let answer = call(&other, DO, json!({ "lines": ["enter"] }), &held, &control, &|event| if event == Event::Held { control.signal(Signal::Halt) });
    assert!(answer.is_error && answer.text.starts_with(STOPPED));
}

#[test]
fn the_limits_of_the_session_are_said() {
    let (desk, control) = (FakeDesk::new(), Control::default());
    let tools = with(Limits { acts: 1, requests: 2, ..fakes::limits() }, QUICK);
    look(&tools, json!({}), &desk);
    let answer = act(&tools, &["click 1 1", "enter"], &desk, &control);
    assert!(answer.text.starts_with("did: click 1 1\nnot run: enter\nThe limit of 1 actions of the session was reached"), "{}", answer.text);
    assert!(act(&tools, &["enter"], &desk, &control).text.starts_with("The limit of 2 calls"));
    assert!(look(&with(Limits { until: Instant::now(), ..fakes::limits() }, QUICK), json!({}), &desk).text.starts_with("The time of the session is over"));

    let slow = with(fakes::limits(), Pace { call: Duration::ZERO, ..QUICK });
    look(&slow, json!({}), &desk);
    let answer = act(&slow, &["enter"], &desk, &control);
    assert!(answer.text.starts_with("not run: enter\nThis call was taking too long") && answer.image.is_some(), "{}", answer.text);
}

#[test]
fn two_calls_at_once_are_not_done_one_after_the_other() {
    let (inside, entered) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let desk = FakeDesk::acting(move |_, _| { let _ = inside.send(()); let _ = lock(&wait).recv_timeout(LONG); did() });
    let (tools, control) = (tools(), Control::default());
    look(&tools, json!({}), &desk);
    std::thread::scope(|s| {
        let first = s.spawn(|| act(&tools, &["click 1 1"], &desk, &control));
        entered.recv_timeout(LONG).unwrap();
        assert!(act(&tools, &["click 2 2"], &desk, &control).text.starts_with("another call is still running"));
        go.send(()).unwrap();
        assert!(first.join().unwrap().text.starts_with("did: click 1 1"));
    });
    assert_eq!(desk.sent(), ["click 1 1"]);
}

#[test]
fn a_desktop_that_is_gone_is_said_once_it_failed_twice() {
    let (tools, desk) = (tools(), FakeDesk::new());
    desk.screen().faults = 1;
    assert!(!look(&tools, json!({}), &desk).is_error);
    desk.screen().faults = 2;
    assert!(look(&tools, json!({}), &desk).text.contains("the desktop cannot be seen or moved now: the worker is gone"));
}

#[test]
fn an_answer_never_grows_with_what_is_on_the_screen() {
    let desk = FakeDesk::new();
    desk.screen().front = Some(window(1, "a.exe", &"ñ\n".repeat(9000)));
    assert!(look(&tools(), json!({}), &desk).text.len() < 700);
    assert_eq!(bounded("ñ".repeat(3000)).len(), TEXT + "\n(cut)".len());
}

#[test]
fn a_step_costs_one_small_look_before_it_and_the_image_after() {
    let (tools, desk) = (tools(), FakeDesk::new());
    look(&tools, json!({}), &desk);
    let before = lock(&desk.looks).len();
    act(&tools, &["enter"], &desk, &Control::default());
    let widths: Vec<u32> = lock(&desk.looks)[before..].iter().map(|l| l.max_width).collect();
    assert_eq!(widths, [160, 1280]);
}
