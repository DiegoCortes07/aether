use super::*;
const ID: &str = "50cf11c1-96d2-4e11-8575-57bb30490a72";
struct Fixture {
    frames: std::vec::IntoIter<Value>,
    sent: Vec<String>,
}
impl Wire for Fixture {
    fn send(&mut self, line: String) -> Result<(), String> {
        self.sent.push(line);
        Ok(())
    }
    fn recv(&mut self) -> Result<Value, String> {
        self.frames.next().ok_or("EOF".into())
    }
}
fn fixture(program: &str, frames: Vec<Value>) -> (Result<String, String>, Vec<String>) {
    let mut wire = Fixture {
        frames: frames.into_iter(),
        sent: vec![],
    };
    let e = Executor {
        program: program.into(),
        profile: None,
        model: None,
    };
    let mut seen = false;
    let result = turn(
        &mut wire,
        &e,
        Path::new("."),
        "texto",
        Some(ID),
        ID,
        &mut |id| {
            assert_eq!(id, ID);
            seen = true;
            Ok(())
        },
    );
    if result.is_ok() {
        assert!(seen)
    }
    (result, wire.sent)
}
#[test]
fn claude_requires_matching_success_without_denials() {
    let mut v = json!({"type":"result","subtype":"success","is_error":false,"session_id":ID,"result":"ok","permission_denials":[]});
    assert_eq!(fixture("claude", vec![v.clone()]).0.unwrap(), "ok");
    v["permission_denials"] = json!([{}]);
    assert!(fixture("claude", vec![v.clone()]).0.is_err());
    v["permission_denials"] = json!([]);
    v["session_id"] = json!("other");
    assert!(fixture("claude", vec![v]).0.is_err());
}
#[test]
fn codex_needs_thread_and_terminal_turn() {
    let mut frames = vec![
        json!({"type":"thread.started","thread_id":ID}),
        json!({"type":"item.completed","item":{"type":"agent_message","text":"ok"}}),
    ];
    assert!(fixture("codex", frames.clone()).0.is_err());
    frames.push(json!({"type":"turn.completed"}));
    assert_eq!(fixture("codex", frames).0.unwrap(), "ok");
    assert!(fixture(
        "codex",
        vec![json!({"type":"error","message":"quota exceeded"})]
    )
    .0
    .unwrap_err()
    .contains("cuota"));
}
#[test]
fn acp_ignores_replay_and_blocks_permission() {
    let chunk = json!({"method":"session/update","params":{"sessionId":ID,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}});
    let mut frames = vec![
        json!({"id":1,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}),
        chunk.clone(),
        json!({"id":2,"result":{}}),
        chunk,
        json!({"id":3,"result":{"stopReason":"end_turn"}}),
    ];
    let (r, sent) = fixture("agy", frames.clone());
    assert_eq!(r.unwrap(), "ok");
    assert!(sent[1].contains("session/load"));
    frames.insert(3, json!({"id":10,"method":"session/request_permission"}));
    assert!(fixture("agy", frames).0.is_err());
}
#[test]
fn gentle_requires_settlement_and_no_live_tasks() {
    let mut frames = vec![
        json!({"id":"state","command":"get_state","type":"response","success":true,"data":{"sessionId":ID,"sessionFile":"existing","messageCount":2}}),
        json!({"type":"response","command":"prompt","id":"work","success":true}),
        json!({"type":"agent_start"}),
        json!({"type":"agent_end","willRetry":false,"messages":[{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"ok"}]}]}),
    ];
    assert!(fixture("gentle-shell", frames.clone()).0.is_err());
    frames.push(json!({"type":"agent_settled","aborted":false}));
    assert_eq!(fixture("gentle-shell", frames.clone()).0.unwrap(), "ok");
    let mut missing = frames.clone();
    missing[0]["data"]["messageCount"] = json!(0);
    assert!(fixture("gentle-shell", missing).0.is_err());
    frames.insert(3,json!({"type":"extension_ui_request","method":"setWidget","widgetKey":"gentle-agents","widgetLines":[json!({"schema":"gentle-agents.activity/v1","tasks":[{"summary":{"id":"child","status":"running"}}]}).to_string()]}));
    assert!(fixture("gentle-shell", frames).0.is_err());
}

#[test]
fn review_rejects_unrestricted_tools_and_untrusted_flags() {
    for p in ["claude", "codex", "agy", "gentle-shell"] {
        let mut e = Executor {
            program: p.into(),
            model: None,
            profile: None,
        };
        let flags = args(&e, true, None, ID);
        match p {
            "claude" => assert!(flags
                .unwrap()
                .windows(2)
                .any(|pair| pair == ["--tools", ""])),
            "codex" => assert!(flags.unwrap().contains(&"read-only".to_owned())),
            _ => assert!(flags.is_err()),
        }
        assert!(args(&e, false, Some(ID), ID).is_ok());
        e.model = Some("--unsafe&echo".into());
        assert!(args(&e, false, None, ID).is_err());
    }
}
#[cfg(windows)]
#[test]
fn contained_version_and_stop_while_blocked_on_input() {
    let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("cmd.exe");
    let mut cmd = Command::new(&shell);
    cmd.args(["/d", "/c", "echo", "1.2.3"]);
    assert_eq!(
        process::version(&mut cmd, u64::MAX, &|| false).unwrap(),
        "1.2.3"
    );
    let mut cmd = Command::new(shell);
    cmd.args(["/d", "/c", "set", "/p", "waiting="]);
    let start = std::time::Instant::now();
    let stop = || start.elapsed().as_millis() > 100;
    let mut io = process::Session::start(&mut cmd, u64::MAX, &stop, false).unwrap();
    assert_eq!(io.recv().unwrap_err(), "Intento cancelado");
    drop(io);
    assert!(start.elapsed().as_secs() < 3);
}

#[test]
fn visual_review_sends_both_verified_images_to_a_read_only_executor() {
    let e = Executor {
        program: "codex".into(),
        model: None,
        profile: None,
    };
    let pair = ["before.png".to_owned(), "after.png".to_owned()];
    let flags = review_args(&e, true, None, ID, Some(&pair)).unwrap();
    assert!(flags.contains(&"read-only".to_string()));
    assert!(flags
        .windows(4)
        .any(|a| a == ["--image", "before.png", "--image", "after.png"]));
    assert_eq!(flags.last().unwrap(), "-");
    assert!(review_args(&e, false, None, ID, Some(&pair)).is_err());
}
