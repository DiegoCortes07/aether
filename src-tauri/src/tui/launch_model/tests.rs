use super::*;
use crate::aether::{Aether, AetherEvent};
use std::sync::{mpsc::{Receiver, Sender}, Arc};

#[test]
fn opencode_picker_prefers_a_requested_or_recommended_model_and_allows_no_model() {
    let model = "opencode/deepseek-v4.1-flash-free";
    for (models, preferred, expected) in [
        (vec![model.into()], None, model),
        (vec![model.into()], Some(model.into()), model),
        (Vec::new(), None, ""),
    ] {
        let mut picker = Picker::for_local_launch(crate::aether::LaunchSelection {
            program: "opencode".into(), id: "launch".into(),
            catalog_available: !models.is_empty(),
            recommended: (!models.is_empty()).then(|| model.into()),
            models, preferred, ..Default::default()
        });
        assert_eq!(picker.launch_id(), Some("launch"));
        if expected.is_empty() { assert!(picker.row_text(0).contains("Sin elegir modelo")); }
        assert_eq!(picker.launch_enter().unwrap().model, expected);
    }
}

fn until(mut ready: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(std::time::Instant::now() < end, "launch handoff timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The words of the conversation as it is drawn, without its frames nor its line breaks.
fn conversation(panel: &Panel) -> String {
    let drawn = panel.rendered_rows().iter().flat_map(|line| line.spans.iter().map(|span| span.content.to_string()).chain([" ".to_owned()])).collect::<String>();
    drawn.replace(['│', '▌'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The picker opens by itself for the request the panel just sent; nothing is chosen, asked nor started yet.
fn open_the_picker(state: &mut State, picker: &mut Picker, panel: &mut Panel, aether: &Aether) {
    until(|| { panel.poll(); !panel.busy() });
    assert!(sync_launch_picker(state, picker, panel, true));
    ensure_picker_open(state, picker, panel, aether);
    // For eligible requests Enter chooses this PC first. It must not confirm the model or launch anything.
    if aether.launch_selection().is_some_and(|choice| choice.cloud_available) {
        assert!(picker.row_text(0).contains("Este PC"), "the first row must be the local destination");
        press_enter(state, picker, panel);
        ensure_picker_open(state, picker, panel, aether);
    }
}

/// Enter in the picker, as its key reaches it.
fn press_enter(state: &mut State, picker: &mut Picker, panel: &mut Panel) {
    let action = state.handle(event::KeyEvent::new(KeyCode::Enter, event::KeyModifiers::NONE));
    assert_eq!(action, Action::ModalChoose);
    act_launch_picker(&action, picker, panel);
}

/// The launch just chosen runs whole, with no question in between nor after it, and the picker closes. What the chat
/// shows then.
fn launched_with_no_question(state: &mut State, picker: &mut Picker, panel: &mut Panel, aether: &Aether) -> String {
    until(|| {
        panel.poll();
        assert!(!panel.asking(), "the choice on the screen is the confirmation: {}", conversation(panel));
        !panel.busy()
    });
    assert!(sync_launch_picker(state, picker, panel, true) && state.modal.is_none() && picker.launch_id().is_none(), "the picker closes");
    assert_eq!(panel.question_keys(), keys::Question::None);
    assert!(aether.launch_selection().is_none() && aether.launch_approval().is_none() && aether.question_expires().is_none());
    conversation(panel)
}

/// What the chat says of the choice, which is left alone: neither the sentence that asked for it nor a card stays.
fn only_the_choice(text: &str) -> &str {
    for asked in ["Elige ", "«sí»", "Falta confirmar", "cambiar modelo"] { assert!(!text.contains(asked), "«{asked}» is still there: {text}"); }
    text.split(super::chat::CHOICE_TITLE).nth(1).unwrap_or_else(|| panic!("the choice is not shown: {text}"))
}

/// Enter on the model of a Claude Code launch choice: the model is kept and its effort step (2/2) opens, its cursor on
/// the model's own default; nothing is chosen yet and the request is still waiting.
fn enter_the_model(state: &mut State, picker: &mut Picker, panel: &mut Panel, aether: &Aether) {
    let model = picker.launch_model().map(str::to_owned);
    press_enter(state, picker, panel);
    assert!(aether.launch_approval().is_none() && picker.launch_id().is_some(), "the model alone is not the choice");
    assert_eq!(picker.launch_model().map(str::to_owned), model, "the effort step is of the model chosen");
    let under = (0..picker.len()).map(|i| picker.row_text(i)).find(|row| row.starts_with(tree::CURSOR)).unwrap_or_default();
    assert!(under.contains("por defecto"), "the effort starts on the model's default: {under}");
}

/// The picker opens by itself on the requested model and starts nothing; its Enter is the whole confirmation: the agent
/// starts at once and the chat asks nothing. `launches`: how many the host has started.
pub(crate) fn test_launch_from_the_picker(aether: Arc<Aether>, events: Receiver<AetherEvent>, request: &str, task: &str, model: &str, launches: impl Fn() -> usize) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit(request);
    let (mut state, mut picker) = (State::default(), Picker::default());
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    assert_eq!(picker.launch_model(), Some(model), "the requested model is preselected");
    assert!(conversation(&panel).contains("Elige un modelo de OpenCode, o continúa sin elegirlo, para lanzar el agente."), "{}", conversation(&panel));
    assert_eq!(launches(), 0, "opening the picker starts nothing");

    picker.show(120, 50);
    press_enter(&mut state, &mut picker, &mut panel);
    let text = launched_with_no_question(&mut state, &mut picker, &mut panel, &aether);
    assert_eq!(launches(), 1, "{text}");
    let choice = only_the_choice(&text);
    assert!(choice.contains(model) && choice.contains(task), "{text}");
}

/// Several launches that start with one choice: with all of them started nothing waits for the user, and no row says so. A
/// message of the user's is not what ends the wait, because there is none.
pub(crate) fn test_launches_started_with_one_choice(aether: Arc<Aether>, request: &str, model: &str, names: &[&str]) {
    let mut panel = Panel::new(aether.clone(), std::sync::mpsc::channel().1);
    panel.set_console_events(aether.console_events());
    panel.submit(request);
    let (mut state, mut picker) = (State::default(), Picker::default());
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    const WAITS: &str = "Esperando tu elección";
    assert_eq!(conversation(&panel).matches(WAITS).count(), 1, "{}", conversation(&panel));
    picker.show(120, 50);
    let id = picker.launch_id().expect("the picker is open").to_owned();
    panel.choose_launch(&id, provider::Launch { model: model.to_owned(), ..Default::default() }, picker.launch_accepts());
    let text = launched_with_no_question(&mut state, &mut picker, &mut panel, &aether);
    for name in names { assert!(text.contains(&format!("✦ {name} ")), "no card of {name}: {text}"); }
    assert!(!text.contains(WAITS), "{text}");
}

/// What the screen had no room to say is never settled by its Enter, be it a risk (`risky`) or not: the card asks, and
/// «cambiar modelo» opens the picker again under an id of its own. Chosen with all of it on screen, the agent starts with no
/// question.
pub(crate) fn test_launch_from_a_short_screen(aether: Arc<Aether>, events: Receiver<AetherEvent>, risky: bool, launches: impl Fn() -> usize) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("lanza una misión");
    let (mut state, mut picker) = (State::default(), Picker::default());
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    let danger = panel.launch_selection().expect("the choice is open").facts.danger;
    assert_eq!(!danger.is_empty(), risky);
    assert!(!risky || conversation(&panel).contains("Ojo: el encargo"), "{}", conversation(&panel));
    // Four lines inside its frame: the rows of the list take three.
    picker.show(80, 6);
    assert_eq!(picker.launch_accepts(), None);
    let model = picker.launch_model().expect("a model is preselected").to_owned();
    enter_the_model(&mut state, &mut picker, &mut panel, &aether);
    press_enter(&mut state, &mut picker, &mut panel);
    until(|| { panel.poll(); !panel.busy() });
    let asked = aether.launch_approval().expect("the launch still asks").id;
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true) && state.modal.is_none());
    panel.poll();
    assert!(panel.asking() && panel.question_keys() == if risky { keys::Question::Danger } else { keys::Question::Plain });
    assert_eq!(launches(), 0);

    assert_eq!(panel.submit("cambiar modelo"), crate::tui::Submit::Sent);
    panel.poll();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true), "the explicit request reopens the picker");
    let reopened = picker.launch_id().expect("the reopened picker has its own scope").to_owned();
    assert_ne!(reopened, asked);
    assert!(!aether.cancel_launch_selection(&asked), "the stale approval cannot cancel the new choice");

    // The same choice, with all of it on the screen.
    panel.choose_launch(&reopened, provider::Launch { model, ..Default::default() }, Some(&danger));
    let text = launched_with_no_question(&mut state, &mut picker, &mut panel, &aether);
    assert_eq!(launches(), 1, "{text}");
    assert!(text.contains(super::chat::CHOICE_TITLE), "what starts is the choice made again, not the card before it: {text}");
}

fn ensure_picker_open(state: &State, picker: &Picker, panel: &Panel, aether: &Aether) {
    assert!(picker.launch_id().is_some(), "the automatic picker is open");
    assert_eq!(state.modal, Some(Modal::Provider));
    assert!(panel.launch_selection().is_some() && aether.launch_approval().is_none());
}

pub(crate) fn test_busy_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, entered: Receiver<()>, release: Sender<()>, arm_wait: Arc<std::sync::atomic::AtomicBool>) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea una misión con Claude sin tarea");
    let mut state = State::default();
    let mut picker = Picker::default();
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    arm_wait.store(true, std::sync::atomic::Ordering::SeqCst);
    let key = |code| event::KeyEvent::new(code, event::KeyModifiers::NONE);
    // No family has to be chosen first: Enter keeps the model under the cursor and opens its effort, and the second
    // Enter chooses both.
    assert!(aether.launch_approval().is_none() && !panel.busy() && picker.launch_id().is_some());
    enter_the_model(&mut state, &mut picker, &mut panel, &aether);
    press_enter(&mut state, &mut picker, &mut panel);
    entered.recv_timeout(Duration::from_secs(4)).expect("choose worker reached the post-approval gate");
    assert!(aether.launch_approval().is_some());
    panel.poll();
    sync_launch_picker(&mut state, &mut picker, &panel, true);
    assert!(panel.busy());
    panel.submit("sí");
    assert_eq!(panel.queued(), ["sí"]);
    let action = state.handle(key(KeyCode::Esc));
    assert_eq!(action, Action::ModalClose, "picker must still own Esc after poll while the worker is busy");
    assert!(!panel.asking(), "the confirmation must not appear until the worker joins");
    act_launch_picker(&action, &mut picker, &mut panel);
    assert!(aether.launch_approval().is_none());
    release.send(()).unwrap();
    until(|| { panel.poll(); !panel.busy() && panel.queue_len() == 0 });
    assert!(!sync_launch_picker(&mut state, &mut picker, &panel, true));
    assert!(state.modal.is_none());
    assert_eq!(panel.question_keys(), keys::Question::None);
    assert!(!panel.asking());
    assert!(aether.question_expires().is_none());
    // Withdrawn while it was being prepared: the chat never says it was chosen.
    assert!(!conversation(&panel).contains(super::chat::CHOICE_TITLE), "{}", conversation(&panel));
}

/// The picker is on screen, so the selection behind it must not run out under the user's hands: `age` leaves it a few
/// milliseconds from its deadline, and the picker, ticked more often than that deadline, is still there with its selection
/// well after the deadline would have passed.
pub(crate) fn test_launch_picker_outlives_deadline(aether: Arc<Aether>, events: Receiver<AetherEvent>, age: impl Fn()) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea un agente Claude sin tarea");
    let mut state = State::default();
    let mut picker = Picker::default();
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    let id = picker.launch_id().map(str::to_owned).expect("the picker is open");
    age();
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(40));
        sync_launch_picker(&mut state, &mut picker, &panel, true);
        assert!(state.modal.is_some() && picker.launch_id() == Some(id.as_str()), "the picker closed by itself");
    }
    assert!(panel.launch_selection().is_some_and(|s| s.id == id), "the request is still waiting for the user's choice");
}

pub(crate) fn test_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, cancel: bool) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea un agente Claude sin tarea");
    let mut state = State::default();
    let mut picker = Picker::default();
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    // The choice opens on the recommended model with every model listed: no family has to be chosen first. Its
    // families are a filter: Tab turns one on and Shift+Tab back to «todas», and neither is a choice.
    assert_eq!((picker.launch_model(), picker.group_on()), (Some("claude-opus-5-6"), Some(0)));
    let tab = state.handle(event::KeyEvent::new(KeyCode::Tab, event::KeyModifiers::NONE));
    assert_eq!(tab, Action::ModalGroup(true));
    assert!(picker.cycle_group(true) && picker.group_on() == Some(1));
    assert!(aether.launch_approval().is_none() && !panel.busy() && picker.launch_id().is_some(), "a family is not a choice");
    assert_eq!(state.handle(event::KeyEvent::new(KeyCode::BackTab, event::KeyModifiers::SHIFT)), Action::ModalGroup(false));
    assert!(picker.cycle_group(false) && picker.group_on() == Some(0));
    assert!(picker.pick(1));
    assert_eq!(picker.launch_model(), Some("claude-opus-5-6"));
    // A click outside the picker is not a choice nor a cancel: the request stays pending and the picker stays open.
    let stray = event::MouseEvent { kind: event::MouseEventKind::Down(event::MouseButton::Left), column: 0, row: 29, modifiers: event::KeyModifiers::NONE };
    let view = mouse::View { area: Rect::new(0, 0, 120, 30), content: None, modal: true, help: false, chat: true, picker: &picker, preview: None, input_rows: 1, typing: false };
    let action = mouse::act(&view, stray);
    assert_eq!(action, Action::None);
    act_launch_picker(&action, &mut picker, &mut panel);
    assert!(panel.launch_selection().is_some(), "a click outside must not cancel the pending launch");
    sync_launch_picker(&mut state, &mut picker, &panel, true);
    assert!(picker.launch_id().is_some() && state.modal.is_some(), "the picker stays drawn");
    assert!(!terminal_keys_allowed(&state, true, false), "an attached terminal cannot receive picker keys");
    assert_eq!(panel.question_keys(), keys::Question::None);
    picker.show(120, 50);
    enter_the_model(&mut state, &mut picker, &mut panel, &aether);
    press_enter(&mut state, &mut picker, &mut panel);
    // Wait for the real backend to derive the approval, but leave the chooser on screen.
    until(|| aether.launch_approval().is_some());
    if cancel {
        let action = state.handle(event::KeyEvent::new(KeyCode::Esc, event::KeyModifiers::NONE));
        assert_eq!(action, Action::ModalClose);
        act_launch_picker(&action, &mut picker, &mut panel);
        until(|| { panel.poll(); !panel.busy() });
        assert_eq!(panel.question_keys(), keys::Question::None);
        assert!(!panel.asking(), "a late notification cannot restore or pause on the withdrawn card");
        assert!(!sync_launch_picker(&mut state, &mut picker, &panel, true));
        assert!(aether.question_expires().is_none());
        return;
    }
    let text = launched_with_no_question(&mut state, &mut picker, &mut panel, &aether);
    assert!(only_the_choice(&text).contains("claude-opus-5-6"), "{text}");
    assert!(terminal_keys_allowed(&state, true, false), "modal dismissal restores attached routing when focused");
}

/// A Gentle Shell mission through the picker's three steps (profile, model, effort) with the keys alone: Enter on each
/// keeps what is preselected, no provider has to be chosen first, nothing is chosen before the last one, and that one
/// starts the agent with the profile, the model and the effort. The request named `antigravity/gemini-4-neon` and nothing
/// else; `opus-sonnet-deepseek` (Opus, medium) is what is recommended for `task`.
pub(crate) fn test_gentle_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, task: &str) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit(task);
    let mut state = State::default();
    let mut picker = Picker::default();
    open_the_picker(&mut state, &mut picker, &mut panel, &aether);
    let under_cursor = |picker: &Picker| (0..picker.len()).map(|i| picker.row_text(i)).find(|row| row.starts_with(tree::CURSOR)).unwrap_or_default();
    let all = |picker: &Picker| (0..picker.len()).map(|i| picker.row_text(i)).collect::<Vec<_>>();
    assert_eq!(picker.group_on(), Some(0), "the providers are a filter with «todos» on, not a step");
    let steps = [
        ("opus-sonnet-deepseek · claude-bridge/claude-opus-5-6 · medium  ★ 1.º para backend", "  sin perfil"),
        ("antigravity/gemini-4-neon (solicitado)", "  claude-bridge/claude-opus-5-6  ★ recomendado"),
        ("medium  ★ recomendado", "  por defecto · el del perfil: medium"),
    ];
    for (n, (preselected, also)) in steps.into_iter().enumerate() {
        assert_eq!(under_cursor(&picker), format!("{}{preselected}", tree::CURSOR), "step {}: {:?}", n + 1, all(&picker));
        assert!(all(&picker).iter().any(|row| row == also), "step {}: {:?}", n + 1, all(&picker));
        assert!(aether.launch_approval().is_none() && !panel.busy(), "step {}: nothing is chosen before the last Enter", n + 1);
        picker.show(120, 50);
        press_enter(&mut state, &mut picker, &mut panel);
        assert!(state.modal.is_some() && picker.launch_id().is_some(), "the picker stays on screen");
    }
    let text = launched_with_no_question(&mut state, &mut picker, &mut panel, &aether);
    let choice = only_the_choice(&text);
    for chosen in ["Gentle Shell", "antigravity/gemini-4-neon", "opus-sonnet-deepseek"] { assert!(choice.contains(chosen), "{text}"); }
}
