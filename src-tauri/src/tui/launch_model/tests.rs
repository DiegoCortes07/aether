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
        let mut picker = Picker::for_launch(crate::aether::LaunchSelection {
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

/// Enter on the model of a Claude Code launch choice: the model is kept and its effort step (2/2) opens, its cursor on
/// the model's own default; nothing is chosen yet and the request is still waiting.
fn enter_the_model(state: &mut State, picker: &mut Picker, panel: &mut Panel, aether: &Aether) {
    let model = picker.launch_model().map(str::to_owned);
    let action = state.handle(event::KeyEvent::new(KeyCode::Enter, event::KeyModifiers::NONE));
    assert_eq!(action, Action::ModalChoose);
    act_launch_picker(&action, picker, panel);
    assert!(aether.launch_approval().is_none() && picker.launch_id().is_some(), "the model alone is not the choice");
    assert_eq!(picker.launch_model().map(str::to_owned), model, "the effort step is of the model chosen");
    let under = (0..picker.len()).map(|i| picker.row_text(i)).find(|row| row.starts_with(tree::CURSOR)).unwrap_or_default();
    assert!(under.contains("por defecto"), "the effort starts on the model's default: {under}");
}

/// The recommended/requested model is highlighted in the automatically opened picker; confirmation stays separate.
pub(crate) fn test_launch_picker_before_confirmation(aether: Arc<Aether>, events: Receiver<AetherEvent>, request: &str, task: &str, model: &str) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit(request);
    let mut state = State::default();
    let mut picker = Picker::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        panel.poll();
        if !panel.busy() { sync_launch_picker(&mut state, &mut picker, &panel, true); }
        if !panel.busy() && picker.launch_id().is_some() { break; }
        assert!(std::time::Instant::now() < deadline,
            "launch picker timed out: busy={}, selection={:?}, approval={}, note={:?}, modal={:?}",
            panel.busy(), panel.launch_selection(), aether.launch_approval().is_some(), panel.note(), state.modal);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(state.modal, Some(Modal::Provider), "the launch picker opens before confirmation");
    assert!(aether.launch_approval().is_none(), "recommended model is not silently accepted");
    assert!(picker.launch_id().is_some());
    assert_eq!(picker.launch_model(), Some(model), "the requested/recommended model remains preselected");
    assert!(aether.launch_selection().is_some(), "selection stays pending until Enter");

    let action = state.handle(event::KeyEvent::new(KeyCode::Enter, event::KeyModifiers::NONE));
    assert_eq!(action, Action::ModalChoose);
    act_launch_picker(&action, &mut picker, &mut panel);
    until(|| { panel.poll(); !panel.busy() && aether.launch_approval().is_some() });
    sync_launch_picker(&mut state, &mut picker, &panel, true);
    let approval = aether.launch_approval().expect("Enter advances to the full launch card");
    assert!(state.modal.is_none(), "choosing closes the picker");
    assert!(aether.launch_selection().is_none(), "the choice is resolved into the visible card");
    let crate::aether::AetherEvent::Confirm { what, parts, danger, .. } = approval.card else { panic!("launch confirmation") };
    assert!(danger.is_empty(), "test requires an ordinary safe launch");
    assert!(what.contains(model) && what.contains(task), "{what}");
    assert!(parts.iter().any(|part| part.text.contains(model)), "{parts:?}");
    assert!(what.contains("cambiar modelo"), "the card preserves the route back to the picker");
    assert!(panel.asking(), "the full card remains the only pending approval");
    let id = approval.id;
    assert_eq!(panel.submit("cambiar modelo"), crate::tui::Submit::Sent);
    panel.poll();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true), "the explicit request reopens the existing picker");
    let reopened_id = picker.launch_id().expect("the reopened picker has its own scope").to_owned();
    assert_ne!(reopened_id, id, "a stale approval id cannot name the reopened choice");
    assert!(!aether.cancel_launch_selection(&id), "the stale approval scope cannot cancel the new choice");
    panel.choose_launch(&reopened_id, None, model, None);
    until(|| { panel.poll(); !panel.busy() });
    assert!(aether.launch_approval().is_some(), "rechoosing a validated model returns to a full approval card");
    assert!(!panel.asking() || panel.launch_selection().is_none());
}

fn ensure_picker_open(state: &State, picker: &Picker, panel: &Panel, aether: &Aether) {
    assert!(picker.launch_id().is_some(), "the automatic picker is open");
    assert_eq!(state.modal, Some(Modal::Provider));
    assert!(panel.launch_selection().is_some() && aether.launch_approval().is_none());
}

pub(crate) fn test_busy_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, entered: Receiver<()>, release: Sender<()>, arm_wait: Arc<std::sync::atomic::AtomicBool>) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea una misión con Claude sin tarea");
    until(|| { panel.poll(); !panel.busy() });
    let mut state = State::default();
    let mut picker = Picker::default();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    ensure_picker_open(&state, &picker, &panel, &aether);
    arm_wait.store(true, std::sync::atomic::Ordering::SeqCst);
    let key = |code| event::KeyEvent::new(code, event::KeyModifiers::NONE);
    // No family has to be chosen first: Enter keeps the model under the cursor and opens its effort, and the second
    // Enter chooses both.
    assert!(aether.launch_approval().is_none() && !panel.busy() && picker.launch_id().is_some());
    enter_the_model(&mut state, &mut picker, &mut panel, &aether);
    let action = state.handle(key(KeyCode::Enter));
    assert_eq!(action, Action::ModalChoose);
    act_launch_picker(&action, &mut picker, &mut panel);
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
}

/// The picker is on screen, so the selection behind it must not run out under the user's hands: `age` leaves it a few
/// milliseconds from its deadline, and the picker, ticked more often than that deadline, is still there with its selection
/// well after the deadline would have passed.
pub(crate) fn test_launch_picker_outlives_deadline(aether: Arc<Aether>, events: Receiver<AetherEvent>, age: impl Fn()) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea un agente Claude sin tarea");
    until(|| { panel.poll(); !panel.busy() });
    let mut state = State::default();
    let mut picker = Picker::default();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    ensure_picker_open(&state, &picker, &panel, &aether);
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
    until(|| { panel.poll(); !panel.busy() });
    let mut state = State::default();
    let mut picker = Picker::default();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    ensure_picker_open(&state, &picker, &panel, &aether);
    // The choice opens on the recommended model with every model listed: no family has to be chosen first. Its
    // families are a filter: Tab turns one on and Shift+Tab back to «todas», and neither is a choice.
    assert_eq!((picker.launch_model(), picker.group_on()), (Some("claude-opus-5-5"), Some(0)));
    let tab = state.handle(event::KeyEvent::new(KeyCode::Tab, event::KeyModifiers::NONE));
    assert_eq!(tab, Action::ModalGroup(true));
    assert!(picker.cycle_group(true) && picker.group_on() == Some(1));
    assert!(aether.launch_approval().is_none() && !panel.busy() && picker.launch_id().is_some(), "a family is not a choice");
    assert_eq!(state.handle(event::KeyEvent::new(KeyCode::BackTab, event::KeyModifiers::SHIFT)), Action::ModalGroup(false));
    assert!(picker.cycle_group(false) && picker.group_on() == Some(0));
    assert!(picker.pick(1));
    assert_eq!(picker.launch_model(), Some("claude-opus-5-5"));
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
    let key = |code| event::KeyEvent::new(code, event::KeyModifiers::NONE);
    enter_the_model(&mut state, &mut picker, &mut panel, &aether);
    let action = state.handle(key(KeyCode::Enter));
    assert_eq!(action, Action::ModalChoose);
    act_launch_picker(&action, &mut picker, &mut panel);
    // Wait for the real backend to derive the approval, but leave the chooser on screen.
    until(|| aether.launch_approval().is_some());
    if cancel {
        let action = state.handle(key(KeyCode::Esc));
        assert_eq!(action, Action::ModalClose);
        act_launch_picker(&action, &mut picker, &mut panel);
        until(|| { panel.poll(); !panel.busy() });
        assert_eq!(panel.question_keys(), keys::Question::None);
        assert!(!panel.asking(), "a late notification cannot restore or pause on the withdrawn card");
        assert!(!sync_launch_picker(&mut state, &mut picker, &panel, true));
        assert!(aether.question_expires().is_none());
        return;
    }
    until(|| { panel.poll(); !panel.busy() });
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    assert!(state.modal.is_none());
    assert!(terminal_keys_allowed(&state, true, false), "modal dismissal restores attached routing when focused");
    state.question = panel.question_keys();
    assert_eq!(state.question, keys::Question::Plain);
    let Action::Submit(answer) = state.handle(key(KeyCode::Char('y'))) else { panic!("expected a separate confirmation") };
    assert_eq!(answer, "sí");
    panel.submit(&answer);
    until(|| { panel.poll(); !panel.busy() });
}

/// A Gentle Shell mission through the picker's three steps (profile, model, effort) with the keys alone: Enter on each
/// keeps what is preselected, no provider has to be chosen first, nothing is chosen before the last one, and one
/// confirmation card follows that says the profile, the model and the effort. The request named
/// `antigravity/gemini-4-neon` and nothing else; `opus-sonnet-deepseek` (Opus, medium) is what is recommended for `task`.
pub(crate) fn test_gentle_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, task: &str) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit(task);
    until(|| { panel.poll(); !panel.busy() });
    let mut state = State::default();
    let mut picker = Picker::default();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    let key = |code| event::KeyEvent::new(code, event::KeyModifiers::NONE);
    let under_cursor = |picker: &Picker| (0..picker.len()).map(|i| picker.row_text(i)).find(|row| row.starts_with(tree::CURSOR)).unwrap_or_default();
    let all = |picker: &Picker| (0..picker.len()).map(|i| picker.row_text(i)).collect::<Vec<_>>();
    assert_eq!(picker.group_on(), Some(0), "the providers are a filter with «todos» on, not a step");
    let steps = [
        ("opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium  ★ 1.º para backend", "  sin perfil"),
        ("antigravity/gemini-4-neon (solicitado)", "  claude-bridge/claude-opus-5-5  ★ recomendado"),
        ("medium  ★ recomendado", "  por defecto · el del perfil: medium"),
    ];
    for (n, (preselected, also)) in steps.into_iter().enumerate() {
        assert_eq!(under_cursor(&picker), format!("{}{preselected}", tree::CURSOR), "step {}: {:?}", n + 1, all(&picker));
        assert!(all(&picker).iter().any(|row| row == also), "step {}: {:?}", n + 1, all(&picker));
        assert!(aether.launch_approval().is_none() && !panel.busy(), "step {}: nothing is chosen before the last Enter", n + 1);
        let action = state.handle(key(KeyCode::Enter));
        assert_eq!(action, Action::ModalChoose);
        act_launch_picker(&action, &mut picker, &mut panel);
        assert!(state.modal.is_some() && picker.launch_id().is_some(), "the picker stays on screen");
    }
    until(|| aether.launch_approval().is_some());
    until(|| { panel.poll(); !panel.busy() });
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    assert!(state.modal.is_none(), "one card follows the three steps");
    let AetherEvent::Confirm { what, .. } = aether.launch_approval().expect("the card").card else { panic!("not a card") };
    assert!(
        what.contains("con modelo antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5), esfuerzo medium (recomendado), perfil opus-sonnet-deepseek (recomendado)"),
        "{what}"
    );
    state.question = panel.question_keys();
    assert_eq!(state.question, keys::Question::Plain);
    let Action::Submit(answer) = state.handle(key(KeyCode::Char('y'))) else { panic!("expected a separate confirmation") };
    panel.submit(&answer);
    until(|| { panel.poll(); !panel.busy() });
}
