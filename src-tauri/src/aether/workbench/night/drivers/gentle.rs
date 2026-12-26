//! Desktop RPC envelopes are widget payloads, not ordinary prompt acknowledgements.
use super::*;
const SCHEMA: &str = "gentle-shell.desktop-rpc/v1";
#[derive(Default)]
struct Tasks(HashSet<String>);
impl Tasks {
    fn next(&mut self, w: &mut dyn Wire) -> Result<Value, String> {
        loop {
            let v = w.recv()?;
            match v["type"].as_str() {
                Some("extension_ui_request") => match v["method"].as_str() {
                    Some("select" | "confirm" | "editor" | "input") => return Err(failure(&v)),
                    Some("setWidget")
                        if matches!(
                            v["widgetKey"].as_str(),
                            Some("gentle-agents" | "gentle-desktop-rpc")
                        ) =>
                    {
                        let body: Value =
                            serde_json::from_str(v["widgetLines"][0].as_str().ok_or(INVALID)?)
                                .map_err(|_| INVALID)?;
                        if v["widgetKey"] == "gentle-desktop-rpc" {
                            if body["schema"] != SCHEMA {
                                return Err(INVALID.into());
                            }
                            if body["kind"] == "response" {
                                return Ok(body);
                            }
                            continue;
                        }
                        if body["schema"] != "gentle-agents.activity/v1" {
                            return Err(INVALID.into());
                        }
                        for task in body["tasks"].as_array().ok_or(INVALID)? {
                            let s = &task["summary"];
                            let id = s["id"].as_str().ok_or(INVALID)?;
                            match s["status"].as_str() {
                                Some("queued" | "running") => {
                                    self.0.insert(id.into());
                                }
                                Some("completed") => {
                                    self.0.remove(id);
                                }
                                _ => return Err(BLOCK.into()),
                            }
                        }
                    }
                    _ => {}
                },
                Some("response") if v["success"] != true => return Err(failure(&v)),
                Some("auto_retry_start" | "ui_prompt_start" | "error") => return Err(failure(&v)),
                Some("message_end") if v["message"]["stopReason"] == "error" => {
                    return Err(failure(&v))
                }
                Some("response" | "agent_start" | "agent_end" | "agent_settled") => return Ok(v),
                _ => {}
            }
        }
    }
    fn rpc(
        &mut self,
        w: &mut dyn Wire,
        id: &str,
        command: &str,
        args: Value,
    ) -> Result<Value, String> {
        let mut frame = json!({"type":command,"id":id});
        frame
            .as_object_mut()
            .unwrap()
            .extend(args.as_object().unwrap().clone());
        w.send(frame.to_string())?;
        let v = self.next(w)?;
        if v["id"] != id || v["type"] != "response" || v["command"] != command {
            return Err(INVALID.into());
        }
        Ok(v["data"].clone())
    }
    fn desktop(&mut self, w: &mut dyn Wire, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({"schema":SCHEMA,"requestId":method,"method":method,"params":params});
        w.send(
            json!({"type":"prompt","id":method,"message":format!("/gentle:desktop {body}")})
                .to_string(),
        )?;
        let mut data = None;
        let mut ack = false;
        for _ in 0..2 {
            let v = self.next(w)?;
            if v["requestId"] == method && v["ok"] == true {
                data = Some(v["data"].clone())
            } else if v["id"] == method && v["command"] == "prompt" {
                ack = true
            } else {
                return Err(INVALID.into());
            }
        }
        data.filter(|_| ack).ok_or(INVALID.into())
    }
}
pub(super) fn run(
    w: &mut dyn Wire,
    e: &Executor,
    brief: &str,
    id: &str,
    resume: bool,
    identity: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<String, String> {
    let mut tasks = Tasks::default();
    let state = tasks.rpc(w, "state", "get_state", json!({}))?;
    // --session-id can create a missing session. Do not mistake an empty
    // replacement for the continuation of an existing conversation.
    let count = state["messageCount"].as_u64().ok_or(INVALID)?;
    if state["sessionId"] != id || state["isStreaming"] == true || resume != (count > 0) {
        return Err(INVALID.into());
    }
    identity(id)?;
    if let Some(profile) = &e.profile {
        let applied = tasks.desktop(
            w,
            "apply_profile",
            json!({"profile":profile,"mode":"session"}),
        )?;
        if applied["mode"] != "session"
            || applied["profile"] != profile.as_str()
            || applied["status"] != "applied"
        {
            return Err(INVALID.into());
        }
        let binding = tasks.desktop(w, "get_profile_binding", json!({}))?;
        if binding["kind"] != "explicit"
            || binding["origin"] != "session"
            || binding["profile"] != profile.as_str()
        {
            return Err(INVALID.into());
        }
    }
    if let Some(model) = &e.model {
        let (provider, name) = model
            .split_once('/')
            .ok_or("Gentle Shell requiere proveedor/modelo")?;
        let selected = tasks.rpc(
            w,
            "model",
            "set_model",
            json!({"provider":provider,"modelId":name}),
        )?;
        if selected["provider"] != provider || selected["id"] != name {
            return Err(INVALID.into());
        }
    }
    w.cancel_with(json!({"type":"abort","id":"cancel"}));
    // Never interpret the caller's brief as a slash command.
    tasks.rpc(
        w,
        "work",
        "prompt",
        json!({"message":format!("Encargo de Aether:\n{brief}")}),
    )?;
    if tasks.next(w)?["type"] != "agent_start" {
        return Err(INVALID.into());
    }
    let end = tasks.next(w)?;
    if end["type"] != "agent_end" || end["willRetry"] != false {
        return Err(failure(&end));
    }
    let last = end["messages"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .rev()
        .find(|m| m["role"] == "assistant")
        .ok_or(INVALID)?;
    if last["stopReason"] != "stop" {
        return Err(failure(last));
    }
    let settled = tasks.next(w)?;
    if settled["type"] != "agent_settled" || settled["aborted"] != false || !tasks.0.is_empty() {
        return Err(BLOCK.into());
    }
    let text: String = last["content"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .filter(|c| c["type"] == "text")
        .filter_map(|c| c["text"].as_str())
        .collect();
    answer(&text)
}
