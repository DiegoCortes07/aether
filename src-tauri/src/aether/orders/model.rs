//! What an order («encargo») is made of: the words that allow it, its steps, how often each problem was tried, what the
//! list shows and what is told at the end. Pure: nothing here launches, stores or reads anything.
//!
//! The whole order is one document. Only the process that carries orders (`worker.rs`) changes it, and what the user
//! writes meanwhile reaches it as a `Command`.
use super::says;
use serde::{Deserialize, Serialize};

/// Tries for one problem of one step before it waits for the user.
pub const TRIES: u8 = 3;
/// Agents one order may have.
pub const MOST_AGENTS: usize = 12;
/// Characters of what a program or a check said that are kept and shown.
const SAID_CHARS: usize = 300;
/// A title is one line of a box at the corner of the chat.
const TITLE_CHARS: usize = 60;
/// What is remembered of what happened in an order: the last things, once there are more.
const MOST_LOGGED: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status { Working, Paused, Done, Cancelled }

impl Status {
    pub fn as_str(self) -> &'static str {
        match self { Self::Working => "working", Self::Paused => "paused", Self::Done => "done", Self::Cancelled => "cancelled" }
    }

    /// Nothing changes it any more.
    pub fn is_over(self) -> bool { matches!(self, Self::Done | Self::Cancelled) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Pending,
    Working,
    /// It waits for the user: its `question` says what for. Only that step, and what comes after it.
    Asking,
    Done,
    /// Left out by the user, or with nothing left to do for it.
    Dropped,
}

impl State {
    pub fn is_over(self) -> bool { matches!(self, Self::Done | Self::Dropped) }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub id: String,
    /// The chat that gave it, where its news go.
    #[serde(default)]
    pub conversation: Option<String>,
    pub title: String,
    pub repo: String,
    pub grant: Grant,
    /// Where the work of its agents is joined and checked. Nobody else's.
    #[serde(default)]
    pub tree: Option<Tree>,
    pub steps: Vec<Step>,
    pub status: Status,
    pub created_ms: u64,
    #[serde(default)]
    pub ended_ms: Option<u64>,
    /// What was done and decided on the way, for whoever asks.
    #[serde(default)]
    pub log: Vec<Said>,
    /// Checks that nobody wants any more and may still be running.
    #[serde(default)]
    pub drops: Vec<Job>,
    /// Grows with each save: whoever holds an older one writes nothing.
    #[serde(skip)]
    pub revision: i64,
    /// What the chat has to be told, stored together with the order.
    #[serde(skip)]
    pub news: Vec<News>,
}

/// What the user allowed. Only the host writes it, from words they typed: nothing a model, an agent or a page says gets here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub words: String,
    /// What they answered or added later, also typed by them.
    #[serde(default)]
    pub later: Vec<Said>,
    pub land: Land,
    /// They asked for the program to be built, not only checked.
    pub build: bool,
    /// Where it is checked and built. `None` until they say it.
    #[serde(default)]
    pub place: Option<Place>,
    /// They were told that nothing can check this project, and still want it.
    #[serde(default)]
    pub unchecked: bool,
    /// They were told that the target lacks commits this work starts from, and want those there too.
    #[serde(default)]
    pub strays: bool,
    /// What waits for their yes, because they said so: «compila cuando yo te diga».
    #[serde(default)]
    pub holds: Vec<Hold>,
    /// What else they asked for once it ends. It only reminds the chat of it: what it may do then is read from `words`.
    #[serde(default)]
    pub then: String,
}

/// What the user may want to say yes to once it is its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold { Check, Land }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said { pub ms: u64, pub words: String }

/// Where the joined work ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Land {
    Into(String),
    /// They want it joined and did not say where.
    Unsaid,
    /// It stays in the order's own branch and no other one moves.
    Apart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place { Here, Cloud }

impl Place {
    pub fn said(self) -> &'static str { match self { Self::Here => "en este PC", Self::Cloud => "en la nube" } }
}

/// A branch with a folder of its own, and the commit it starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree { pub branch: String, pub path: String, pub base: String }

/// The end of a branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tip { pub branch: String, pub sha: String }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub after: Vec<String>,
    pub state: State,
    /// What it is at, in a few words, next to its title.
    #[serde(default)]
    pub note: String,
    pub work: Work,
    /// What an agent has to do for it, from the moment it is known until one of them did it.
    #[serde(default)]
    pub todo: Option<Errand>,
    /// The agents that were launched for it, the last one being the current one: its own, or the ones that repair something.
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default)]
    pub troubles: Vec<Trouble>,
    #[serde(default)]
    pub question: Option<Question>,
    /// What the user added when they asked for another try, for whoever does it.
    #[serde(default)]
    pub advice: Option<Said>,
    /// Nothing is tried for it before this time.
    #[serde(default)]
    pub not_before_ms: u64,
    /// What only the user can do and is not an answer here, like saving their changes: it goes on by itself once it is done.
    #[serde(default)]
    pub waits: Option<String>,
    /// It was still so in this look.
    #[serde(skip)]
    pub held: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Work {
    /// An agent in a worktree of its own.
    Agent { task: String, #[serde(default)] wish: Wish, #[serde(default)] tip: Option<Tip> },
    /// The branches of the agents, one by one, into the order's own.
    Join(Merging),
    /// The project's checks over the joined work, and its build when it was asked for. `count`: how many were started.
    /// `did`: what else had to be done for them.
    Check { #[serde(default)] job: Option<Job>, #[serde(default)] report: Option<Report>, #[serde(default)] count: u32, #[serde(default)] did: Vec<String> },
    /// What the cloud built, brought here.
    Fetch { #[serde(default)] files: Vec<File> },
    /// The target branch moved to the commit that passed.
    Land { #[serde(default)] aim: Option<Aim> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Merging {
    pub joined: Vec<Tip>,
    /// Branches the user chose to go on without.
    pub left_out: Vec<String>,
    /// Where the target ends since it moved: it comes in before anything else.
    pub fresh: Option<Tip>,
}

/// What the user said about the agent itself; what they did not say, Aether chooses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish { pub program: Option<String>, pub model: Option<String>, pub effort: Option<String>, pub profile: Option<String> }

/// One agent in one terminal. What names it is chosen and saved before anything is launched: that is how it is found again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub mission: String,
    pub errand: Errand,
    pub program: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    pub tree: Tree,
    pub phase: Phase,
    /// The terminal it is in and the session of its program, once they are known.
    #[serde(default)]
    pub terminal: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    /// When it was last given something to do.
    pub since_ms: u64,
    /// The last thing it asked the user in its own terminal that was told in the chat.
    #[serde(default)]
    pub asked: Option<String>,
    /// Its program had nothing left to spend: the next one is another.
    #[serde(default)]
    pub spent: bool,
    /// What somebody else saw when comparing its work with what was asked.
    #[serde(default)]
    pub review: Option<Review>,
    /// The user closed its terminal, and was asked what now.
    #[serde(default)]
    pub closed: bool,
}

/// A look at the work of an agent by another model, over one commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub sha: String,
    /// What was missing. Empty when nothing was, or when nobody could look.
    #[serde(default)]
    pub missing: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Planned,
    /// Its launch said no. A slow terminal host says that too when it did start it, so it is looked for before another one.
    Refused,
    Working,
    Over,
}

/// What an agent is sent to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Errand {
    /// The task of its step.
    Task,
    /// To join a branch that clashes with what the order already has.
    Merge { branch: String, sha: String, files: Vec<String> },
    /// To make a check pass. `slow`: nothing says that the code is wrong, and it was cut by its time limit again and again.
    Fix { check: String, output: String, #[serde(default)] slow: bool },
}

/// A check that was started, over which commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub commit: String,
    pub place: Place,
    pub build: bool,
    /// What the cloud calls it.
    #[serde(default)]
    pub remote: Option<String>,
}

/// What was observed of a check, never what somebody says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// The commit that passed: the one given, or a later one if it was repaired on the way.
    pub commit: String,
    pub checks: Vec<Checked>,
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked { pub name: String, pub ok: bool, #[serde(default)] pub detail: String }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File { pub path: String, pub sha256: String }

/// The move of a branch, saved before it is made: whoever finds it later sees whether it happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aim { pub branch: String, pub from: String, pub to: String }

/// What can go wrong with a step. Each one, with what it is about, has its own tries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// Its terminal is gone, or its turn broke.
    Fell,
    /// Alive, and without a sign for too long.
    Stuck,
    /// The account of its program has nothing left.
    Quota,
    /// It ended without a branch that can be joined.
    Unfinished,
    /// What it did is not what was asked.
    Short,
    /// It could not be started.
    Launch,
    Conflict,
    /// A check said no.
    Failed,
    /// A check was cut by its time limit: it said nothing.
    Slow,
    /// The machine, the way to it or what runs there.
    Cloud,
    /// The target went on while this was being checked.
    Moved,
    /// Git or the disk of this PC.
    Local,
}

impl Problem {
    /// How the list says it.
    pub fn said(self) -> &'static str {
        match self {
            Self::Fell => "se cayó",
            Self::Stuck => "se quedó pegado",
            Self::Quota => "se quedó sin cuota",
            Self::Unfinished => "no cerró su rama",
            Self::Short => "le faltó algo",
            Self::Launch => "no arrancó",
            Self::Conflict => "choque entre ramas",
            Self::Failed => "falló",
            Self::Slow => "tardó demasiado",
            Self::Cloud => "falló la nube",
            Self::Moved => "la rama de destino avanzó",
            Self::Local => "falló en este PC",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    pub problem: Problem,
    /// Which branch, which check: the same problem about something else is another one.
    pub about: String,
    pub tries: u8,
    /// What happened the last time.
    pub said: String,
}

/// What the user has to decide. The answer is theirs, typed: the options only help.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub asks: Asks,
    pub text: String,
    pub options: Vec<String>,
    /// Tells it from another one of the same step: an answer to an older one changes nothing.
    pub asked_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asks {
    /// Into which branch.
    Target,
    /// Where it is built.
    Place,
    /// Whether it goes on without checks, because the project has none.
    Unchecked,
    /// Whether commits that nobody made for this order go into the target with it.
    Strays,
    /// Whether it does now what they wanted to be asked about first.
    GoAhead,
    /// What an agent asked when it stopped. The answer is for it.
    Agent,
    /// What to do with a problem that was tried enough.
    Trouble,
}

/// Something the chat has to tell. The rest is only in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub kind: Telling,
    pub text: String,
    /// What of the order waits for the user, as `Step::awaits` names it: once it does not, there is nothing to tell.
    pub about: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Telling { Question, Done }

/// What the user wrote for an order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Command {
    Pause,
    Resume,
    Cancel,
    Answer { step: String, asked_ms: u64, reply: Reply, words: String },
    /// What the user typed to change it while it goes on.
    Change { change: Change, words: String },
    /// They closed the terminal of one of its agents themselves: it is not opened again without asking.
    Closed { mission: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Land(Land),
    Place(Place),
    /// Whether it is built, and not only checked.
    Build(bool),
    /// Whether that waits for their yes.
    Hold(Hold, bool),
    Add(Hire),
    /// Something else for the agent of a step to know.
    Tell { step: String, text: String },
    /// Go on without that step.
    Without { step: String },
}

/// What an answer means, read by the host from the words typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Branch(String),
    Apart,
    Place(Place),
    Unchecked,
    /// Those commits go too.
    Along,
    /// It is the time for what waited for their yes.
    GoAhead,
    /// Try again, with what they add for whoever does it.
    Again(String),
    /// Go on without it.
    Without,
    /// What they say to the agent that asked.
    Tell(String),
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row { pub title: String, pub state: State, pub note: String }

pub fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { return text; }
    let mut short: String = text.chars().take(most.saturating_sub(1)).collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

impl Run {
    pub fn is_over(&self) -> bool { self.phase == Phase::Over }
}

impl Step {
    pub fn new(id: &str, title: &str, after: Vec<String>, work: Work) -> Self {
        Self {
            id: id.to_owned(), title: title.to_owned(), after, state: State::Pending, note: String::new(), work, todo: None,
            runs: Vec::new(), troubles: Vec::new(), question: None, advice: None, not_before_ms: 0, waits: None, held: false,
        }
    }

    /// Names what it waits for the user for, if it does.
    pub fn awaits(&self) -> Option<String> {
        match (&self.question, self.waits.as_ref().or_else(|| self.run().and_then(|run| run.asked.as_ref()))) {
            (Some(asked), _) if self.state == State::Asking => Some(format!("{}@{}", self.id, asked.asked_ms)),
            (_, Some(what)) if !self.state.is_over() => Some(format!("{}!{what}", self.id)),
            _ => None,
        }
    }

    /// Which yes it may have to wait for.
    pub fn holds(&self) -> Option<Hold> {
        match self.work { Work::Check { .. } => Some(Hold::Check), Work::Land { .. } => Some(Hold::Land), _ => None }
    }

    /// The agent that works for it now.
    pub fn run(&self) -> Option<&Run> { self.runs.last().filter(|run| !run.is_over()) }

    /// One more try at a problem: which one it is, or `None` when it was tried enough.
    pub fn again(&mut self, problem: Problem, about: &str, said: &str) -> Option<u8> {
        let said = cut(said, SAID_CHARS);
        let at = self.troubles.iter().position(|t| t.problem == problem && t.about == about);
        let trouble = match at {
            Some(at) => &mut self.troubles[at],
            None => {
                self.troubles.push(Trouble { problem, about: about.to_owned(), tries: 0, said: String::new() });
                self.troubles.last_mut().expect("it was just added")
            }
        };
        trouble.said = said;
        if trouble.tries >= TRIES { return None; }
        trouble.tries += 1;
        Some(trouble.tries)
    }

    /// The last try was not one: what it was going to do could not be done yet.
    pub fn take_back(&mut self, problem: Problem) {
        let Some(at) = self.troubles.iter().rposition(|trouble| trouble.problem == problem) else { return };
        self.troubles[at].tries = self.troubles[at].tries.saturating_sub(1);
        if self.troubles[at].tries == 0 { self.troubles.remove(at); }
    }

    pub fn ask(&mut self, asks: Asks, text: String, options: Vec<String>, now: u64) {
        self.state = State::Asking;
        self.question = Some(Question { asks, text, options, asked_ms: now });
    }

    fn settle(&mut self, state: State, note: &str) {
        self.state = state;
        self.note = note.to_owned();
        (self.question, self.todo, self.waits, self.not_before_ms) = (None, None, None, 0);
        if let Some(run) = self.runs.last_mut() { run.phase = Phase::Over; }
    }

    pub fn done(&mut self, note: &str) { self.settle(State::Done, note); }

    pub fn drop_it(&mut self, note: &str) { self.settle(State::Dropped, note); }

    /// Something before it changed. A branch that already moved stays moved, and what the user still has to say about where it
    /// ends or is checked is asked all the same. `place`: where they want it checked, once they said so.
    fn over_again(&mut self, place: Option<Place>) {
        let asks = self.question.as_ref().map(|asked| asked.asks).filter(|_| self.state == State::Asking);
        if matches!((&self.work, self.state), (Work::Land { .. }, State::Done)) || asks == Some(Asks::Target) || (asks == Some(Asks::Place) && place.is_none()) { return; }
        self.reopen();
    }

    /// It has to be done again from its beginning, with the tries it already spent.
    pub fn reopen(&mut self) {
        self.settle(State::Pending, "");
        match &mut self.work {
            Work::Check { job, report, .. } => { *job = None; *report = None; }
            Work::Fetch { files } => files.clear(),
            Work::Land { aim } => *aim = None,
            Work::Agent { .. } | Work::Join(_) => {}
        }
    }
}

impl Order {
    /// One that was just given: nothing of it started.
    pub fn new(id: &str, conversation: Option<&str>, title: &str, repo: &str, agents: Vec<Hire>, grant: Grant, now: u64) -> Self {
        Self {
            id: id.to_owned(), conversation: conversation.map(str::to_owned), title: cut(title, TITLE_CHARS), repo: repo.to_owned(), tree: None,
            steps: steps(agents, &grant), grant, status: Status::Working, created_ms: now, ended_ms: None, log: Vec::new(), drops: Vec::new(),
            revision: 0, news: Vec::new(),
        }
    }

    pub fn step(&self, id: &str) -> Option<&Step> { self.steps.iter().find(|step| step.id == id) }

    pub fn at(&self, id: &str) -> Option<usize> { self.steps.iter().position(|step| step.id == id) }

    /// Whether there is something to do for the step at `at` without the user.
    pub fn ready(&self, at: usize) -> bool {
        let step = &self.steps[at];
        match step.state {
            State::Working => true,
            // Where it ends is also where the joined work starts from.
            State::Pending if matches!(step.work, Work::Join(_)) && self.grant.land == Land::Unsaid => false,
            State::Pending => step.after.iter().all(|id| self.step(id).is_none_or(|before| before.state.is_over())),
            // They may have answered it in its own terminal.
            State::Asking => step.question.as_ref().is_some_and(|asked| asked.asks == Asks::Agent),
            State::Done | State::Dropped => false,
        }
    }

    /// Whether anything goes on without the user. An order that only waits for them keeps no process alive.
    pub fn runs(&self) -> bool {
        !self.drops.is_empty() || (self.status == Status::Working && (self.settled() || (0..self.steps.len()).any(|at| self.ready(at))))
    }

    /// Whether it is bringing what its agents did to where it ends. One that waits for the user, or for an agent that puts
    /// something right, holds nobody else.
    pub fn is_landing(&self) -> bool {
        self.status == Status::Working && self.steps.iter().any(|step| {
            !matches!(step.work, Work::Agent { .. }) && step.state == State::Working && step.run().is_none() && step.not_before_ms == 0
        })
    }

    /// What waits for the user now, one name for each thing.
    pub fn awaiting(&self) -> Vec<String> { self.steps.iter().filter_map(Step::awaits).collect() }

    /// Has the chat tell that the step at `at` waits for the user. It may be read in the middle of something else, so it says
    /// which order it is about.
    pub fn tell_question(&mut self, at: usize, text: String) {
        let step = &self.steps[at];
        let options = step.question.as_ref().filter(|_| step.state == State::Asking).map(|asked| asked.options.as_slice()).unwrap_or_default();
        let (about, text) = (step.awaits().unwrap_or_default(), says::of_order(&self.title, &says::with_options(&text, options)));
        self.news.push(News { kind: Telling::Question, text, about });
    }

    /// Remembers what was done or decided.
    pub fn record(&mut self, now: u64, text: impl Into<String>) {
        self.log.push(Said { ms: now, words: cut(&text.into(), SAID_CHARS) });
        if self.log.len() > MOST_LOGGED { self.log.drain(..self.log.len() - MOST_LOGGED); }
    }

    /// It broke whoever carried it again and again at the same point: it stops there and says so.
    pub fn fell(&mut self, why: &str, now: u64) {
        self.drops.clear();
        if self.status.is_over() { return; }
        self.status = Status::Paused;
        self.record(now, format!("se detuvo por un error de Aether: {why}"));
        self.news.push(News { kind: Telling::Question, text: says::fell(self, why), about: String::new() });
    }

    /// The step whose agent is that mission now.
    pub fn of_mission(&self, mission: &str) -> Option<usize> { self.steps.iter().position(|step| step.run().is_some_and(|run| run.mission == mission)) }

    /// Nothing is left to do.
    pub fn settled(&self) -> bool { self.steps.iter().all(|step| step.state.is_over()) }

    /// What the user has to decide, in the order of the steps.
    pub fn questions(&self) -> impl Iterator<Item = (&Step, &Question)> {
        self.steps.iter().filter(|step| step.state == State::Asking).filter_map(|step| step.question.as_ref().map(|asked| (step, asked)))
    }

    /// The branches the agents finished, in the order of the steps, without the ones left out.
    pub fn tips(&self) -> Vec<Tip> {
        let out: Vec<&String> = self.steps.iter().filter_map(|step| match &step.work { Work::Join(merging) => Some(&merging.left_out), _ => None }).flatten().collect();
        self.steps.iter().filter_map(|step| match &step.work { Work::Agent { tip: Some(tip), .. } if step.state == State::Done => Some(tip.clone()), _ => None })
            .filter(|tip| !out.contains(&&tip.branch)).collect()
    }

    /// What the agents that the one at `at` waited for left done, in the order it names them: its folder starts from the last.
    pub fn behind(&self, at: usize) -> Vec<(&str, &Tip)> {
        self.steps[at].after.iter().filter_map(|id| self.step(id)).filter_map(|step| match &step.work {
            Work::Agent { tip: Some(tip), .. } if step.state == State::Done => Some((step.title.as_str(), tip)),
            _ => None,
        }).collect()
    }

    /// The commit that passed the checks, while nothing changed after them.
    pub fn passed(&self) -> Option<&Report> {
        self.steps.iter().find_map(|step| match &step.work { Work::Check { report: Some(report), .. } if step.state == State::Done => Some(report), _ => None })
    }

    pub fn rows(&self) -> Vec<Row> {
        self.steps.iter().map(|step| Row { title: step.title.clone(), state: step.state, note: step.note.clone() }).collect()
    }

    /// How many steps are done, of how many. The ones left out do not count.
    pub fn tally(&self) -> (usize, usize) {
        let count = |state: fn(State) -> bool| self.steps.iter().filter(|step| state(step.state)).count();
        (count(|state| state == State::Done), count(|state| state != State::Dropped))
    }

    /// Does what the user wrote. `false` when it changes nothing: the order was over, or the question is another one by now.
    pub fn obey(&mut self, command: &Command, now: u64) -> bool {
        if self.status.is_over() { return false; }
        match command {
            Command::Pause => {
                let was = self.status;
                self.status = Status::Paused;
                if was != Status::Paused { self.record(now, "Lo pausaste"); }
                was != Status::Paused
            }
            Command::Resume => {
                let was = self.status;
                self.status = Status::Working;
                // «Sigue» is also the answer to a problem that was tried enough.
                let stuck: Vec<usize> = (0..self.steps.len()).filter(|&at| self.asks(at) == Some(Asks::Trouble)).collect();
                for &at in &stuck { self.try_again(at, "", now); }
                let changed = was != Status::Working || !stuck.is_empty();
                if changed { self.record(now, "Dijiste que siguiera"); }
                changed
            }
            Command::Cancel => {
                self.forget_checks();
                for step in self.steps.iter_mut().filter(|step| !step.state.is_over()) { step.drop_it("cancelado"); }
                (self.status, self.ended_ms) = (Status::Cancelled, Some(now));
                self.record(now, "Lo cancelaste");
                true
            }
            Command::Answer { step, asked_ms, reply, words } => {
                let Some(at) = self.at(step) else { return false };
                let Some(asks) = self.steps[at].question.as_ref().filter(|asked| asked.asked_ms == *asked_ms).map(|asked| asked.asks) else { return false };
                if !self.answer(at, asks, reply, now) { return false; }
                self.record(now, format!("Respondiste: «{words}»"));
                self.grant.later.push(Said { ms: now, words: words.clone() });
                true
            }
            Command::Change { change, words } => {
                if !self.change(change, now) { return false; }
                self.record(now, format!("Cambiaste el encargo: «{words}»"));
                self.grant.later.push(Said { ms: now, words: words.clone() });
                true
            }
            Command::Closed { mission } => {
                let Some(at) = self.of_mission(mission) else { return false };
                self.closed_by_the_user(at, now);
                true
            }
        }
    }

    /// Asks what to do about the agent at `at`, whose terminal the user closed. What the chat says of it.
    pub fn closed_by_the_user(&mut self, at: usize, now: u64) -> String {
        let (text, options) = says::closed_by_the_user(&self.steps[at]);
        let step = &mut self.steps[at];
        step.note = "cerraste su terminal".to_owned();
        if let Some(run) = step.runs.last_mut() { run.closed = true; }
        step.ask(Asks::Trouble, text.clone(), options, now);
        let title = step.title.clone();
        self.record(now, format!("{title}: cerraste su terminal"));
        text
    }

    /// Changes what is left to do. What was already done for the old wish is done again only where it has to be.
    fn change(&mut self, change: &Change, now: u64) -> bool {
        match change {
            Change::Land(land) => {
                if self.grant.land == *land { return false; }
                (self.grant.land, self.grant.strays) = (land.clone(), false);
                let at = self.steps.iter().position(|step| matches!(step.work, Work::Land { .. }));
                // One that already moved a branch is not undone: the new one is moved too.
                match (at.filter(|&at| self.steps[at].state != State::Done), land) {
                    (Some(at), Land::Into(branch)) => { self.steps[at].title = landing(branch); self.steps[at].reopen(); }
                    (Some(at), _) => self.steps[at].drop_it(APART),
                    (None, Land::Into(branch)) => {
                        let id = format!("{LAND}-{}", self.steps.len());
                        let last = self.steps.iter().rev().find(|step| matches!(step.work, Work::Fetch { .. } | Work::Check { .. })).map(|step| step.id.clone());
                        self.steps.push(Step::new(&id, &landing(branch), last.into_iter().collect(), Work::Land { aim: None }));
                    }
                    (None, _) => return false,
                }
            }
            Change::Place(place) => {
                if self.grant.place == Some(*place) { return false; }
                let build = self.grant.build;
                self.grant.place = Some(*place);
                self.check_again(build);
            }
            Change::Build(build) => {
                if self.grant.build == *build { return false; }
                self.grant.build = *build;
                self.check_again(*build);
            }
            Change::Hold(hold, wait) => {
                if self.grant.holds.contains(hold) == *wait { return false; }
                self.grant.holds.retain(|other| other != hold);
                if *wait { self.grant.holds.push(*hold); }
                let asked = (0..self.steps.len()).find(|&at| self.asks(at) == Some(Asks::GoAhead) && self.steps[at].holds() == Some(*hold));
                if let Some(at) = asked { self.try_again(at, "", now); }
            }
            Change::Add(hire) => {
                let agents = self.steps.iter().filter(|step| matches!(step.work, Work::Agent { .. })).count();
                let join = self.steps.iter().position(|step| matches!(step.work, Work::Join(_)));
                let (Some(join), true) = (join, agents < MOST_AGENTS) else { return false };
                let id = format!("agent-{}", agents + 1);
                let work = Work::Agent { task: hire.task.clone(), wish: hire.wish.clone(), tip: None };
                self.steps[join].after.push(id.clone());
                self.steps[join].title = joining(agents + 1);
                self.steps.insert(join, Step::new(&id, &hire.title, Vec::new(), work));
                self.join_again();
            }
            Change::Tell { step, text } => {
                let Some(at) = self.at(step).filter(|&at| !self.steps[at].state.is_over()) else { return false };
                self.steps[at].advice = Some(Said { ms: now, words: text.trim().to_owned() });
            }
            Change::Without { step } => {
                let Some(at) = self.at(step).filter(|&at| !self.steps[at].state.is_over()) else { return false };
                self.without(at, now);
            }
        }
        true
    }

    /// What was joined has to take something more in, so what was checked was something else.
    fn join_again(&mut self) {
        self.forget_checks();
        let place = self.grant.place;
        for step in self.steps.iter_mut().filter(|step| !matches!(step.work, Work::Agent { .. }) && step.state != State::Pending) { step.over_again(place); }
    }

    /// The checks are another ones from now on. Nothing of what was joined changes.
    fn check_again(&mut self, build: bool) {
        self.forget_checks();
        let place = self.grant.place;
        let Some(at) = self.steps.iter().position(|step| matches!(step.work, Work::Check { .. })) else { return };
        self.steps[at].title = checking(place, build);
        for step in &mut self.steps[at..] { step.over_again(place); }
        match (self.steps.iter().position(|step| matches!(step.work, Work::Fetch { .. })), place == Some(Place::Cloud) && build) {
            (None, true) => self.fetch_after(at),
            (Some(fetch), false) => self.steps[fetch].drop_it("no hace falta"),
            _ => {}
        }
    }

    /// Nobody waits any more for the checks that were started.
    fn forget_checks(&mut self) {
        for step in &mut self.steps {
            if let Work::Check { job, report: None, .. } = &mut step.work { self.drops.extend(job.take()); }
        }
    }

    fn asks(&self, at: usize) -> Option<Asks> {
        let step = &self.steps[at];
        step.question.as_ref().filter(|_| step.state == State::Asking).map(|asked| asked.asks)
    }

    /// As if nothing had failed yet, with what the user adds.
    fn try_again(&mut self, at: usize, advice: &str, now: u64) {
        let step = &mut self.steps[at];
        // What they say of a check that never ends is for somebody who can look at it: the check alone would be cut again.
        if let Some(slow) = step.troubles.iter().find(|trouble| trouble.problem == Problem::Slow && !advice.trim().is_empty()) {
            step.todo = Some(Errand::Fix { check: slow.about.clone(), output: slow.said.clone(), slow: true });
        }
        step.troubles.clear();
        step.note.clear();
        (step.question, step.not_before_ms) = (None, 0);
        if !advice.trim().is_empty() { step.advice = Some(Said { ms: now, words: advice.trim().to_owned() }); }
        // The terminal they closed is an old story now: from here on, one that is not there is one to open again.
        if let Some(run) = step.runs.last_mut().filter(|run| run.closed) { (run.closed, run.since_ms) = (false, now.saturating_sub(1)); }
        step.state = if step.runs.is_empty() { State::Pending } else { State::Working };
    }

    fn answer(&mut self, at: usize, asks: Asks, reply: &Reply, now: u64) -> bool {
        match (asks, reply) {
            (Asks::Target, Reply::Branch(branch)) => {
                self.grant.land = Land::Into(branch.clone());
                self.steps[at].title = landing(branch);
                self.try_again(at, "", now);
            }
            (Asks::Target, Reply::Apart | Reply::Without) => { self.grant.land = Land::Apart; self.steps[at].drop_it(APART); }
            // The same place again is one more try there.
            (Asks::Place, Reply::Place(place)) => { self.change(&Change::Place(*place), now); self.try_again(at, "", now); }
            (Asks::Place, Reply::Apart | Reply::Without) => self.stay_apart(),
            (Asks::Unchecked, Reply::Unchecked) => { self.grant.unchecked = true; self.steps[at].drop_it("sin comprobaciones"); }
            (Asks::Unchecked, Reply::Apart | Reply::Without) => self.stay_apart(),
            (Asks::Strays, Reply::Along) => { self.grant.strays = true; self.try_again(at, "", now); }
            (Asks::Strays, Reply::Branch(branch)) => {
                if !self.change(&Change::Land(Land::Into(branch.clone())), now) { return false; }
                self.try_again(at, "", now);
            }
            (Asks::Strays, Reply::Apart | Reply::Without) => {
                self.change(&Change::Land(Land::Apart), now);
                if !self.steps[at].state.is_over() { self.try_again(at, "", now); }
            }
            (Asks::GoAhead, Reply::GoAhead) => {
                let Some(hold) = self.steps[at].holds() else { return false };
                return self.change(&Change::Hold(hold, false), now);
            }
            (Asks::GoAhead, Reply::Apart | Reply::Without) => self.stay_apart(),
            (Asks::Agent, Reply::Tell(text)) => {
                let step = &mut self.steps[at];
                (step.question, step.advice, step.state) = (None, Some(Said { ms: now, words: text.trim().to_owned() }), State::Working);
            }
            (Asks::Agent, Reply::Without) => self.without(at, now),
            (Asks::Trouble | Asks::Unchecked, Reply::Again(advice)) => self.try_again(at, advice, now),
            (Asks::Trouble, Reply::Without | Reply::Apart) => self.without(at, now),
            _ => return false,
        }
        true
    }

    /// The step is left out, with what cannot be without it.
    fn without(&mut self, at: usize, now: u64) {
        let tried = |step: &Step, problem| step.troubles.iter().rev().find(|t| t.problem == problem && t.tries >= TRIES).map(|t| t.about.clone());
        let clash = tried(&self.steps[at], Problem::Conflict);
        let short = tried(&self.steps[at], Problem::Short).is_some();
        match (&mut self.steps[at].work, clash) {
            // It did something, and the user takes it as it is.
            (Work::Agent { tip: Some(_), .. }, _) if short => self.steps[at].done("lo aceptaste como está"),
            (Work::Agent { .. } | Work::Fetch { .. } | Work::Land { .. }, _) => self.steps[at].drop_it("lo dejé fuera"),
            // One branch clashes: the others still go together. Without the target itself they have nowhere to go.
            (Work::Join(merging), Some(branch)) => {
                if merging.fresh.as_ref().is_some_and(|tip| tip.branch == branch) {
                    merging.fresh = None;
                    self.grant.land = Land::Apart;
                    for step in &mut self.steps { if matches!(step.work, Work::Land { .. }) { step.drop_it(APART); } }
                } else {
                    merging.left_out.push(branch);
                }
                self.steps[at].todo = None;
                self.try_again(at, "", now);
            }
            (Work::Join(_) | Work::Check { .. }, _) => self.stay_apart(),
        }
    }

    /// What was not checked goes nowhere: it stays in the order's own branch.
    fn stay_apart(&mut self) {
        self.grant.land = Land::Apart;
        for step in self.steps.iter_mut().filter(|step| !step.state.is_over()) {
            match step.work {
                Work::Agent { .. } => {}
                Work::Join(_) | Work::Check { .. } => step.drop_it("sin comprobar"),
                Work::Fetch { .. } | Work::Land { .. } => step.drop_it(APART),
            }
        }
    }

    /// Asks from the start for what the words leave out, so that the answer can come while the agents work. `not_there`: why it
    /// cannot be checked where they said, and whether it can in the other place.
    pub fn ask_missing(&mut self, branches: &[String], not_there: Option<(&str, bool)>, now: u64) {
        for step in &mut self.steps {
            let (asks, (text, options)) = match (&step.work, self.grant.place, not_there) {
                (Work::Land { .. }, ..) if self.grant.land == Land::Unsaid => (Asks::Target, says::which_branch(branches)),
                (Work::Check { .. }, None, _) => (Asks::Place, says::which_place()),
                (Work::Check { .. }, Some(place), Some((why, other))) => (Asks::Place, says::check_it_elsewhere(place, why, other)),
                _ => continue,
            };
            step.ask(asks, text, options, now);
        }
    }

    fn fetch_after(&mut self, at: usize) {
        let check = self.steps[at].id.clone();
        for step in &mut self.steps { if matches!(step.work, Work::Land { .. }) { step.after = vec![FETCH.to_owned()]; } }
        self.steps.insert(at + 1, Step::new(FETCH, FETCHING, vec![check], Work::Fetch { files: Vec::new() }));
    }
}

const JOIN: &str = "join";
const CHECK: &str = "check";
const FETCH: &str = "fetch";
const LAND: &str = "land";
const FETCHING: &str = "Traer el programa a este PC";
const APART: &str = "se queda en su rama";

fn landing(branch: &str) -> String { format!("Dejarlo en {branch}") }

fn checking(place: Option<Place>, build: bool) -> String {
    match (place, build) {
        (Some(place), true) => format!("Compilar y probar {}", place.said()),
        (Some(place), false) => format!("Pasar las pruebas {}", place.said()),
        (None, true) => "Compilar y probar".to_owned(),
        (None, false) => "Pasar las pruebas".to_owned(),
    }
}

/// An agent as the start of an order names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hire { pub title: String, pub task: String, pub after: Vec<usize>, pub wish: Wish }

fn joining(agents: usize) -> String { if agents > 1 { format!("Juntar las {agents} ramas") } else { "Ponerlo al día con el resto".to_owned() } }

/// The steps of an order: its agents, their branches together, the checks, and where it ends.
pub fn steps(agents: Vec<Hire>, grant: &Grant) -> Vec<Step> {
    let id = |at: usize| format!("agent-{}", at + 1);
    let many = agents.len();
    let mut steps: Vec<Step> = agents.into_iter().enumerate().map(|(at, hire)| {
        let after = hire.after.iter().filter(|&&before| before < at).map(|&before| id(before)).collect();
        Step::new(&id(at), &hire.title, after, Work::Agent { task: hire.task, wish: hire.wish, tip: None })
    }).collect();
    steps.push(Step::new(JOIN, &joining(many), (0..many).map(id).collect(), Work::Join(Merging::default())));
    steps.push(Step::new(CHECK, &checking(grant.place, grant.build), vec![JOIN.to_owned()], Work::Check { job: None, report: None, count: 0, did: Vec::new() }));
    let mut last = CHECK;
    if grant.build && grant.place == Some(Place::Cloud) {
        steps.push(Step::new(FETCH, FETCHING, vec![last.to_owned()], Work::Fetch { files: Vec::new() }));
        last = FETCH;
    }
    let title = match &grant.land { Land::Into(branch) => landing(branch), Land::Unsaid => "Dejarlo en la rama que digas".to_owned(), Land::Apart => return steps };
    steps.push(Step::new(LAND, &title, vec![last.to_owned()], Work::Land { aim: None }));
    steps
}
