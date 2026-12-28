use super::*;
use serde_json::json;

#[test]
fn native_response_body_keeps_chat_history_order_and_encrypted_reasoning() {
    let calls = json!({
        "role": "assistant",
        "output": [
            {"type": "reasoning", "encrypted_content": "opaque"},
            {"type": "function_call", "call_id": "call-1", "name": "aether.read", "arguments": "{}"}
        ]
    });
    let output = json!({"role": "tool", "tool_call_id": "call-1", "content": "read result"});
    let body = body("gpt-6.1-sol", Some("low"), "system", &[
        json!({"type":"function","function":{"name":"aether.read","description":"Read","parameters":{"type":"object"}}}),
    ], &[
        json!({"role":"user","content":"first"}), calls.clone(), output,
        json!({"role":"assistant","content":"last"}),
    ]);

    assert_eq!(body["model"], "gpt-6.1-sol");
    assert_eq!(body["instructions"], "system");
    assert_eq!(body["store"], false);
    assert_eq!(body["stream"], true);
    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(body["reasoning"]["effort"], "low");
    assert_eq!(body["tools"][0], json!({"type":"function","name":"aether.read","description":"Read","parameters":{"type":"object"},"strict":false}));
    assert_eq!(body["input"][0], json!({"role":"user","content":"first"}));
    assert_eq!(body["input"][1], calls["output"][0]);
    assert_eq!(body["input"][2], calls["output"][1]);
    assert_eq!(body["input"][3], json!({"type":"function_call_output","call_id":"call-1","output":"read result"}));
    assert_eq!(body["input"][4], json!({"role":"assistant","content":"last"}));
}

#[test]
fn native_response_endpoint_is_derived_from_the_existing_chat_endpoint() {
    assert_eq!(endpoint("https://api.openai.com/v1/chat/completions"), "https://api.openai.com/v1/responses");
}

#[test]
fn native_response_images_use_input_image_url_strings() {
    let body = body("gpt-6.1-sol", None, "", &[], &[
        json!({"role":"user","content":[
            {"type":"text","text":"look"},
            {"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}
        ]}),
    ]);
    assert_eq!(body["input"][0]["content"], json!([
        {"type":"input_text","text":"look"},
        {"type":"input_image","image_url":"data:image/png;base64,AA=="}
    ]));
}

#[test]
fn native_response_assistant_array_parts_use_output_text() {
    let body = body("gpt-6.1-sol", None, "system", &[], &[
        json!({"role":"user","content":[{"type":"text","text":"ask"}]}),
        json!({"role":"assistant","content":[
            {"type":"text","text":"first"},
            {"type":"output_text","text":"second"},
            {"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}
        ]}),
        json!({"role":"assistant","content":[]}),
        json!({"role":"assistant","content":[{"type":"unknown","text":"skip"}]}),
    ]);
    assert_eq!(body["input"], json!([
        {"role":"user","content":[{"type":"input_text","text":"ask"}]},
        {"role":"assistant","content":[
            {"type":"output_text","text":"first"},
            {"type":"output_text","text":"second"}
        ]}
    ]));
}
