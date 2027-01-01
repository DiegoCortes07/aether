//! What the user types while a turn runs: the commands beside it, their card, and the words the turn reads.
use super::*;
use direct::Direct;

fn call(tool: &str, args: serde_json::Value) -> Call { Call { tool: tool.into(), args } }

#[test]
fn a_message_typed_beside_a_turn_takes_none_of_its_images() {
    let r = interactive(&[]);
    *r.aether.turn_images.lock().unwrap() = vec![(1, images::ImageInput { media_type: "image/png", bytes: vec![1, 2, 3] })];
    let sent = r.aether.run_beside(&call("message_agent", serde_json::json!({"target": "t-gs1", "text": "corre los tests"}))).unwrap();
    assert!(matches!(&sent, Direct::Answer(text) if !text.contains(".png")), "{sent:?}");
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:corre los tests", "gs1:\r"]);
}
