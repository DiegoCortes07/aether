use super::*;
use crate::aether::{Aether, AetherEvent};
use std::sync::{mpsc::{Receiver, Sender}, Arc};

fn until(mut ready: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(4);
    while !ready() {
        assert!(std::time::Instant::now() < end, "launch handoff timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn test_busy_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, entered: Receiver<()>, release: Sender<()>) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea una misión con Claude sin tarea");
    until(|| { panel.poll(); !panel.busy() });
    let mut state = State::default();
    let mut picker = Picker::default();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    let key = |code| event::KeyEvent::new(code, event::KeyModifiers::NONE);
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

pub(crate) fn test_launch_handoff(aether: Arc<Aether>, events: Receiver<AetherEvent>, cancel: bool) {
    let mut panel = Panel::new(aether.clone(), events);
    panel.submit("Crea un agente Claude sin tarea");
    until(|| { panel.poll(); !panel.busy() });
    let mut state = State::default();
    let mut picker = Picker::default();
    assert!(sync_launch_picker(&mut state, &mut picker, &panel, true));
    assert_eq!(picker.launch_model(), Some("claude-opus-5-5"));
    assert!(!terminal_keys_allowed(&state, true, false), "an attached terminal cannot receive picker keys");
    assert_eq!(panel.question_keys(), keys::Question::None);
    let key = |code| event::KeyEvent::new(code, event::KeyModifiers::NONE);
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
