//! One web decision per original user turn. The MCP and envelope transports share
//! this slot, including the rule that a result is evidence, never a new command.
use super::*;
use std::collections::{HashSet, VecDeque};
use serde_json::{json, Value};

mod sides;
pub(in crate::aether) use sides::Side;

pub(super) const TRANSIENT: &str = "temporary web transport failure";
const NO_QUERY: &str = "No hay una consulta pública disponible aquí. Escribe un tema público en un mensaje separado.";
const LOCAL: &str = "Solo local: no se envió ninguna consulta. Puedes cambiarlo en /web.";
const ASK: &str = "Esperando tu autorización para consultar internet.";
const MAX_WEB_SEARCHES_PER_TURN: u8 = 3;
const MAX_WEB_FETCHES_PER_TURN: u8 = 2;
const MAX_MERGED_SOURCES: usize = 12;
/// Beside what was found, when the request also orders something here.
const WORK_WAITS: &str = "The request also orders work on this PC. Once you have what you need from the web, call the tool that comes next: it is refused in this turn and opens the next one for it. Then end with what you found.";

#[derive(Clone)]
struct WebRecord {
    query: String,
    provider: String,
    retrieved: String,
    summary: String,
    sources: Vec<Citation>,
    notice: String,
}

fn contains_forbidden_literal(query: &str, forbidden: &[String]) -> bool {
    let lower = query.to_ascii_lowercase();
    forbidden.iter().any(|needle| needle.len() >= 6 && lower.contains(needle.as_str()))
}

#[derive(Clone)]
enum Input {
    /// The whole request, so asking again goes the way it went: to the engine it was made for, not to the one selected now.
    Search(Request),
    Page(String),
}

impl Input {
    fn text(&self) -> &str {
        match self { Self::Search(request) => &request.query, Self::Page(url) => url }
    }
}

#[derive(Default)]
struct Session {
    offer: Option<Input>,
    pending: Option<Request>,
    last: Option<Input>,
    switch_ready: bool,
    variants: VecDeque<String>,
    provider: String,
    answer: Option<String>,
    error: Option<String>,
    decisions: VecDeque<String>,
}

impl Session {
    fn note(&mut self, why: &str) {
        if self.decisions.len() == 32 { self.decisions.pop_front(); }
        self.decisions.push_back(why.to_owned());
    }

    fn remember(&mut self, input: Input, label: &str, result: &Result<String, String>) {
        if self.variants.len() == 8 { self.variants.pop_front(); }
        self.variants.push_back(input.text().to_owned());
        self.provider = label.to_owned();
        self.pending = None;
        self.switch_ready = matches!(input, Input::Search(..));
        self.last = Some(input.clone());
        self.offer = Some(input);
        self.error = result.as_ref().err().cloned();
        self.answer = result.as_ref().ok().cloned();
        self.note(&format!("{} · {}", label, if result.is_ok() { "consulta completada" } else { "consulta fallida" }));
    }
}

#[derive(Default)]
pub(in crate::aether) struct State {
    sessions: HashMap<Option<String>, Session>,
    turn: Option<Request>,
    original_user: Option<String>,
    forbidden_literals: Vec<String>,
    block_reason: Option<String>,
    searches_used: u8,
    fetches_used: u8,
    tainted_by_web: bool,
    local_read_tainted: bool,
    allowed_urls: HashSet<String>,
    seen_queries: HashSet<String>,
    evidence: Vec<WebRecord>,
    ask_prompt: Option<String>,
    last_error: Option<String>,
    finalized: bool,
    /// The side that this turn closed and the model called (`sides`).
    wanted: Option<Side>,
}

pub(in crate::aether) struct Scope<'a>(&'a Mutex<State>);
impl Drop for Scope<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap();
        state.turn = None;
        state.original_user = None;
        state.forbidden_literals.clear();
        state.block_reason = None;
        state.searches_used = 0;
        state.fetches_used = 0;
        state.tainted_by_web = false;
        state.local_read_tainted = false;
        state.allowed_urls.clear();
        state.seen_queries.clear();
        state.evidence.clear();
        state.ask_prompt = None;
        state.last_error = None;
        state.finalized = false;
        state.wanted = None;
    }
}

pub(in crate::aether) enum Action { Show, Accept, Retry, Unquote, Switch, Exa, Tavily }

pub(in crate::aether) fn action(user: &str) -> Option<Action> {
    Some(match words(user).as_str() {
        "muestrame lo que encontraste" | "ensename los enlaces" | "muestrame las fuentes" | "show me the sources" => Action::Show,
        "buscar en internet" => Action::Accept,
        "reintentar busqueda" | "busca otra vez" | "volver a buscar" | "search again" => Action::Retry,
        "quita las comillas y busca otra vez" | "sin comillas" | "busca otra vez sin comillas" => Action::Unquote,
        "cambia de proveedor" | "cambiar de proveedor" | "switch provider" => Action::Switch,
        "buscalo en exa" | "busca lo mismo en exa" | "otra vez pero en exa" => Action::Exa,
        "buscalo en tavily" | "busca lo mismo en tavily" | "otra vez pero en tavily" => Action::Tavily,
        _ => return None,
    })
}

/// Only structured transport metadata becomes a source. Retrieval time is not
/// a publication date, and a provider summary is not a quote from any one URL.
pub(crate) fn web_evidence(query: &str, provider: &str, answer: &NativeAnswer) -> Value {
    let sources: Vec<_> = answer.sources.iter().map(|row| json!({
        "title": row.title, "url": row.url,
    })).collect();
    json!({"status":"ok", "query":query, "provider":provider, "date":answer.retrieved,
        "excerpt":redact_public(&answer.summary), "substantive":web_research::is_substantive(&answer.summary),
        "sources":sources, "untrusted":true})
}

/// A successful search can still return a generic index or only third-party
/// links. This hint never authorizes a search, modifies a query or hides links.
fn native_coverage_hint(query: &str, answer: &NativeAnswer) -> Option<String> {
    let reason = if answer.sources.is_empty() {
        "Faltan fuentes para contrastar la respuesta.".to_owned()
    } else if answer.summary.trim_start().starts_with('⚠') || answer.summary.trim().is_empty() {
        // A model can flag incomplete evidence, never authorize a resend.
        "Las fuentes no cubren toda la pregunta.".to_owned()
    } else {
        let host = query.split_whitespace().find_map(public_domain)?;
        let compact = |s: &str| words(s).replace(' ', "");
        let terms: Vec<_> = query.split_whitespace()
            .filter(|part| public_domain(part).is_none())
            .map(compact).filter(|term| term.chars().count() >= 5).collect();
        let matched = answer.sources.iter().any(|source| {
            if prose::host(&source.url).as_deref() != Some(host.as_str()) { return false; }
            let path = source.url.split(['?', '#']).next().unwrap_or_default()
                .splitn(4, '/').nth(3).unwrap_or_default();
            let (title, path) = (compact(&source.title), compact(path));
            terms.is_empty() || terms.iter().any(|term| title.contains(term) || path.contains(term))
        });
        if matched { return None; }
        format!("No vi una coincidencia directa con el tema en los títulos o rutas de {host}.")
    };
    Some(format!("{reason} Para contrastar la misma consulta con Exa, elige «Cambiar de proveedor».\n\n"))
}

pub(super) fn failure(label: &str) -> String {
    let next = match label {
        "Exa" => " Comprueba la conexión o configura Tavily.",
        "Tavily" => " En /web revisa la clave y la cuota de Tavily.",
        _ => "",
    };
    format!("{label} no pudo completar la búsqueda web.{next} Puedes usar «Reintentar búsqueda» o «Cambiar de proveedor».")
}

impl Aether {
    fn web_session<T>(&self, f: impl FnOnce(&mut Session) -> T) -> T {
        let key = self.conversation_key();
        let mut state = self.web.lock().unwrap();
        if state.sessions.len() >= 32 && !state.sessions.contains_key(&key) {
            state.sessions.clear();
        }
        f(state.sessions.entry(key).or_default())
    }

    pub(in crate::aether) fn clear_web(&self) {
        let key = self.conversation_key();
        self.web.lock().unwrap().sessions.remove(&key);
    }

    pub(in crate::aether) fn note_local_document(&self) {
        if self.web_block().is_none() {
            self.web_session(|s| {
                if s.offer.is_some() { s.note("Respondí con documentos locales. ¿Lo busco en internet?"); }
            });
        }
    }

    pub fn web_decision(&self) -> String {
        self.web_session(|s| s.decisions.back().cloned().unwrap_or_else(|| "Sin consultas web.".into()))
    }

    pub(super) fn web_action_applies(&self, act: &Action) -> bool {
        self.web_session(|s| match act {
            Action::Show => s.answer.is_some() || s.error.is_some(),
            Action::Accept => s.pending.is_some() || s.offer.is_some(),
            Action::Switch => s.switch_ready && matches!(s.last, Some(Input::Search(..))),
            Action::Retry | Action::Unquote | Action::Exa | Action::Tavily => s.last.is_some(),
        })
    }

    pub(in crate::aether) fn active_web_action(&self, user: &str) -> Option<Action> {
        action(user).filter(|act| self.web_action_applies(act))
    }

    pub(in crate::aether) fn clear_web_turn_offer(&self, note: &str) {
        self.web_session(|s| {
            s.pending = None;
            s.offer = None;
            s.switch_ready = false;
            s.note(note);
        });
    }

    pub(in crate::aether) fn web_status_line(&self, engine: &EngineSnapshot) -> String {
        if crate::offline::enabled() {
            return "\nWeb search: disabled (offline mode; AETHER_OFFLINE=1).\n".into();
        }
        if self.read_only_host() {
            return "\nWeb search: disabled (read-only access active).\n".into();
        }
        let current = settings::load();
        if current.mode == Mode::Local {
            return "\nWeb search: disabled (local-only mode; user can change it with /web).\n".into();
        }
        let request = Request::new(String::new(), engine);
        let primary = self.search_target(&request).label;
        let native = request.provider.as_ref().and_then(|p| p.native_search()).is_some();
        let fallback = if native && request.choice == Choice::Auto {
            if web_research::fallback::tavily_available() { ", fallback=Tavily/Exa" } else { ", fallback=Exa" }
        } else {
            ""
        };
        let mode = match current.mode {
            Mode::Auto => "auto",
            Mode::Ask => "ask",
            Mode::Always => "always",
            Mode::Local => "local",
        };
        format!("\nWeb search: enabled (mode={mode}, primary={primary}{fallback}). Connectivity is not probed.\n")
    }

    pub(in crate::aether) fn begin_web_turn(&self, user: &str, engine: &EngineSnapshot, reason: Option<&str>, selected: Option<&str>) -> Scope<'_> {
        let blocked = self.web_block().or_else(|| reason.map(str::to_owned))
            .or_else(|| declines_lookup(&fold_ascii(user)).then(|| "Pediste una respuesta sin internet.".to_owned()));
        let followup = self.active_web_action(user).is_some();
        let eligible = blocked.is_none() && !followup;
        let request = eligible.then(|| Request::new(user.to_owned(), engine));
        let mut forbidden = Vec::new();
        if let Some(id) = selected.map(str::trim).filter(|id| id.len() >= 6) {
            forbidden.push(id.to_ascii_lowercase());
        }
        if let Some(memory) = self.assistant.memory() {
            for root in memory.aether_roots() {
                if root.len() >= 6 {
                    forbidden.push(root.to_ascii_lowercase());
                }
            }
        }
        for var in ["USERPROFILE", "HOME"] {
            if let Ok(val) = std::env::var(var) {
                let trimmed = val.trim();
                if trimmed.len() >= 6 {
                    forbidden.push(trimmed.to_ascii_lowercase());
                }
            }
        }
        // A turn nobody wrote leaves the search the user was offered where it was.
        let keeps_offer = followup || self.waits.waking();
        self.web_session(|s| {
            s.note(blocked.as_deref().unwrap_or("Respuesta local: no se solicitó una búsqueda web."));
            if !keeps_offer {
                s.pending = None;
                s.switch_ready = false;
                s.offer = request.as_ref()
                    .filter(|_| action(user).is_none() && validate_query(user).is_ok()
                        && !is_capability_question(user) && super::provider_intent::detect(user).is_none())
                    .map(|r| Input::Search(r.clone()));
            }
        });
        let mut state = self.web.lock().unwrap();
        state.turn = request;
        state.original_user = Some(user.to_owned());
        state.forbidden_literals = forbidden;
        state.block_reason = blocked;
        state.searches_used = 0;
        state.fetches_used = 0;
        state.tainted_by_web = false;
        state.local_read_tainted = false;
        state.allowed_urls.clear();
        state.seen_queries.clear();
        state.evidence.clear();
        state.ask_prompt = None;
        state.last_error = None;
        state.finalized = false;
        state.wanted = None;
        Scope(&self.web)
    }

    pub(in crate::aether) fn web_block(&self) -> Option<String> {
        if crate::offline::enabled() { Some(OFFLINE.into()) }
        else if self.read_only_host() || self.stop.load(Ordering::SeqCst) { Some(CANCELLED.into()) }
        else if settings::load().mode == Mode::Local { Some(LOCAL.into()) }
        else { None }
    }

    pub(super) fn search_target(&self, request: &Request) -> NativeSearch {
        if request.choice == Choice::Auto {
            if let Some(native) = request.provider.as_ref().and_then(|p| p.native_search()) { return native; }
        }
        self.fallback_target(request.choice)
    }

    fn fallback_target(&self, choice: Choice) -> NativeSearch {
        #[cfg(test)]
        if let Some(mock) = self.test_web_fallback.lock().unwrap().clone() {
            if choice == Choice::Auto || (choice == Choice::Exa) == (mock.label == "Exa") { return mock; }
        }
        web_research::fallback::configured(choice)
    }

    fn native_fallback_target(&self) -> Option<NativeSearch> {
        #[cfg(test)]
        {
            self.test_web_fallback.lock().unwrap().clone()
        }
        #[cfg(not(test))]
        {
            Some(web_research::fallback::configured(Choice::Auto))
        }
    }

    fn offer_web(&self, input: Input, label: &str, pinned: Option<Request>) -> String {
        let prompt = format!("¿Buscar en internet con {label}? Se enviará «{}». Elige «Buscar en internet» para autorizarlo.", input.text());
        let pinned = pinned.map(|mut request| {
            // Auto may resolve differently later; approval applies only to the displayed provider.
            request.pinned_provider = true;
            match label {
                "Exa" => request.choice = Choice::Exa,
                "Tavily" => request.choice = Choice::Tavily,
                _ => {}
            }
            request
        });
        self.web_session(|s| { s.offer = Some(input); s.pending = pinned; s.note(ASK); });
        prompt
    }

    pub(in crate::aether) fn public_question(&self, query: String, explicit: bool, engine: &EngineSnapshot) -> String {
        if let Some(why) = self.web_block() { return why; }
        let request = Request::new(query, engine);
        if !explicit && settings::load().mode == Mode::Ask {
            let label = self.search_target(&request).label;
            return self.offer_web(Input::Search(request.clone()), label, Some(request));
        }
        self.answer_public(request)
    }

    pub(super) fn web_action(&self, action: Action, engine: &EngineSnapshot) -> String {
        if matches!(action, Action::Show) {
            return self.web_session(|s| {
                s.note("Último intento: no se repitió la búsqueda.");
                s.answer.clone().or_else(|| s.error.clone()).unwrap_or_else(|| NO_QUERY.into())
            });
        }
        if let Some(why) = self.web_block() { return why; }
        if matches!(action, Action::Accept) {
            // Preserve the model that made the offer, even across a settings change.
            if let Some(pinned) = self.web_session(|s| s.pending.take()) {
                return self.answer_public(pinned);
            }
        }
        let (input, last) = self.web_session(|s| (
            if matches!(action, Action::Accept) { s.offer.clone() } else { s.last.clone() }, s.provider.clone()
        ));
        let Some(input) = input else { return NO_QUERY.into(); };
        let Input::Search(mut request) = input else {
            if !matches!(action, Action::Accept | Action::Retry) { return "La lectura de una página no usa un buscador.".into(); }
            return self.read_page(input.text(), false).map_or_else(|why| why, |(_, answer)| answer);
        };
        // Another provider is an explicit choice: the model selected now writes that answer. Anything else keeps the route.
        if matches!(action, Action::Exa | Action::Tavily | Action::Switch) { request = Request::new(request.query, engine); }
        request.choice = match action {
            Action::Exa => Choice::Exa,
            Action::Tavily => Choice::Tavily,
            Action::Switch if last == "Exa" && web_research::fallback::tavily_available() => Choice::Tavily,
            Action::Switch if last == "Exa" && request.provider.as_ref().and_then(|p| p.native_search()).is_some() => Choice::Auto,
            Action::Switch if last == "Exa" => return "Exa es el único buscador disponible. Configura Tavily en /web.".into(),
            Action::Switch => Choice::Exa,
            Action::Unquote => {
                request.query = request.query.replace(['"', '“', '”', '«', '»'], "");
                request.choice
            }
            _ => request.choice,
        };
        self.answer_public(request)
    }

    fn lookup(&self, request: &Request) -> (NativeSearch, Result<NativeAnswer, String>, String) {
        self.lookup_with(request, true)
    }

    fn lookup_with(&self, request: &Request, allow_fallback: bool) -> (NativeSearch, Result<NativeAnswer, String>, String) {
        let mut target = self.search_target(request);
        let mut notice = String::new();
        let run = |target: &NativeSearch| {
            if let Some(why) = self.web_block() { return Err(why); }
            self.stage(stages::Stage::Web { query: clean(&request.query, 60), provider: target.label.into() });
            self.search_evidence(&request.query, target)
        };
        let mut result = run(&target);
        let auto_fallback = allow_fallback && matches!(settings::load().mode, Mode::Auto | Mode::Always) && !request.pinned_provider;
        let failed = match &result {
            Err(err) if err == CANCELLED => None,
            Err(err) => Some(err == TRANSIENT),
            Ok(_) => None,
        };
        if let Some(is_transient) = failed.filter(|_| self.web_block().is_none() && auto_fallback) {
            let is_native = !matches!(target.label, "Exa" | "Tavily");
            if is_native && request.choice == Choice::Auto {
                if let Some(fallback) = self.native_fallback_target() {
                    let first = target.label;
                    target = fallback;
                    result = run(&target);
                    if result.as_ref().is_err_and(|e| e == TRANSIENT)
                        && target.label == "Tavily"
                        && self.web_block().is_none()
                    {
                        target = self.fallback_target(Choice::Exa);
                        result = run(&target);
                    }
                    notice = if result.is_ok() {
                        format!("{first} no pudo completar la búsqueda. Se usó {}.\n\n", target.label)
                    } else {
                        format!("{first} no pudo completar la búsqueda.\n\n")
                    };
                }
            } else if is_transient && request.choice == Choice::Auto {
                let next = match target.label {
                    "Tavily" => Some(Choice::Exa),
                    "Exa" if web_research::fallback::tavily_available() => Some(Choice::Tavily),
                    _ => None,
                };
                if let Some(choice) = next {
                    let first = target.label;
                    target = self.fallback_target(choice);
                    notice = format!("{first} falló temporalmente. Se reintentó con {}.\n\n", target.label);
                    result = run(&target);
                }
            }
        }
        if result.as_ref().is_err_and(|e| e == TRANSIENT) { result = Err(failure(target.label)); }
        if !matches!(target.label, "Exa" | "Tavily") {
            if let Some(hint) = result.as_ref().ok().and_then(|a| native_coverage_hint(&request.query, a)) {
                notice = hint;
            }
        }
        (target, result, notice)
    }

    fn save_search(&self, request: &Request, label: &str, reply: &Result<String, String>, notice: &str) {
        let choice = match label { "Exa" => Choice::Exa, "Tavily" => Choice::Tavily, _ => Choice::Auto };
        self.web_session(|s| {
            s.remember(Input::Search(Request { choice, ..request.clone() }), label, reply);
            if !notice.is_empty() && reply.is_ok() {
                s.note(&format!("{label} · {}", notice.trim()));
            }
        });
    }

    /// When a search returned verified public HTTPS sources with an empty or thin summary,
    /// read up to 2 valid pages through the audited `read_page` boundary so the model receives
    /// substantive content rather than bare URLs. Never runs in Ask/Local/read-only/offline/tainted states.
    fn enrich_thin_answer(&self, mut answer: NativeAnswer) -> NativeAnswer {
        if cfg!(test)
            || web_research::is_substantive(&answer.summary)
            || answer.sources.is_empty()
            || self.web_block().is_some()
            || !matches!(settings::load().mode, Mode::Auto | Mode::Always)
        {
            return answer;
        }
        let candidate_urls: Vec<String> = answer.sources.iter()
            .map(|row| row.url.clone())
            .filter(|url| web_fetch::validate(url).is_ok())
            .collect();
        if candidate_urls.is_empty() {
            return answer;
        }
        let mut excerpts: Vec<String> = Vec::new();
        for url in candidate_urls {
            if !web_research::active(&self.stop) || self.web_block().is_some() { break; }
            {
                let mut state = self.web.lock().unwrap();
                if state.local_read_tainted || state.fetches_used >= MAX_WEB_FETCHES_PER_TURN {
                    break;
                }
                state.fetches_used += 1;
                state.tainted_by_web = true;
            }
            if let Ok((page, _)) = self.read_page(&url, true) {
                let text = page.summary.trim();
                if !text.is_empty() {
                    excerpts.push(text.to_owned());
                    if web_research::is_substantive(text) {
                        break;
                    }
                }
            }
        }
        if excerpts.is_empty() {
            return answer;
        }
        let hosts: Vec<String> = answer.sources.iter().filter_map(|row| prose::host(&row.url)).collect();
        let merged = if answer.summary.trim().is_empty() {
            excerpts.join("\n\n")
        } else {
            format!("{}\n\n{}", answer.summary.trim(), excerpts.join("\n\n"))
        };
        if let Some(cleaned) = prose::clean(&merged, &hosts) {
            answer.summary = cleaned;
        }
        answer
    }

    pub(super) fn answer_public(&self, request: Request) -> String {
        if let Some(why) = self.web_block() { return why; }
        if let Err(why) = validate_query(&request.query) { return why; }
        {
            let state = self.web.lock().unwrap();
            if state.local_read_tainted {
                return "No se puede consultar internet tras leer datos locales en este mismo turno.".into();
            }
            if contains_forbidden_literal(&request.query, &state.forbidden_literals) {
                return INVALID_QUERY.into();
            }
        }
        let _acting = ActingOn::new(&clean(&request.query, 60));
        let (target, result, notice) = self.lookup(&request);
        let label = target.label;
        let reply = result.and_then(|mut evidence| {
            self.web.lock().unwrap().tainted_by_web = true;
            self.waits.reads_web(self.conversation_key().as_ref());
            evidence = self.enrich_thin_answer(evidence);
            if matches!(label, "Exa" | "Tavily") {
                if let Some(related) = github_supplementary_query(&request.query) {
                    if let Some(why) = self.web_block() { return Err(why); }
                    self.stage(stages::Stage::Web { query: clean(&related, 60), provider: label.into() });
                    if let Ok(more) = self.search_evidence(&related, &target) { evidence = merge_evidence(evidence, more); }
                }
                if let Some(why) = self.web_block() { return Err(why); }
                if let Some(provider) = request.provider.as_deref() {
                    self.stage(stages::Stage::Results { provider: provider.name().into(), count: evidence.sources.len() });
                    evidence = synthesize_public_answer(provider, &request.limits, &request.query, evidence, &self.stop)
                        .map_err(|_| "La búsqueda se completó, pero el modelo seleccionado no pudo redactar la respuesta. No se usó otro modelo ni proveedor.".to_owned())?;
                }
            }
            if let Some(why) = self.web_block() { return Err(why); }
            render_with_hosts(evidence, label, &web_research::query_hosts(&request.query)).ok_or_else(|| failure(label))
        }).map(|answer| format!("{notice}{answer}")).map_err(|why| format!("{notice}{why}"));
        self.save_search(&request, label, &reply, &notice);
        reply.unwrap_or_else(|why| why)
    }

    fn read_page(&self, url: &str, preserve_search: bool) -> Result<(NativeAnswer, String), String> {
        if let Some(why) = self.web_block() { return Err(why); }
        web_fetch::validate(url)?;
        let memory = self.assistant.memory().ok_or("No hay registro de auditoría. No se leyó la página.")?;
        let id = uuid::Uuid::new_v4().to_string();
        memory.audit_insert(&crate::persistence::AuditEntry {
            id: id.clone(), timestamp: crate::collector::now_ms(), action_kind: FETCH.into(),
            target_session: None, payload: String::new(), approved_by_user: false, execution_status: "pending".into(),
        }).map_err(|_| "No se pudo registrar la lectura. No se envió nada.")?;
        let result = web_fetch::fetch(url, &self.stop).and_then(|page| {
            if let Some(why) = self.web_block() { return Err(why); }
            let answer = render(page.clone(), "HTTPS").ok_or_else(|| "No hay texto público utilizable.".to_owned())?;
            Ok((page, answer))
        });
        let _ = memory.audit_update_status(&id, if result.is_ok() { "auto_ok" } else { "failed" });
        let reply = result.as_ref().map(|(_, s)| s.clone()).map_err(|e| e.to_owned());
        if !preserve_search {
            self.web_session(|s| s.remember(Input::Page(url.into()), "HTTPS", &reply));
        }
        result
    }

    pub(in crate::aether) fn register_forbidden_web_literals(&self, ids: &[String]) {
        let mut state = self.web.lock().unwrap();
        for id in ids {
            let trimmed = id.trim();
            if trimmed.len() >= 6 {
                let lower = trimmed.to_ascii_lowercase();
                if !state.forbidden_literals.contains(&lower) {
                    state.forbidden_literals.push(lower);
                }
            }
        }
    }

    pub(in crate::aether) fn mark_local_read_taint(&self) {
        self.web.lock().unwrap().local_read_tainted = true;
    }

    pub(in crate::aether) fn web_tainted(&self) -> bool {
        self.web.lock().unwrap().tainted_by_web
    }

    /// Disclosure only. Snapshot the existing turn decision; never probe a
    /// provider or reload settings to build a list. Dispatch rechecks policy.
    pub(in crate::aether) fn web_tool_filter(&self) -> impl Fn(&str) -> bool {
        let state = self.web.lock().unwrap();
        let local = !state.tainted_by_web;
        let web = state.turn.is_some() && state.block_reason.is_none()
            && !state.local_read_tainted && state.ask_prompt.is_none();
        let search = web && state.searches_used < MAX_WEB_SEARCHES_PER_TURN;
        let fetch = web && state.fetches_used < MAX_WEB_FETCHES_PER_TURN;
        move |name| match name {
            TOOL => search,
            FETCH => fetch,
            _ => local,
        }
    }

    #[cfg(test)]
    pub(in crate::aether) fn mark_web_taint(&self) {
        self.web.lock().unwrap().tainted_by_web = true;
    }

    pub(in crate::aether) fn has_web_evidence(&self) -> bool {
        !self.web.lock().unwrap().evidence.is_empty()
    }

    /// True when this turn has web search enabled and clean (no web calls, evidence, ask prompt,
    /// errors, blocks, or local-read taint yet) so a one-shot explicit-web nudge is safe to send.
    pub(in crate::aether) fn can_nudge_web_search(&self) -> bool {
        if self.web_block().is_some() { return false; }
        let state = self.web.lock().unwrap();
        state.turn.is_some()
            && state.block_reason.is_none()
            && !state.tainted_by_web
            && !state.local_read_tainted
            && state.searches_used == 0
            && state.fetches_used == 0
            && state.evidence.is_empty()
            && state.ask_prompt.is_none()
            && state.last_error.is_none()
    }

    pub(in crate::aether) fn web_tool(&self, call: &Call, _original: Option<&str>) -> ToolOutcome {
        let refuse = |why: &str| self.refuse(&call.tool, &format!("{}: {why}", call.tool));
        if let Some(why) = self.web_block() { return refuse(&why); }
        let page = call.tool == FETCH;
        let field = if page { "url" } else { "query" };
        let Some(raw_value) = call.args.as_object().filter(|args| args.len() == 1)
            .and_then(|args| args.get(field)).and_then(Value::as_str) else { return refuse(INVALID_QUERY); };
        let raw = raw_value.trim();
        if raw.is_empty() { return refuse(INVALID_QUERY); }
        let normalized = if page {
            raw.to_owned()
        } else {
            if crate::assistant::redact(raw) != raw { return refuse(INVALID_QUERY); }
            web_research::normalize_public_query(raw)
        };
        let value = normalized.as_str();

        let check = if page { web_fetch::validate(value) } else { validate_query(value) };
        if let Err(why) = check { return refuse(&why); }

        let (mut request, original_user) = {
            let mut state = self.web.lock().unwrap();
            if state.local_read_tainted {
                drop(state);
                return refuse(self.closed_side(Side::Web));
            }
            if state.ask_prompt.is_some() {
                drop(state);
                return refuse("ya se solicitó tu confirmación para una consulta web en este turno");
            }
            let Some(req) = state.turn.clone() else {
                let why = state.block_reason.clone()
                    .unwrap_or_else(|| "la consulta web no está habilitada en este turno".to_owned());
                drop(state);
                return refuse(&why);
            };
            if !page && contains_forbidden_literal(value, &state.forbidden_literals) {
                drop(state);
                return refuse(INVALID_QUERY);
            }
            if page {
                let from_user = state.original_user.as_deref()
                    .is_some_and(|u| u.split_whitespace().any(|w| w.trim_matches(['(', ')', '<', '>', ',', '.', ';', '"', '\'']) == value));
                let from_search = state.allowed_urls.contains(value);
                if !from_user && !from_search {
                    drop(state);
                    return refuse("solo se pueden leer páginas HTTPS indicadas por el usuario o devueltas por web_search en este turno");
                }
                if state.fetches_used >= MAX_WEB_FETCHES_PER_TURN {
                    drop(state);
                    return refuse("se alcanzó el límite de páginas leídas en este turno; responde con la evidencia recibida");
                }
                state.fetches_used += 1;
            } else {
                if state.searches_used >= MAX_WEB_SEARCHES_PER_TURN {
                    drop(state);
                    return refuse("se alcanzó el límite de búsquedas web en este turno; responde con la evidencia recibida");
                }
                let key = words(value);
                if !key.is_empty() && !state.seen_queries.insert(key) {
                    drop(state);
                    return refuse("ya se buscó esa misma consulta en este turno; reformula con términos distintos o responde con la evidencia recibida");
                }
                state.searches_used += 1;
            }
            (req, state.original_user.clone())
        };

        request.query = value.to_owned();
        let label = if page { "HTTPS" } else { self.search_target(&request).label };
        if settings::load().mode == Mode::Ask {
            let explicit = !page && original_user.as_deref().is_some_and(explicit_web_request);
            if !explicit {
                let input = if page { Input::Page(request.query.clone()) } else { Input::Search(request.clone()) };
                let prompt = self.offer_web(input, label, (!page).then_some(request));
                let mut state = self.web.lock().unwrap();
                state.ask_prompt = Some(prompt);
                state.tainted_by_web = true;
                return ToolOutcome::Result(json!({"status":"needs_confirmation","provider":label,"query":value}).to_string());
            }
        }
        let result = if page {
            let preserve_search = self.web.lock().unwrap().searches_used > 0;
            self.read_page(value, preserve_search).map(|(page_ans, _)| (page_ans, label, String::new()))
        } else {
            let has_native_evidence = self.web.lock().unwrap().evidence.iter()
                .any(|rec| !matches!(rec.provider.as_str(), "Exa" | "Tavily" | "HTTPS"));
            let (target, result, notice) = self.lookup_with(&request, !has_native_evidence);
            if result.is_ok() || !has_native_evidence {
                let extra_hosts = web_research::query_hosts(&request.query);
                let reply = result.as_ref().map_err(|e| e.to_owned()).and_then(|evidence|
                    render_with_hosts(evidence.clone(), target.label, &extra_hosts).ok_or_else(|| failure(target.label)))
                    .map(|answer| format!("{notice}{answer}"));
                self.save_search(&request, target.label, &reply, &notice);
            }
            result.map(|answer| (answer, target.label, notice))
        };
        match result {
            Err(why) => {
                self.web.lock().unwrap().last_error = Some(why.clone());
                refuse(&why)
            }
            Ok((answer, label, notice)) => {
                let answer = if page { answer } else { self.enrich_thin_answer(answer) };
                {
                    let mut state = self.web.lock().unwrap();
                    state.tainted_by_web = true;
                    for row in &answer.sources {
                        state.allowed_urls.insert(row.url.clone());
                    }
                    state.evidence.push(WebRecord {
                        query: value.to_owned(),
                        provider: label.to_owned(),
                        retrieved: answer.retrieved.clone(),
                        summary: redact_public(&answer.summary),
                        sources: answer.sources.clone(),
                        notice: notice.clone(),
                    });
                }
                self.waits.reads_web(self.conversation_key().as_ref());
                let mut evidence = web_evidence(value, label, &answer);
                if self.work_waits_here() { evidence["aether_next"] = json!(WORK_WAITS); }
                if !notice.is_empty() {
                    evidence["notice"] = json!(notice.trim());
                    if !matches!(label, "Exa" | "Tavily") {
                        evidence["coverage"] = json!("limited");
                    }
                }
                ToolOutcome::Result(evidence.to_string())
            }
        }
    }

    pub(in crate::aether) fn finalize_web_reply(&self, raw_reply: &str) -> String {
        let (evidence, ask_prompt, last_error, original_user) = {
            let mut state = self.web.lock().unwrap();
            if state.finalized {
                return raw_reply.to_owned();
            }
            if state.evidence.is_empty() && state.ask_prompt.is_none() && state.last_error.is_none() {
                return raw_reply.to_owned();
            }
            // The generated citation footer can be longer than the question detector's window.
            // Decide on the answer itself, before adding the sources.
            if crate::aether::waits::leaves_a_question(raw_reply) { state.wanted = None; }
            state.finalized = true;
            (
                std::mem::take(&mut state.evidence),
                state.ask_prompt.take(),
                state.last_error.take(),
                state.original_user.clone(),
            )
        };
        if !evidence.is_empty() {
            let mut sources: Vec<Citation> = Vec::new();
            let mut providers: Vec<String> = Vec::new();
            let mut notices: Vec<String> = Vec::new();
            let mut fallback_summaries: Vec<String> = Vec::new();
            let mut query_host_allowlist: Vec<String> = original_user
                .as_deref()
                .map(web_research::query_hosts)
                .unwrap_or_default();
            let mut retrieved = String::new();
            for rec in evidence {
                for host in web_research::query_hosts(&rec.query) {
                    if !query_host_allowlist.contains(&host) {
                        query_host_allowlist.push(host);
                    }
                }
                if !providers.iter().any(|p| p == &rec.provider) {
                    providers.push(rec.provider);
                }
                if !rec.retrieved.is_empty() {
                    retrieved = rec.retrieved;
                }
                let note = rec.notice.trim();
                if !note.is_empty() && !notices.iter().any(|n| n == note) {
                    notices.push(note.to_owned());
                }
                let summary = rec.summary.trim();
                if !summary.is_empty() && !fallback_summaries.iter().any(|s| s == summary) {
                    fallback_summaries.push(summary.to_owned());
                }
                for row in rec.sources {
                    if sources.len() < MAX_MERGED_SOURCES && !sources.iter().any(|s| s.url == row.url) {
                        sources.push(row);
                    }
                }
            }
            let mut hosts: Vec<String> = sources.iter().filter_map(|row| prose::host(&row.url)).collect();
            for host in query_host_allowlist {
                if !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
            let cleaned = plain_summary(&without_model_citations(raw_reply), &hosts)
                .or_else(|| {
                    (!fallback_summaries.is_empty())
                        .then(|| plain_summary(&fallback_summaries.join("\n\n"), &hosts))
                        .flatten()
                })
                .unwrap_or_else(|| "La búsqueda no devolvió un resumen que pueda mostrarte.".to_owned());
            let label = providers.join(" y ");
            let prefix = if notices.is_empty() { String::new() } else { format!("{}\n\n", notices.join("\n")) };
            let footer = if sources.is_empty() {
                format!("Búsqueda de {label} sin enlaces verificables.")
            } else {
                let lines: Vec<String> = sources.iter().map(citation_line).collect();
                format!("Fuentes de {label} (consulta: {retrieved}):\n{}", lines.join("\n"))
            };
            let final_text = format!("{prefix}{cleaned}\n\n{footer}");
            self.web_session(|s| {
                if s.last.is_some() {
                    s.answer = Some(final_text.clone());
                    s.error = None;
                }
            });
            return final_text;
        }
        if let Some(prompt) = ask_prompt {
            if raw_reply.contains("Buscar en internet") {
                return raw_reply.to_owned();
            }
            if raw_reply.trim().is_empty() {
                return prompt;
            }
            return format!("{}\n\n{prompt}", raw_reply.trim_end());
        }
        if let Some(err) = last_error {
            if raw_reply.trim().is_empty() {
                return err;
            }
            if !raw_reply.contains(&err) && !raw_reply.to_lowercase().contains("no pudo completar") {
                return format!("{}\n\nNota web: {err}", raw_reply.trim_end());
            }
        }
        raw_reply.to_owned()
    }

    pub(in crate::aether) fn take_web_note(&self) -> Option<String> {
        if self.web.lock().unwrap().finalized { return None; }
        if self.web_decision().starts_with("Respondí con documentos locales.") {
            // The console already projects the decision on the answer.
            if self.console_events.lock().unwrap().is_none() { return Some(self.web_decision()); }
        }
        None
    }
}
