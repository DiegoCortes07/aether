//! `more_tools`: the groups of tools a turn does not list, and the way to them. The list of a turn is cut by the words of
//! the request, and no list of words foresees every way of asking: the model names what it needs instead of answering that
//! it has no tool for it. It gives no permission: a call for one of them goes through the same gate as any other.
use super::super::{backlog, cloud_guide, github_ci, investigation_intent, live_test_tools, native_tools, orders, refusal::Because, resume, Aether};
use super::TurnTools;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub(crate) const NAME: &str = "more_tools";

/// A short first list is a discovery hint, never a permission. The host still checks
/// every call, including calls made by name and those revealed by more_tools.
#[derive(Clone, Copy)]
pub(super) enum Focus { Launch, Command, Stop }

impl Focus {
    pub(super) fn for_request(chat: &Aether, request: &str, cloud: bool) -> Option<Self> {
        let request = super::questionnaire::asked_for(request);
        if chat.awaits_agent(request) { return Some(Self::Launch); }
        if request.len() > 1400 || request.contains(['\n', '\r']) { return None; }
        let folded = investigation_intent::fold(request);
        if cloud && super::super::processes::vm_stop(request) {
            return Some(Self::Stop);
        }
        if super::super::processes::direct_tool(request) == Some("run_operation")
            || (!request.contains('?') && ["usa run_operation", "con run_operation", "use run_operation", "with run_operation"]
                .iter().any(|order| folded.contains(order))) {
            return Some(Self::Command);
        }
        None
    }

    pub(super) fn shows(self, name: &str, picker_active: bool) -> bool {
        if (super::TURN_TOOLS.contains(&name) && name != super::SUGGEST_REPLIES)
            || matches!(name, "list_projects" | "project_card" | "cloud_machine"
                | "chat_history" | "conversation_recall" | "look_at_image") { return true; }
        match self {
            Self::Launch => {
                if picker_active && name == "recommend_agent" {
                    return false;
                }
                matches!(name, "recommend_agent" | "dispatch_mission" | "start_agent" | "message_agent" | "delegate_subagent"
                    | "batch_actions" | "mission_status" | "mission_handoff" | "add_root" | "start_order" | "dispatch_pipeline")
            }
            Self::Command => matches!(name, "run_operation" | "project_process" | "run_command" | "stop_process" | "delegate_subagent"
                | "git" | "git_status" | "pc_status" | "search" | "read_file" | "list_dir" | "add_root"),
            Self::Stop => matches!(name, "agent_status" | "mission_status"),
        }
    }

    pub(super) fn hint(self, picker_active: bool) -> &'static str {
        match self {
            Self::Launch if picker_active => "Delegate the supplied task directly in Round 1 with dispatch_mission — do NOT call recommend_agent first; the launch picker lets the user choose agent, model, and destination. Write a rich, outcome-focused handoff (clear objective, expected final result, constraints, and grounded context) without investigating or executing the task here. Do not launch a second copy. Ask only if the task itself is missing.",
            Self::Launch => "Delegate the supplied task now, not its execution or investigation here. For a mission use dispatch_mission with a rich, outcome-focused handoff; its picker lets the user choose agent and destination. Do not launch a second copy. Ask for a missing task.",
            Self::Command => "Use the requested guarded tool directly. Check its receipt, not Aether's implementation. Correct a failed command only when justified; never bypass a refusal or repeat a pending action.",
            Self::Stop => "For a VM job use cloud_machine. Missing job ID? First action=files with folder (local record, not status, no polling). Then action=cancel with that folder and exact ID. Ask if ambiguous. Never stop a local agent. A pending request is not a receipt.",
        }
    }
}

pub(super) struct Group {
    name: &'static str,
    /// What it is for, in one line.
    about: &'static str,
    /// Its tools in the base catalog, which a turn lists only when its subsystem is at work. The others come with their guide.
    base: &'static [&'static str],
}

/// The order and the words are part of the schema the providers cache: they never depend on the turn.
static GROUPS: [Group; 10] = [
    Group { name: "encargos", about: "agentes que trabajan solos hasta dejar todo junto, comprobado y en su rama; ver y cambiar los que siguen", base: &[] },
    Group { name: "integracion", about: "integrar las ramas y los worktrees de los agentes, resolver sus conflictos y programar integraciones",
        base: &["delegate_subagent", "worktrees_integrate_plan", "worktrees_integrate_apply", "resolve_worktree_conflicts", "integrate_agent_projects",
            "agent_integration_status", "schedule_worktree_integration", "list_scheduled_integrations", "cancel_scheduled_integration"] },
    Group { name: "misiones", about: "preguntar al agente de una misión, ver lo que dejó pendiente y pasar su trabajo", base: &["ask_mission_agent", "mission_followups", "mission_handoff"] },
    Group { name: "ocultos", about: "ver los agentes ocultos y volver a mostrarlos", base: &["unhide_agent", "hidden_agents"] },
    Group { name: "sesiones", about: "reanudar en una terminal una sesión de agente ya guardada", base: &[] },
    Group { name: "cadenas", about: "encadenar misiones, una tras otra", base: &[] },
    Group { name: "mesa", about: "dejar agentes trabajando solos por rondas, con límites", base: &[] },
    Group { name: "pruebas", about: "proponer una prueba en vivo de una pantalla o una web local", base: &[] },
    Group { name: "github", about: "leer los PR, sus revisiones y los fallos de CI", base: &[] },
    Group { name: "nube", about: "las máquinas virtuales del usuario y la integración en la nube", base: &[] },
];

/// The groups the model turned on. They last for every step of one request.
#[derive(Default)]
pub(super) struct TurnedOn {
    groups: Mutex<Vec<&'static Group>>,
    pub(super) focus: Option<Focus>,
    expanded: AtomicBool,
    /// The provider was not told yet that its list grew.
    pub(super) news: AtomicBool,
}

impl TurnedOn {
    pub(super) fn for_focus(focus: Option<Focus>) -> Self {
        Self { focus, ..Self::default() }
    }

    pub(super) fn initial(&self) -> Option<Focus> {
        self.focus.filter(|_| !self.expanded.load(Ordering::Acquire))
    }

    fn all(&self) -> Vec<&'static Group> { self.groups.lock().unwrap_or_else(|e| e.into_inner()).clone() }

    fn add(&self, group: &'static Group) {
        let mut groups = self.groups.lock().unwrap_or_else(|e| e.into_inner());
        if groups.iter().any(|on| on.name == group.name) { return; }
        groups.push(group);
        self.news.store(true, Ordering::SeqCst);
    }
}

pub(super) fn schema() -> Value {
    let names: Vec<&str> = GROUPS.iter().map(|group| group.name).collect();
    json!({
        "name": NAME,
        "description": format!("Las herramientas que este turno no muestra, por grupos ({}). Úsala antes de decir que no tienes una herramienta. Sin argumentos nombra los grupos ocultos; con «group» enciende uno para el resto del turno y te da sus parámetros; con «call» ejecuta una de ellas si tu lista no la muestra. No da permisos: cada llamada conserva sus confirmaciones.", names.join(", ")),
        "inputSchema": {
            "type": "object",
            "properties": {
                "group": {"type": "string", "enum": names, "description": "El grupo que enciendes"},
                "call": {
                    "type": "object", "description": "Una llamada a otra herramienta de Aether: se trata igual que si la hicieras directamente",
                    "properties": {
                        "tool": {"type": "string", "description": "Su nombre exacto"},
                        "args": {"type": "object", "description": "Sus argumentos, como los pide esa herramienta",
                            "properties": {"_opaque": {"type": "string", "description": "Opaque object; pass exact fields verbatim"}}},
                    },
                    "required": ["tool"],
                },
            },
        },
        "annotations": {"readOnlyHint": true},
    })
}

/// Maps Spanish canonical group names and common English aliases to a static `Group`.
fn resolve_group(wanted: &str) -> Option<&'static Group> {
    let canonical = match wanted {
        "orders" | "order" => "encargos",
        "integration" | "integrate" | "worktrees" | "worktree" => "integracion",
        "missions" | "mission" => "misiones",
        "hidden" => "ocultos",
        "sessions" | "session" => "sesiones",
        "pipelines" | "pipeline" | "chains" | "chain" => "cadenas",
        "workbench" | "table" => "mesa",
        "tests" | "test" | "live_test" | "live_tests" => "pruebas",
        "cloud" | "vm" | "vms" => "nube",
        other => other,
    };
    GROUPS.iter().find(|group| group.name == canonical)
}

/// The call that comes inside one of `more_tools`. It takes its place before anything looks at it: the budget, the questions
/// that wait, the guards and the gate see only the tool it names.
pub(super) fn inner(name: &str, args: &Value) -> Option<(String, Value)> {
    if name != NAME { return None; }
    let call = args.get("call")?;
    let tool = call["tool"].as_str().map(str::trim).filter(|tool| !tool.is_empty() && *tool != NAME)?;
    let args = match call.get("args") {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(map)) => {
            // Unwrap accidental `{"_opaque": ...}` wrappers some models copy from the schema hint.
            if map.len() == 1 {
                if let Some(opaque) = map.get("_opaque") {
                    match opaque {
                        Value::Object(_) => opaque.clone(),
                        Value::String(raw) => match serde_json::from_str::<Value>(raw.trim()) {
                            Ok(parsed @ Value::Object(_)) => parsed,
                            _ => Value::Object(map.clone()),
                        },
                        _ => Value::Object(map.clone()),
                    }
                } else {
                    Value::Object(map.clone())
                }
            } else {
                Value::Object(map.clone())
            }
        }
        Some(_) => return None,
    };
    Some((tool.to_owned(), args))
}

impl Group {
    /// The section a turn carries when its words name this group.
    fn guide(&self, aether: &Aether) -> String {
        match self.name {
            "encargos" => aether.orders_prompt(orders::chat::START),
            "sesiones" => aether.resume_prompt(resume::TOOL).to_owned(),
            "cadenas" => aether.pipeline_prompt("pipeline_").to_owned(),
            "mesa" => aether.workbench_prompt("workbench_").to_owned(),
            "pruebas" => live_test_tools::prompt_for(live_test_tools::PLAN_TOOL).to_owned(),
            "github" => github_ci::prompt_for("pr").to_owned(),
            "nube" => cloud_guide::prompt_for("cloud_integration").to_owned() + aether.cloud_machine_prompt("vm"),
            _ => String::new(),
        }
    }

    /// Its tools, as the gate of this turn leaves them.
    fn tools(&self, aether: &Aether, read_only: bool, gate: &backlog::OwnedToolGate) -> Vec<Value> {
        let guide = self.guide(aether);
        let named: Vec<&str> = self.base.iter().copied()
            .chain(guide.lines().filter_map(|line| line.strip_prefix("{\"tool\":\"")?.split_once('"').map(|(tool, _)| tool))).collect();
        let mut tools = native_tools::turn_tools_for(read_only, &guide);
        tools.retain(|tool| tool["name"].as_str().is_some_and(|name| named.contains(&name) && gate.advertises(name)));
        tools
    }
}

fn names(tools: &[Value]) -> Vec<&str> { tools.iter().filter_map(|tool| tool["name"].as_str()).collect() }

impl TurnTools {
    /// What the model turned on goes after everything else: the list it already had stays the same.
    pub(super) fn add_turned_on(&self, tools: &mut Vec<Value>, read_only: bool) {
        for group in self.more.all() {
            for tool in group.tools(&self.aether, read_only, &self.gate) {
                if !tools.iter().any(|listed| listed["name"] == tool["name"]) { tools.push(tool); }
            }
        }
    }

    /// `more_tools` without a call it can make.
    pub(super) fn more_tools(&self, args: &Value) -> (String, bool) {
        let refused = |because: Because, why: &str| (format!("refused: {}", because.says(why)), true);
        if self.delegation_only.is_some() { return refused(Because::State, "more_tools no se usa en este paso: termina con lo que tienes."); }
        if args.get("call").is_some_and(|call| !call.is_null()) {
            return refused(Because::Arguments, "«call» lleva {\"tool\":\"nombre exacto\",\"args\":{…}}, con una herramienta que no sea more_tools.");
        }
        let read_only = self.gate.requires_read_only() || self.aether.read_only_host();
        let wanted = investigation_intent::fold(args["group"].as_str().unwrap_or_default().trim());
        if wanted.is_empty() {
            let mut listed = self.listing(read_only);
            let mut reply = String::new();
            if self.more.initial().is_some() {
                self.more.expanded.store(true, Ordering::Release);
                self.more.news.store(true, Ordering::SeqCst);
                let full = self.listing(read_only);
                let before = names(&listed);
                let added: Vec<_> = full.iter().filter(|t| t["name"].as_str().is_some_and(|name| !before.contains(&name))).cloned().collect();
                // Some providers snapshot tools/list once and never listen for changes.
                let schemas = native_tools::compact_tool_reference(&added);
                reply = format!("Catálogo ampliado. Si no se actualiza tu lista, usa more_tools con call.\n{schemas}\n");
                listed = full;
            }
            let visible = names(&listed);
            let lines: Vec<_> = GROUPS.iter().filter_map(|group| {
                let tools = group.tools(&self.aether, read_only, &self.gate);
                let group_names = names(&tools);
                group_names.iter().any(|name| !visible.contains(name))
                    .then(|| format!("- {}: {} ({})", group.name, group.about, group_names.join(", ")))
            }).collect();
            if lines.is_empty() { reply.push_str("Este turno ya muestra todos los grupos."); }
            else { reply.push_str(&format!("Grupos ocultos en este turno:\n{}\nEnciende uno con more_tools {{\"group\":\"nombre\"}}.", lines.join("\n"))); }
            return (reply, false);
        }
        let Some(group) = resolve_group(&wanted) else {
            let all: Vec<&str> = GROUPS.iter().map(|group| group.name).collect();
            return refused(Because::Arguments, &format!("no hay un grupo «{}». Los que hay: {}.", super::super::clean(&wanted, 40), all.join(", ")));
        };
        let tools = group.tools(&self.aether, read_only, &self.gate);
        if tools.is_empty() {
            let why = if read_only { "solo admite lecturas" } else { "es solo para el chat donde escribe el usuario" };
            return refused(Because::State, &format!("en este turno no se puede usar nada del grupo «{}»: {why}.", group.name));
        }
        self.more.add(group);
        let list = names(&tools).join(", ");
        // A provider that does not read its list again still has to learn what to call, and how.
        let schemas = native_tools::compact_tool_reference(&tools);
        let schemas = schemas.trim_start_matches('\n').split_once('\n').map_or("", |(_, body)| body);
        let prose = native_tools::strip_catalog_lines(&group.guide(&self.aether));
        self.tool_log.lock().unwrap_or_else(|e| e.into_inner()).notes.push(format!("tool: {NAME} -> «{}»: {list}\n", group.name));
        let text = format!("Grupo «{}» encendido para el resto del turno: {list}.\n{}\nParámetros (* obligatorios):\n{schemas}Si tu lista no las muestra, llama a more_tools {{\"call\":{{\"tool\":\"nombre\",\"args\":{{…}}}}}}. Conservan sus permisos y confirmaciones.", group.name, prose.trim());
        (text, false)
    }
}
