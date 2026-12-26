use super::*;
use crate::aether::processes::Kind;

#[test]
fn process_controls_remain_available_while_chat_is_busy_and_do_not_consult_a_model() {
    let r = rig(&[], none());
    let process = r.aether.processes.register(Kind::Server, "npm run dev".into(), None).unwrap();
    let _busy = r.aether.turn.lock().unwrap();
    assert!(r.aether.say("/processes").unwrap().reply.contains("npm run dev"));
    assert!(r.aether.say_with("mata el servidor", true).is_err());
    assert!(!process.stopping());
    assert!(r.aether.say("mata el servidor").unwrap().reply.contains("p1"));
    assert!(process.stopping());
    assert!(r.prompts().is_empty());
}
