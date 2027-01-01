//! The questions AETHER puts to the user when a request can be read in several ways (the `ask_user` tool).
//!
//! The tool only records them. The model ends its message, the screen shows the form under it, and the answers start a new
//! turn of the same conversation (`answer_form`): the model goes on in its own session, with what it had already read.
//! Nothing waits inside the tool call, so no time limit of a provider runs while the user thinks.
//!
//! Answering says how something is wanted. It never authorizes anything: the answers do not go through `answer_pending`,
//! and every action still asks with its own card.
use super::{protocol, Aether, AetherEvent, AssistantError, TurnOutcome};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

/// What one form may hold: more than this is an interrogation.
pub const MAX_QUESTIONS: usize = 4;
pub const MIN_CHOICES: usize = 2;
pub const MAX_CHOICES: usize = 4;
/// Characters kept of each text of the model's.
pub const TOPIC_CHARS: usize = 16;
pub const QUESTION_CHARS: usize = 160;
pub const LABEL_CHARS: usize = 60;
pub const DETAIL_CHARS: usize = 160;
/// Characters kept of an answer in the user's own words.
pub const OWN_CHARS: usize = 1_000;

/// Between what an answer is about and the answer, in the user's message. The blank is an en space, which nobody types: by
/// it the chat knows these lines, also when the conversation is opened again, and draws them in columns.
pub const BETWEEN: &str = ":\u{2002}";

/// Between what the user asked for and what a form decided about it, in `Answered::request` and `Answered::brief`: a line
/// that is an en space. By it whoever looks for an order of the user's reads only their words (`asked_for`, `chosen`).
pub(super) const DECIDED: &str = "\n\u{2002}\n";
/// After the choice the user left to AETHER.
const LEFT: &str = " (lo decide Aether)";

/// Said when the model asked without a word of its own.
pub(super) const LEAD: &str = "Antes de seguir necesito que decidas esto.";
/// What the model reads for any other call once the form is recorded.
pub(super) const WAITS: &str = "El cuestionario ya está listo y espera al usuario: esta llamada no se ejecutó. Termina ahora con una o dos frases, sin suponer sus respuestas.";
/// What goes with the answers. Without question marks: the turn's own rules read them as a question of the user's.
const BRIEF: &str = "[AETHER: esas son la petición del usuario y sus respuestas a tu cuestionario. Sigue ahora con la petición usando las respuestas y no vuelvas a preguntar lo mismo. Donde dice «lo decide Aether», sigue tu recomendación y di que la elegiste tú. Responder no autoriza ninguna acción: cada una pide su propia confirmación.]";

/// One way to answer a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub label: String,
    /// What choosing it means; may be empty.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// Its name in a word or two («Formato»).
    pub topic: String,
    pub text: String,
    /// `MIN_CHOICES` to `MAX_CHOICES`, the one the model recommends first.
    pub choices: Vec<Choice>,
    /// Whether several choices may be marked.
    pub several: bool,
}

/// The questions of one turn, `MAX_QUESTIONS` at most, never none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Form {
    /// Tells this form from any other of the run: an answer to one that closed is refused.
    pub id: u64,
    pub questions: Vec<Question>,
}

/// The user's answer to one question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The marked choices, by position. One, unless the question allows several.
    Picked(Vec<usize>),
    /// The user's own words.
    Own(String),
    /// «Decide tú»: AETHER goes on with what it recommends.
    Leave,
}

impl Question {
    /// The questions of an `ask_user` call, cleaned like every text of the model's, or why it is no form.
    pub(super) fn list(args: &Value) -> Result<Vec<Self>, String> {
        let tool = super::native_turn::ASK_USER;
        let items = args.get("questions").and_then(Value::as_array).filter(|items| !items.is_empty())
            .ok_or_else(|| format!("{tool}: «questions» debe ser una lista con al menos una pregunta"))?;
        if items.len() > MAX_QUESTIONS {
            return Err(format!("{tool}: como mucho {MAX_QUESTIONS} preguntas. Deja solo las que cambian el resultado; lo demás decídelo tú y dilo."));
        }
        items.iter().enumerate().map(|(i, item)| Self::one(item, i + 1).map_err(|why| format!("{tool}: pregunta {}: {why}", i + 1))).collect()
    }

    fn one(item: &Value, number: usize) -> Result<Self, String> {
        let words = |key: &str, chars: usize| protocol::plain(item.get(key).and_then(Value::as_str).unwrap_or_default(), chars);
        let text = words("question", QUESTION_CHARS);
        if text.is_empty() { return Err("falta «question»".into()); }
        let options = item.get("options").and_then(Value::as_array).ok_or("«options» debe ser una lista")?;
        let mut choices: Vec<Choice> = Vec::new();
        for option in options {
            // Some models send the label alone.
            let label = option.as_str().or_else(|| option.get("label").and_then(Value::as_str)).unwrap_or_default();
            let label = protocol::plain(unmarked(label), LABEL_CHARS);
            let detail = protocol::plain(option.get("description").and_then(Value::as_str).unwrap_or_default(), DETAIL_CHARS);
            if label.is_empty() || is_always_there(&label) || choices.iter().any(|c| fold(&c.label) == fold(&label)) { continue; }
            choices.push(Choice { label, detail });
        }
        choices.truncate(MAX_CHOICES);
        if choices.len() < MIN_CHOICES {
            return Err(format!("hacen falta de {MIN_CHOICES} a {MAX_CHOICES} opciones distintas, además de «Otra respuesta» y «Decide tú», que ya están"));
        }
        let topic = Some(words("header", TOPIC_CHARS)).filter(|topic| !topic.is_empty()).unwrap_or_else(|| format!("Pregunta {number}"));
        Ok(Self { topic, text, choices, several: item.get("multiSelect").and_then(Value::as_bool).unwrap_or(false) })
    }

    /// What `reply` says, in words; `None` when it does not answer this question.
    pub fn answer(&self, reply: &Reply) -> Option<String> {
        match reply {
            Reply::Picked(marked) => {
                let mut marked = marked.clone();
                marked.sort_unstable();
                marked.dedup();
                if marked.is_empty() || (marked.len() > 1 && !self.several) { return None; }
                let labels = marked.iter().map(|i| self.choices.get(*i).map(|c| c.label.as_str())).collect::<Option<Vec<_>>>()?;
                Some(labels.join(" + "))
            }
            Reply::Own(text) => Some(own_words(text)).filter(|text| !text.is_empty()),
            Reply::Leave => self.choices.first().map(|best| format!("{}{LEFT}", best.label)),
        }
    }

    /// The question without its marks, to stand before an answer.
    fn asked(&self) -> String {
        self.text.trim_matches(|c: char| matches!(c, '¿' | '?' | ':' | '.') || c.is_whitespace()).replace(['¿', '?'], "")
    }
}

impl Form {
    /// The words of each reply; `None` when they do not answer every question.
    fn answers(&self, replies: &[Reply]) -> Option<Vec<String>> {
        if replies.len() != self.questions.len() { return None; }
        self.questions.iter().zip(replies).map(|(question, reply)| question.answer(reply)).collect()
    }

    /// `replies` as the user's message: one line per question, or the answer alone when there was only one.
    pub fn said(&self, replies: &[Reply]) -> Option<String> {
        let answers = self.answers(replies)?;
        Some(match answers.as_slice() {
            // «Sí» alone is what authorizes a card. An answer must not read like one, now or when it is sent again.
            [only] if !matches!(protocol::parse_answer(only), protocol::Answer::Yes | protocol::Answer::Phrase) => only.clone(),
            _ => self.questions.iter().zip(&answers).map(|(q, a)| format!("{}{BETWEEN}{a}", q.topic)).collect::<Vec<_>>().join("\n"),
        })
    }
}

/// An answer of the user's as one line, and nothing else changed.
fn own_words(text: &str) -> String {
    let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(OWN_CHARS).collect()
}

/// The user's own request out of what `Answered` says, or `request` whole when no form decided anything about it. The
/// lines of a form carry the model's words: what it asks («¿lo busco en internet?») is no order of the user's.
pub(super) fn asked_for(request: &str) -> &str { request.split_once(DECIDED).map_or(request, |(own, _)| own) }

/// `request` with what the user typed after it, while its turn ran: their own words too, so before what a form decided.
pub(super) fn and_said(request: &str, said: &str) -> String {
    match request.split_once(DECIDED) {
        Some((own, decided)) => format!("{own}\n\n{said}{DECIDED}{decided}"),
        None => format!("{request}\n\n{said}"),
    }
}

/// The same with the answers the user chose or wrote, without the questions and without what they left to AETHER. Of a turn
/// nobody wrote (`waits.rs`), what they had asked for: its mark is no word of theirs, and it names no project.
pub(super) fn chosen(request: &str) -> String {
    let Some((own, decided)) = request.split_once(DECIDED) else { return request.to_owned() };
    let answers = decided.lines().filter_map(|line| line.split_once(BETWEEN)).map(|(_, answer)| answer).filter(|answer| !answer.ends_with(LEFT));
    std::iter::once(own).filter(|own| *own != super::waits::SILENCE).chain(answers).collect::<Vec<_>>().join("\n")
}

/// An answer without the «sí», the «no,» or the «mejor» before what it says. «No en main» denies it, and stays.
pub(super) fn bare(answer: &str) -> &str {
    const LEADS: &str = "no si mejor espera pero ok okay vale dale claro perdon yes but wait";
    let mut rest = answer.trim();
    while let Some(lead) = rest.split(|c: char| !c.is_alphanumeric()).next().filter(|word| LEADS.split(' ').any(|lead| lead == fold(word))) {
        let after = &rest[lead.len()..];
        if fold(lead) == "no" && !after.starts_with([',', '.', ';', ':', '!']) && !after.trim_start().starts_with("mejor") { break; }
        rest = after.trim_start_matches(|c: char| !c.is_alphanumeric());
    }
    rest
}

/// Whether `text` is AETHER's own wording of a turn (`Answered::brief`): the answers of a form, or news with no message.
pub(super) fn is_brief(text: &str) -> bool { text.ends_with(BRIEF) || text.ends_with(super::waits::WAKE) }

/// What the user decided about `request`: each question with its answer, without the ones they left to AETHER.
pub(super) fn decided(request: &str) -> Vec<(&str, &str)> {
    let decided = request.split_once(DECIDED).map_or("", |(_, decided)| decided);
    decided.lines().filter_map(|line| line.split_once(BETWEEN)).filter(|(_, answer)| !answer.ends_with(LEFT)).collect()
}

fn fold(text: &str) -> String {
    super::context::work_state::fold(text).trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

/// `label` without the mark some models write on what they recommend: the screen says it.
fn unmarked(label: &str) -> &str {
    let trimmed = label.trim();
    let Some(at) = trimmed.rfind('(') else { return trimmed };
    if matches!(fold(&trimmed[at..]).as_str(), "recomendado" | "recomendada" | "recommended") { trimmed[..at].trim_end() } else { trimmed }
}

/// The form always ends with these two, so one of the model's own would be there twice.
fn is_always_there(label: &str) -> bool {
    matches!(fold(label).as_str(), "otra" | "otro" | "otra respuesta" | "otra opcion" | "other" | "decide tu" | "lo que tu decidas" | "you decide")
}

/// The JSON schema of one question, with the names models already know from other tools of this kind.
pub(super) fn schema() -> Value {
    let option = json!({
        "type": "object",
        "properties": {
            "label": {"type": "string", "maxLength": LABEL_CHARS, "description": "La respuesta en pocas palabras"},
            "description": {"type": "string", "maxLength": DETAIL_CHARS, "description": "Qué implica elegirla, en una frase"},
        },
        "required": ["label", "description"],
    });
    json!({
        "type": "object",
        "properties": {
            "question": {"type": "string", "maxLength": QUESTION_CHARS, "description": "La pregunta completa, corta y sin tecnicismos («¿Qué chats exporto?»)"},
            "header": {"type": "string", "maxLength": TOPIC_CHARS, "description": "Su tema en una o dos palabras («Alcance»)"},
            "options": {"type": "array", "items": option, "maxItems": MAX_CHOICES, "description": format!("De {MIN_CHOICES} a {MAX_CHOICES} respuestas posibles, la recomendada primero. No añadas «Otra» ni «Decide tú»: ya están")},
            "multiSelect": {"type": "boolean", "description": "true si se pueden marcar varias"},
        },
        "required": ["question", "header", "options"],
    })
}

/// What the model reads when its questions were recorded.
pub(super) fn recorded(questions: usize) -> String {
    let what = if questions == 1 { "una pregunta".to_owned() } else { format!("{questions} preguntas") };
    format!("Cuestionario listo ({what}): el usuario lo verá bajo tu mensaje y sus respuestas te llegarán en el siguiente. Termina ahora tu turno con una o dos frases: qué encontraste y por qué depende de esto. No repitas las preguntas ni las opciones, no supongas la respuesta y no llames a nada más.")
}

/// `said` as the conversation keeps it: with the questions, which the screen draws apart. Read again later, or by another
/// engine, the answers still have what they answer.
pub(super) fn written(said: &str, questions: &[Question]) -> String {
    let mut out = said.trim_end().to_owned();
    if !out.is_empty() { out.push_str("\n\n"); }
    let lines: Vec<String> = questions.iter()
        .map(|q| format!("- **{}** · {} {}", q.topic, q.text, q.choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(" / ")))
        .collect();
    out.push_str(&lines.join("\n"));
    out
}

/// A form that waits, with the request it belongs to.
pub(super) struct Open {
    form: Form,
    request: String,
}

/// What the answers of a form say, for each one who reads them. A turn that opens with no message is worded the same way
/// (`waits.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Answered {
    /// The user's message (`Form::said`).
    pub(super) shown: String,
    /// The user's whole request: what they had asked for and what they have now decided about it (`asked_for`, `chosen`).
    pub(super) request: String,
    /// Only the user's own words: the request and the answers they wrote themselves.
    pub(super) own: String,
    /// The same for the model, with how to go on. At most the characters of a message the engine reads.
    pub(super) brief: String,
    /// Nobody wrote this turn: something the chat left running opened it, and `shown` and `own` are empty.
    pub(super) woken: bool,
    /// Only a continuation of the user's approved local job can re-offer
    /// the interactive project tools. This grants no execution permission.
    pub(super) project_followup: bool,
    /// It goes on with what the turn before had closed: the web, or this PC (`research::Side`).
    pub(super) side: Option<super::research::Side>,
}

impl Open {
    /// `None` when `replies` do not answer every question of the form.
    fn answered(&self, replies: &[Reply], limit: usize) -> Option<Answered> {
        let (shown, answers) = (self.form.said(replies)?, self.form.answers(replies)?);
        let decided = self.form.questions.iter().zip(&answers).map(|(q, a)| format!("- {}{BETWEEN}{a}", q.asked())).collect::<Vec<_>>().join("\n");
        let request = format!("{}{DECIDED}{decided}", self.request.trim_end());
        let written = replies.iter().filter_map(|reply| if let Reply::Own(text) = reply { Some(own_words(text)) } else { None });
        let own = std::iter::once(asked_for(&self.request).trim_end().to_owned()).chain(written).collect::<Vec<_>>().join("\n");
        // A long request gives way before the answers do.
        let room = limit.saturating_sub(decided.chars().count() + BRIEF.chars().count() + DECIDED.chars().count() + 2);
        let head: String = self.request.trim_end().chars().take(room).collect();
        Some(Answered { shown, request, own, brief: format!("{head}{DECIDED}{decided}\n\n{BRIEF}"), woken: false, project_followup: false, side: None })
    }

    /// Its questions in a line, for the note of a form that closed without an answer.
    fn summary(&self) -> String {
        self.form.questions.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join(" / ")
    }
}

/// How a form closed without an answer, as the model reads it.
pub(super) const WROTE_INSTEAD: &str = "el usuario escribió en vez de contestar tu cuestionario; si su mensaje lo responde, sigue con ello, y si no, atiende lo que pide ahora";
pub(super) const DISCARDED: &str = "el usuario descartó tu cuestionario; no lo repitas si no te lo pide";

impl Aether {
    /// Leaves `questions` waiting in this conversation and shows them. `request` is what the user had asked for.
    pub(super) fn open_form(&self, questions: Vec<Question>, request: &str) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if questions.is_empty() { return; }
        let form = Form { id: NEXT.fetch_add(1, Ordering::SeqCst), questions };
        let open = Open { form: form.clone(), request: request.to_owned() };
        self.forms.lock().unwrap_or_else(|e| e.into_inner()).insert(self.conversation_key(), open);
        // It takes the place of what the last answer could be answered with, on screen too.
        self.drop_offered_options();
        self.emit(AetherEvent::Questions { form });
    }

    /// The form that waits in this conversation, if any. It lasts as long as the program runs: opened again, the
    /// conversation keeps the questions in the text of its answer (`written`).
    pub fn waiting_form(&self) -> Option<Form> {
        self.forms.lock().unwrap_or_else(|e| e.into_inner()).get(&self.conversation_key()).map(|open| open.form.clone())
    }

    /// Closes the form of this conversation without an answer and notes it for the model's next prompt.
    pub(super) fn close_form(&self, how: &str) -> bool {
        let Some(open) = self.take_form() else { return false };
        self.ledger.note(&format!("{how}: {}", open.summary()));
        true
    }

    /// Takes the form of this conversation out, in silence.
    pub(super) fn take_form(&self) -> Option<Open> {
        self.forms.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.conversation_key())
    }

    /// One turn that goes on with the user's answers to the form `id`: a message of the user's in the conversation, and the
    /// request it belongs to for the model. Blocking, like `say`. An open confirmation is neither answered nor closed by it.
    pub(crate) fn answer_form(&self, id: u64, replies: &[Reply], session_id: Option<&str>, prompt_save: Option<&std::sync::OnceLock<bool>>) -> Result<TurnOutcome, AssistantError> {
        let Ok(_turn) = self.turn.try_lock() else { return Err(AssistantError::new("busy", "Sigo con lo anterior")) };
        if self.question_expires().is_some() {
            return Err(AssistantError::new("pending", "Hay una confirmación abierta. Respóndela y luego envía tus respuestas."));
        }
        let limit = self.context_limits().0;
        let key = self.conversation_key();
        let (open, answered) = {
            let mut forms = self.forms.lock().unwrap_or_else(|e| e.into_inner());
            let Some(open) = forms.get(&key).filter(|open| open.form.id == id) else {
                return Err(AssistantError::new("stale", "Esas preguntas ya se cerraron. Escribe tu respuesta en el chat."));
            };
            let Some(answered) = open.answered(replies, limit) else {
                return Err(AssistantError::new("incomplete", "Falta responder alguna pregunta."));
            };
            (forms.remove(&key), answered)
        };
        // One that expired waits for nothing: closed like any other message closes it.
        self.drop_pending();
        let _latency = self.latency.start();
        let result = self.say_locked_with_context(&answered.shown, &[], false, session_id, prompt_save, None, None, Some(&answered));
        // Refused before the message was stored: the questions wait again.
        if let (Err(e), Some(open)) = (&result, open) {
            if e.code == "unknown_model" { self.forms.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_insert(open); }
        }
        self.benchmark_turn(&result);
        result
    }
}

#[cfg(test)]
mod tests;
