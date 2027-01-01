//! How an order begins. The model splits the work among agents. Which branch it ends in, where it is checked and whether it is
//! built come from what the user typed. When that cannot be read there, or nobody said which project it is, the chat shows
//! the whole plan once and a «sí» starts it.
use super::chat::{read_in, Plan, Said, START};
use super::model::{cut, Change, Command, Grant, Hire, Hold, Land, Order, Place, Wish, Work, MOST_AGENTS};
use super::words::{self, Asked};
use super::{says, trees};
use crate::aether::dispatch::{router, worktree};
use crate::aether::refusal::Because;
use crate::aether::protocol::{parse_answer, Answer};
use crate::aether::{backlog, resolve_code_target, workspace, Aether, Call, CodeTarget, Via};
use crate::assistant::actions::{clean_message, is_literal_absolute_path, launch};
use crate::assistant::policy::{self, Danger};
use crate::assistant::{base_name, norm, redact};
use crate::collector::now_ms;
use crate::persistence::Memory;
use crate::terminal::protocol::PROGRAM_GENTLE_SHELL;
use std::path::{Path, PathBuf};

/// Characters of the title of a step: one line of the list.
const STEP_CHARS: usize = 60;
/// Characters of what is left for when it ends.
const THEN_CHARS: usize = 300;
const PUSH: &str = "el push";
/// How many of the last messages of the user may say which project they are at.
const RECENT: usize = 6;
/// What the cloud needs to find in a project, and why this PC does not do for some.
const NO_SCRIPT: &str = "al proyecto le falta `scripts/verify.mjs`, que es lo que la nube ejecuta";
const ONLY_GIT: &str = "este proyecto no se compila ni se prueba en este PC";

/// Where it is going to be checked.
#[derive(Default)]
struct Where {
    place: Option<Place>,
    /// What was decided for the user.
    note: &'static str,
    /// Why it cannot be there, and whether it can in the other place.
    not_there: Option<(&'static str, bool)>,
}

fn same(a: &Path, b: &Path) -> bool { norm(&a.to_string_lossy()) == norm(&b.to_string_lossy()) }

impl Aether {
    pub(super) fn start_order(&self, call: &Call) -> Result<Said, String> {
        if !self.requested_action() { return Err(Because::Permission.says("un encargo parte solo de lo que el usuario escribe en este chat")); }
        let memory = self.assistant.memory().ok_or_else(|| Because::State.says("ahora no puedo guardar encargos"))?;
        let _one = self.orders.one_start();
        let (here, chat, now, typed) = (self.conversation_key(), self.orders_chat(), now_ms(), self.own_words());
        if !call.text("order").is_empty() { return self.add_agents(&memory, &call.text("order"), self.hires(call)?, &typed, now); }
        let repo = self.order_repo(call)?;
        // What they wrote after a plan, or after a question, goes on with what it was about.
        let (before, words) = (self.went_before(), self.order_words());
        // Their «sí» is for the plan they read, whatever this call says now.
        if matches!(parse_answer(&typed), Answer::Yes) {
            if let Some(plan) = self.orders.take_answered(here.as_deref(), &repo.to_string_lossy()) { return Ok(self.ends(plan.more, self.launch_order(&memory, plan.agreed(&typed), now)?)); }
        }
        let agents = self.hires(call)?;
        if worktree::folder_reason(&*self.runner, &repo).is_some() {
            self.orders.by_hand(&words);
            return Err(Because::State.says("esa carpeta no es un repositorio Git con commits, y un encargo une ramas. Haz el trabajo con las demás herramientas"));
        }
        let branches = trees::branches(&*self.runner, &repo).map_err(|why| Because::State.says(&why))?;
        let asked = words::asked(&typed, &branches).or_else(|| {
            let mut asked = words::asked(before.as_deref()?, &branches)?;
            let changes = words::changes(&typed, &branches);
            if let Some(land) = changes.land { asked.land = land; }
            if changes.place.is_some() { asked.place = changes.place; }
            if let Some(build) = changes.build { asked.build = build; }
            for (hold, wait) in changes.holds { asked.holds.retain(|other| *other != hold); if wait { asked.holds.push(hold); } }
            Some(asked)
        });
        if let Some(why) = asked.as_ref().and_then(|asked| asked.refuses(agents.len())) { return Err(Because::Arguments.says(&why)); }
        let read = asked.is_some();
        let Asked { land, build, place, holds, push, .. } = asked.unwrap_or_else(|| guessed(call, &branches));
        let then = match clean_message(&call.text("then")) { then if then.is_empty() && push => PUSH.to_owned(), then => cut(&redact(&then), THEN_CHARS) };
        let kept = redact(&words);
        // A model repeats a call, and a job that ends opens its turn again.
        if let Some(twin) = self.begun(&memory, &words, |order| same(Path::new(&order.repo), &repo))? {
            let how = if twin.ended_ms.is_some() { "ya terminó" } else { "ya está en marcha" };
            return Ok(Said::Goes(format!("Ese encargo {how}, no partí otro.\n{}", says::summary(&twin))));
        }

        let found = self.place_for(&repo, place, build);
        let grant = Grant { words: kept, later: Vec::new(), land, build, place: found.place, unchecked: false, strays: false, holds, then };
        let title = match call.text("title") { title if title.is_empty() => agents[0].title.clone(), title => clean_message(&title) };
        let id = uuid::Uuid::new_v4().simple().to_string();
        let order = Order::new(&id, chat.as_deref(), &title, &repo.to_string_lossy(), agents, grant, now);
        let known = self.speaks_of(&repo, &words);
        let plan = Plan { order, branches, not_there: found.not_there, note: found.note, more: self.names_several(&words) || !backlog::is_only_an_order(&words) };
        if read && known { return Ok(self.ends(plan.more, self.launch_order(&memory, plan, now)?)); }
        let text = says::proposed(&plan.order, base_name(&plan.order.repo), (!known).then_some(plan.order.repo.as_str()));
        self.orders.show(here, plan, &text);
        Ok(Said::Asks(text))
    }

    /// The turn of a message that asked for nothing else is over when its order begins.
    fn ends(&self, more: bool, text: String) -> Said { if more { Said::Shown(text) } else { Said::Ends(text) } }

    /// Saves it and sees to it that somebody carries it. What the chat says of it.
    pub(super) fn launch_order(&self, memory: &Memory, plan: Plan, now: u64) -> Result<String, String> {
        let Plan { mut order, branches, not_there, note, .. } = plan;
        order.created_ms = now;
        order.ask_missing(&branches, not_there, now);
        memory.order_create(&order, now).map_err(|why| Because::State.says(&why))?;
        self.carry_orders();
        Ok(says::started(&order, base_name(&order.repo), note))
    }

    /// More agents for an order that is going on.
    fn add_agents(&self, memory: &Memory, id: &str, agents: Vec<Hire>, typed: &str, now: u64) -> Result<Said, String> {
        let open = memory.orders_seen(u64::MAX).map_err(|why| Because::State.says(&why))?;
        let order = read_in(&open, id)?;
        let has = order.steps.iter().filter(|step| matches!(step.work, Work::Agent { .. })).count();
        if has + agents.len() > MOST_AGENTS { return Err(Because::Limit.says(&format!("«{}» ya tiene {has} agentes y el máximo es {MOST_AGENTS}", order.title))); }
        let mut done = Vec::new();
        for hire in agents {
            let change = Change::Add(hire);
            done.push(says::changed(&change, order));
            if !memory.order_command(&order.id, &Command::Change { change, words: cut(&redact(typed), 300) }, now).map_err(|why| Because::State.says(&why))? {
                return Err(Because::State.says("ese encargo ya terminó"));
            }
        }
        self.carry_orders();
        Ok(Said::Goes(says::noted(order, &done)))
    }

    // ---- what the model split ----------------------------------------------------------------------------------------

    fn hires(&self, call: &Call) -> Result<Vec<Hire>, String> {
        let wrong = |why: &str| Because::Arguments.says(why);
        let list = call.args["agents"].as_array().filter(|list| !list.is_empty()).ok_or_else(|| wrong("faltan los agentes: «agents» es una lista con «title» y «task» de cada uno"))?;
        let mut hires: Vec<Hire> = Vec::with_capacity(list.len());
        for (at, agent) in list.iter().enumerate() {
            let text = |key: &str| agent[key].as_str().map(str::trim).unwrap_or_default();
            // It goes in a file the agent reads, so its lines stay.
            let task = text("task").lines().map(clean_message).collect::<Vec<_>>().join("\n").trim().to_owned();
            if task.is_empty() { return Err(wrong(&format!("al agente {} le falta «task», con todo lo que necesita saber", at + 1))); }
            if let Danger::Deny(why) = policy::launch_danger(&task) { return Err(Because::Safety.says(&format!("la tarea del agente {} está bloqueada por seguridad: {why}", at + 1))); }
            let title = cut(&clean_message(if text("title").is_empty() { &task } else { text("title") }), STEP_CHARS);
            let after = agent["after"].as_array().map(Vec::as_slice).unwrap_or_default().iter().map(|before| {
                let named = |title: &str| hires.iter().position(|hire| hire.title.eq_ignore_ascii_case(title.trim()));
                before.as_u64().and_then(|n| usize::try_from(n).ok()?.checked_sub(1)).or_else(|| named(before.as_str()?)).filter(|&before| before < at)
                    .ok_or_else(|| wrong(&format!("el agente {} solo puede esperar a uno que esté antes en la lista; «after» lleva sus números, desde 1", at + 1)))
            }).collect::<Result<Vec<_>, _>>()?;
            let wish = self.wish(text("program"), text("model"), text("effort"), text("profile"), &task).map_err(|why| wrong(&format!("agente {}: {why}", at + 1)))?;
            hires.push(Hire { title, task, after, wish });
        }
        Ok(hires)
    }

    /// What was said about the agent itself, in the names its program uses.
    fn wish(&self, program: &str, model: &str, effort: &str, profile: &str, task: &str) -> Result<Wish, String> {
        if [program, model, effort, profile].iter().all(|said| said.is_empty()) { return Ok(Wish::default()); }
        // While nothing can be launched nobody knows what there is: whoever launches it sees then.
        let Some(programs) = self.assistant.terminals().and_then(|terminals| terminals.programs().ok()) else {
            let kept = |said: &str| (!said.is_empty()).then(|| said.to_owned());
            return Ok(Wish { program: kept(program), model: kept(model), effort: kept(effort), profile: kept(profile) });
        };
        let named = match (program.is_empty(), model.is_empty(), profile.is_empty()) {
            (true, false, _) => launch::program_for_model(model).map(|(program, _)| program.to_owned())
                .or_else(|why| crate::aether::dispatch::tools::gentle_shell_serves(model, &programs).ok_or(why))?,
            (true, true, false) => PROGRAM_GENTLE_SHELL.to_owned(),
            _ => program.to_owned(),
        };
        // Only how hard to think: who does it is still for Aether to choose.
        if named.is_empty() {
            let level = effort.to_lowercase();
            if level != launch::ULTRACODE && crate::assistant::model_name::level_rank(&level).is_none() { return Err(format!("«{}» no es un nivel de esfuerzo", cut(effort, 40))); }
            return Ok(Wish { effort: Some(level), ..Wish::default() });
        }
        let chosen = router::choose(&named, task, &self.means(programs))?.program;
        let options = launch::validate(&chosen, model, effort, profile)?;
        self.check_profile(options.profile.as_deref())?;
        Ok(Wish { program: Some(chosen), model: options.model, effort: options.effort, profile: options.profile })
    }

    // ---- which project -----------------------------------------------------------------------------------------------

    fn order_repo(&self, call: &Call) -> Result<PathBuf, String> {
        let said = call.text("repo");
        if !is_literal_absolute_path(&said) { return Err(Because::Arguments.says("indica el repositorio por su ruta completa, sin «..»")); }
        let allowed = |path: &Path| self.mission_repo_allowed(path).map_err(|why| Because::Access.says(&format!("{why}; elige otro o añade la carpeta con add_root")));
        allowed(Path::new(&said))?;
        let real = workspace::real_path(Path::new(&said)).map_err(|why| Because::Access.says(&why))?;
        let repo = trees::main_checkout(&worktree::git_ancestor(&real).unwrap_or(real));
        allowed(&repo)?;
        Ok(repo)
    }

    /// Whether the user is talking about that project: this conversation is at it, or they named it here.
    fn speaks_of(&self, repo: &Path, words: &str) -> bool {
        let here = self.code_target.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            .is_some_and(|turn| matches!(&turn.target, CodeTarget::Resolved { target, .. } if same(&trees::main_checkout(target), repo)));
        here || self.names(repo, words) || self.history().iter().rev().filter(|turn| turn.role == "user").take(RECENT).any(|turn| self.names(repo, &turn.text))
    }

    fn names(&self, repo: &Path, words: &str) -> bool {
        matches!(resolve_code_target(words, &[repo.to_owned()], &[], &[], None, None, &[]), CodeTarget::Resolved { via: Via::User, .. })
    }

    /// Whether one message gives work for more than one project, or more than one order: then the turn goes on after the first.
    fn names_several(&self, words: &str) -> bool {
        let known = self.code_target.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|turn| turn.recognized.clone()).unwrap_or_default();
        let mut named: Vec<PathBuf> = Vec::new();
        for repo in known.iter().map(|path| trees::main_checkout(path)) {
            if !named.iter().any(|other| same(other, &repo)) && self.names(&repo, words) { named.push(repo); }
        }
        named.len() > 1 || words.to_lowercase().contains("encargos")
    }

    // ---- where it is checked -----------------------------------------------------------------------------------------

    fn place_for(&self, repo: &Path, said: Option<Place>, build: bool) -> Where {
        let (only_git, script) = (self.cloud_git_only(repo), repo.join("scripts").join("verify.mjs").is_file());
        let (place, note, not_there) = match said {
            Some(Place::Cloud) if !script => (said, "", Some((NO_SCRIPT, !only_git))),
            Some(Place::Here) if only_git => (said, "", Some((ONLY_GIT, script))),
            Some(_) => (said, "", None),
            None if only_git && !script => (Some(Place::Cloud), "", Some((NO_SCRIPT, false))),
            None if script && self.has_cloud_builder() => (Some(Place::Cloud), "No dijiste dónde comprobarlo, así que uso la nube.", None),
            None if only_git || build => (None, "", None),
            None => (Some(Place::Here), "No dijiste dónde comprobarlo, así que uso este PC.", None),
        };
        Where { place, note, not_there }
    }
}

/// What the model understood, for the user to read before anything starts. Nothing of it counts without their «sí».
fn guessed(call: &Call, branches: &[String]) -> Asked {
    let into = call.text("into");
    Asked {
        agents: None,
        land: match branches.iter().find(|branch| **branch == into) { Some(branch) => Land::Into(branch.clone()), None if into == "apart" => Land::Apart, None => Land::Unsaid },
        build: call.flag("build"),
        place: match call.text("where").as_str() { "cloud" => Some(Place::Cloud), "here" => Some(Place::Here), _ => None },
        whole: false, holds: if call.flag("ask_before") { vec![Hold::Land] } else { Vec::new() }, push: false,
    }
}

/// The name of the tool, for whoever has to send the model to it.
pub(in crate::aether) fn way_in() -> String {
    format!("Esto es un encargo: agentes y lo que viene después. Pártelo con {START}, que sigue solo hasta el final; no lo hagas tú paso a paso")
}
