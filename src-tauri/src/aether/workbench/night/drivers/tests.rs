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

#[test]
fn four_structured_transports_start_resume_and_fail_closed_on_real_pipes() {
    // Local Node fixtures speak the wire protocols. No accounts, PTY or network.
    let script = r#"
const [provider,sessionId,mode]=process.argv.slice(1)
const emit=v=>console.log(JSON.stringify(v))
require('readline').createInterface({input:process.stdin}).on('line',line=>{
    const blocked=mode==='blocked'
    if(provider==='codex'){
        emit({type:'thread.started',thread_id:sessionId})
        if(blocked) return emit({type:'approval.requested'})
        emit({type:'item.completed',item:{type:'agent_message',text:line}})
        return emit({type:'turn.completed'})
    }
    const x=JSON.parse(line)
    if(provider==='claude'){
        if(blocked) return emit({type:'control_request'})
        return emit({type:'result',subtype:'success',is_error:false,session_id:sessionId,result:x.message.content[0].text,permission_denials:[]})
    }
    if(provider==='agy'){
        const result=data=>emit({id:x.id,result:data})
        if(x.method==='initialize') return result({protocolVersion:1,agentCapabilities:{loadSession:true}})
        if(x.method==='session/new' && mode!=='resume') return result({sessionId})
        if(x.method==='session/load' && mode==='resume' && x.params.sessionId===sessionId) return result({})
        if(x.method!=='session/prompt') return process.exit(4)
        if(blocked) return emit({method:'session/request_permission',id:42})
        emit({method:'session/update',params:{sessionId,update:{sessionUpdate:'agent_message_chunk',content:{type:'text',text:x.params.prompt[0].text}}}})
        return result({stopReason:'end_turn'})
    }
    const reply=data=>emit({type:'response',id:x.id,command:x.type,success:true,data})
    if(x.type==='get_state') return reply({sessionId,messageCount:mode==='resume'?2:0})
    if(x.type!=='prompt') return process.exit(5)
    reply({})
    if(blocked) return emit({type:'extension_ui_request',method:'confirm'})
    emit({type:'agent_start'})
    emit({type:'agent_end',willRetry:false,messages:[{role:'assistant',stopReason:'stop',content:[{type:'text',text:x.message.split('\n').pop()}]}]})
    emit({type:'agent_settled',aborted:false})
})
"#;
    for program in ["codex", "claude", "agy", "gentle-shell"] {
        for mode in ["start", "resume", "blocked"] {
            let exec = Executor {
                program: program.to_owned(),
                profile: None,
                model: None,
            };
            let mut cmd = Command::new("node");
            cmd.args(["-e", script, program, ID, mode]);
            let until = crate::collector::now_ms() + 15_000;
            let mut io = process::Session::start(
                &mut cmd,
                until,
                &|| false,
                matches!(program, "codex" | "claude"),
            )
            .unwrap();
            let mut ids = vec![];
            let result = turn(
                &mut io,
                &exec,
                Path::new("."),
                "texto",
                (mode == "resume").then_some(ID),
                ID,
                &mut |id| {
                    ids.push(id.to_owned());
                    Ok(())
                },
            );
            assert_eq!(ids, [ID], "{program}: {mode}");
            if mode == "blocked" {
                assert!(result.is_err(), "{program}");
            } else {
                assert_eq!(result.unwrap(), "texto", "{program}: {mode}");
                io.finish().unwrap();
            }
        }
    }
}

#[test]
fn worker_cannot_inherit_host_injections_or_git_transports() {
    let cwd = std::env::current_dir().unwrap();
    let mut cmd = std::process::Command::new("node");
    cmd.env("AETHER_TEST_PRIVATE_VALUE", "sentinel")
        .env("GIT_DIR", "unrelated")
        .env("NODE_OPTIONS", "--invalid-option");
    worker_environment(&mut cmd, &cwd);
    let out=cmd.args(["-e",r#"const e=process.env; console.log(JSON.stringify([e.AETHER_TEST_PRIVATE_VALUE,e.GIT_DIR,e.NODE_OPTIONS,e.GIT_TERMINAL_PROMPT,e.GIT_CONFIG_VALUE_2]))"#]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
        "[null,null,null,\"0\",\"never\"]\n"
    );
}

#[test]
fn a_permission_question_is_reported_as_data_not_answered() {
    let (err, sent) = fixture(
        "claude",
        vec![
            json!({"type":"control_request","request":{"question":"¿Permites instalar herramientas?"}}),
        ],
    );
    assert!(err
        .unwrap_err()
        .contains("¿Permites instalar herramientas?"));
    assert_eq!(sent.len(), 1, "only the initial request");
    let (err, sent) = fixture(
        "codex",
        vec![json!({"type":"ui_prompt_start","question":"¿Elegir plan B?"})],
    );
    assert!(err.unwrap_err().contains("¿Elegir plan B?"));
    assert_eq!(sent, ["texto"]);
}

#[test]
fn failure_prioritizes_permission_prompts_over_quota_and_transient_errors() {
    use super::super::execution::FailureClass;

    let prompt_with_quota = failure(&json!({
        "type": "control_request",
        "request": {"question": "Quota 429 mencionada en pregunta de permiso"}
    }));
    assert!(prompt_with_quota.starts_with(BLOCK));
    assert_eq!(
        FailureClass::classify_error(&prompt_with_quota, false, false),
        (FailureClass::AuthOrPermission, false)
    );

    let approval_with_quota = failure(&json!({
        "type": "approval.requested",
        "detail": "rate limit 429"
    }));
    assert_eq!(approval_with_quota, BLOCK);
    assert_eq!(
        FailureClass::classify_error(&approval_with_quota, false, false),
        (FailureClass::AuthOrPermission, false)
    );

    let quota_err = failure(&json!({
        "type": "error",
        "message": "rate limit 429 exceeded"
    }));
    assert_eq!(
        FailureClass::classify_error(&quota_err, false, false),
        (FailureClass::QuotaExhausted, true)
    );

    let transient_err = failure(&json!({
        "type": "error",
        "message": "HTTP 503 connection reset"
    }));
    assert_eq!(
        FailureClass::classify_error(&transient_err, false, false),
        (FailureClass::TransientInfra, false)
    );
}

#[test]
fn local_step_driver_rejects_remote_node_fail_closed() {
    use super::super::execution::{
        ExecutionTarget, FailureClass, LocalStepDriver, StepDriver, StepRequest,
    };

    fn must_not_run(
        _: &Executor,
        _: &Path,
        _: &str,
        _: Option<&str>,
        _: Option<&[String; 2]>,
        _: bool,
        _: u64,
        _: &dyn Fn() -> bool,
        _: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<String, String> {
        panic!("remote target must fail closed before invoking local turn");
    }

    let driver = LocalStepDriver { turn: must_not_run };
    let exec = Executor {
        program: "claude".into(),
        model: None,
        profile: None,
    };
    let remote = ExecutionTarget::RemoteNode {
        node_id: "worker-2".into(),
        endpoint_ref: "ssh://worker-2".into(),
    };
    let mut noop = |_: &str, _: &str| Ok(());
    let err = driver
        .execute(
            &StepRequest {
                approval_sha: "sha",
                owner: "local:1",
                epoch: 1,
                target: &remote,
                executor: &exec,
                cwd: Path::new("."),
                brief: "brief",
                resume: None,
                images: None,
                read_only: true,
                deadline_ms: 1000,
            },
            &|| false,
            &mut noop,
        )
        .unwrap_err();
    assert_eq!(err.class, FailureClass::ProviderUnavailable);
    assert!(!err.global_executor_fault);
    assert!(err.detail.contains("Compute 3.1"));
}
