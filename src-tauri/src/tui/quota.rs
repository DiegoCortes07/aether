//! Quota panel (T17a, T19b, T20f; S23, S26, S27, S13): the remaining quota of each provider in its own bordered box, one battery
//! per window, and what is left in DeepSeek as an amount (`Quota::with_balance`; read by `tui/balance.rs`).
//!
//! The semantics, over the quota agents Claude, Codex and Antigravity (OpenCode and DeepSeek are not quota agents):
//! - the used share is clamped to 0–100 and the text says what is left, `100 − round(used)` («N% restante»). The bar
//!   fills with that same share, what is LEFT (tui-constelacion S4), never with what is used, which would read as a
//!   full red bar beside «3% restante»;
//! - a window whose reset time has passed reads «reiniciado» with a full bar: nothing of it is used;
//! - a future reset is shown in local time (`HH:MM`, with `DD/MM` when it falls on a different local day);
//! - a provider without windows reads «sin lectura»; Claude adds why in fixed words (`claude_copy`, the OAuth hint first
//!   while waiting). A window without a finite percent reads «sin lectura» too. Never a bar without a number (S13);
//! - Antigravity's reading is passive (the `agy` status line, only while a session is open), so it says how old it is
//!   («hace 3m», «ahora») and, past `QUOTA_FRESH_MS`, «obsoleta · 2h 05m»; without a reading it says why in fixed
//!   words too (`agy_copy`, from the observer's status).
//!
//! The look is S26's. The bar is drawn with eighth blocks (`▏▎▍▌▋▊▉█`) over a track, so a 10-cell bar has 80 steps. Its
//! hue follows what is LEFT: quiet (`theme::CALM`, the percent in plain text) above 30 %, amber from 30 % down to 10 %,
//! ruby below 10 % (70/90 % used, except that exactly 10 % left is still amber), and it deepens towards
//! the start of the bar. The percent is right-aligned in its column and the reset time sits flush with the panel's
//! right edge. Only a window that runs low takes a state colour (S1). The providers with no reading and nothing to
//! add share one quiet row, their names at the left and «sin lectura» at the right edge; one that says why (Claude)
//! keeps its own block.
//!
//! The model (`Quota`) is plain data, width independent and compared by the tick to decide whether to redraw; `Quota::lines`
//! fits it to a panel. Every battery is exactly one row and all of them share one set of columns (`Columns`), so labels,
//! bars, percents and reset times line up across providers. When the full words do not leave a bar of `BAR_GOOD` cells,
//! the reset time shortens to `↻ <time>`, then «restante» goes, then the reset time; below `BAR_MIN` cells the bar goes
//! too and, as a last resort, the text is cut with «…». A panel too short for the full layout (header, one row per
//! window) falls back to one row per provider with all its windows side by side.
//!
//! The same corner of the screen can show the person's machines instead (`fleet`, F8): the panel then keeps its
//! readings and draws `Quota::machines`.
use super::theme;
use crate::assistant::registry;
use crate::deepseek_balance::Report;
use crate::persistence::ApiSpend;
use crate::model::Agent;
use crate::notify::QUOTA_FRESH_MS;
use crate::usage::{AgyUsageState, AgyUsageStatus, ClaudeUsageState, ClaudeUsageStatus, OauthState, PlanUsage, UsageWindow};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;
pub(super) mod fleet;
pub(super) mod shown;

pub(super) const TITLE: &str = "Cuotas";
/// The panel id and name of the OpenCode Go subscription (`with_opencode_go`).
pub(super) const OPENCODE_GO: &str = "opencode-go";
pub(super) const OPENCODE_GO_NAME: &str = "OpenCode Go";

const SIN_LECTURA: &str = "sin lectura";
/// The agent key of the one provider that reports money instead of windows.
const DEEPSEEK: &str = "deepseek";
/// The agent key of the one provider whose reading is passive and carries its age.
const AGY: &str = "agy";
const STALE: &str = "obsoleta";
/// Cells of a window label in the rail's column; a longer one gets its own cells up to `RAIL_LABEL_MAX`.
const RAIL_LABEL: usize = 3;
const RAIL_LABEL_MAX: usize = 7;
/// Cells of a battery bar: as many as fit up to `BAR_MAX`; from `BAR_GOOD` the full words are kept beside it, and under
/// `BAR_MIN` no bar is drawn.
const BAR_MAX: usize = 16;
const BAR_GOOD: usize = 8;
const BAR_MIN: usize = 4;
/// Bars of the compact row (one row per provider).
const COMPACT_BAR_MAX: usize = 10;
const COMPACT_BAR_MIN: usize = 3;
/// The partial cell of a bar, by eighths filled (1–7).
const EIGHTHS: [&str; 7] = ["▏", "▎", "▍", "▌", "▋", "▊", "▉"];
/// Widest window label drawn; a longer one is cut with «…».
const LABEL_MAX: usize = 8;
const ELLIPSIS: &str = "…";

/// What the panel shows, before fitting to a size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Quota {
    pub(super) entries: Vec<Entry>,
    /// The machines of the person, while the corner shows them instead of the quotas (`fleet`).
    pub(super) machines: Option<fleet::Fleet>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    /// The agent key of `theme::identity`.
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) plan: Option<String>,
    /// How old the reading is, for a provider that is not polled (Antigravity).
    pub(super) age: Option<Age>,
    pub(super) body: Body,
}

/// How long ago a passive reading was taken, in whole minutes, and whether that is too long to act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Age {
    /// `None` under a minute.
    span: Option<String>,
    stale: bool,
}

impl Age {
    fn of(read_ms: u64, now_ms: u64) -> Self {
        let age = now_ms.saturating_sub(read_ms);
        let minutes = age / 60_000;
        Self { span: (minutes > 0).then(|| fmt_in(minutes * 60_000)), stale: age > QUOTA_FRESH_MS }
    }

    /// «ahora», «hace 3m», or «obsoleta · 2h 05m» once it is stale.
    fn text(&self) -> String {
        match (&self.span, self.stale) {
            (Some(span), true) => format!("{STALE} · {span}"),
            (Some(span), false) => format!("hace {span}"),
            (None, _) => "ahora".to_string(),
        }
    }

    fn span(&self) -> Span<'static> {
        Span::styled(self.text(), Style::new().fg(theme::MUTED))
    }

    /// The one word the short forms have room for, only when the reading is stale.
    fn mark(&self) -> Option<Span<'static>> {
        self.stale.then(|| Span::styled(format!(" {STALE}"), Style::new().fg(theme::MUTED)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Body {
    Windows(Vec<Battery>),
    /// No windows: «sin lectura», with the reason when there is one (Claude, and Antigravity through `Quota::with_agy`).
    Missing { reason: Option<String> },
    /// Money spent through a direct API key, today and this month: two numbers and never a bar.
    Spend(Spend),
    /// Money left, not a share of a window (DeepSeek): a number and never a bar.
    Balance(Balance),
}

/// What is left in a prepaid account, in fixed words (`money`, `why`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Balance {
    /// The amount as `money` writes it: `$12.34`, `$0.0042`, `85.20 CNY`.
    Left(String),
    /// The account says it has nothing available: «sin saldo».
    Empty,
    /// It could not be read: one of the fixed reasons of `why`, never the raw reason word.
    Unreadable(&'static str),
}

const BALANCE_LABEL: &str = "Saldo";
const NO_BALANCE: &str = "sin saldo";

impl Balance {
    /// `None` when there is nothing to show: no key is stored, which is not a state of the account.
    fn of(report: &Report) -> Option<Self> {
        match report {
            Report::NoKey => None,
            Report::Error { reason } => Some(Balance::Unreadable(why(reason))),
            Report::Ok { available, currency, total, .. } => {
                // A valid balance: a finite amount and a currency code of capital letters.
                let valid = total.is_finite() && (1..=8).contains(&currency.len()) && currency.bytes().all(|b| b.is_ascii_uppercase());
                Some(match (valid, available) {
                    (false, _) => Balance::Unreadable(why("unexpected")),
                    (true, false) => Balance::Empty,
                    (true, true) => Balance::Left(money(*total, currency)),
                })
            }
        }
    }

    fn text(&self) -> &str {
        match self {
            Balance::Left(amount) => amount,
            Balance::Empty => NO_BALANCE,
            Balance::Unreadable(why) => why,
        }
    }

    /// Plain text for money left (it is a number, not a state), ruby for none, amber for a reading that failed.
    fn style(&self) -> Style {
        let accent = match self {
            Balance::Left(_) => theme::TEXT,
            Balance::Empty => theme::RUBY,
            Balance::Unreadable(_) => theme::AMBER,
        };
        Style::new().fg(accent).add_modifier(Modifier::BOLD)
    }

    /// `Saldo $12.34`, the label held to `label` cells.
    fn spans(&self, label: usize) -> Vec<Span<'static>> {
        vec![Span::styled(pad(BALANCE_LABEL, label), Style::new().fg(theme::NEUTRAL)), Span::raw(" "), Span::styled(self.text().to_owned(), self.style())]
    }
}

/// Why a balance could not be read, in fixed words; any other reason is «respuesta inesperada».
fn why(reason: &str) -> &'static str {
    match reason {
        "unauthorized" => "clave rechazada",
        "network" => "sin conexión",
        "rate_limited" => "demasiadas consultas",
        "store" => "credenciales no disponibles",
        _ => "respuesta inesperada",
    }
}

/// Why OpenCode Go has no reading, in fixed words; any other reason is «respuesta inesperada».
fn go_why(reason: &str) -> &'static str {
    match reason {
        "no_subscription" => "la clave no tiene OpenCode Go",
        other => why(other),
    }
}

/// An amount as text: dollars with two decimals (four under a cent), any other currency after its amount.
fn money(total: f64, currency: &str) -> String {
    match currency {
        "USD" if total == 0.0 || total >= 0.01 => format!("${total:.2}"),
        "USD" => format!("${total:.4}"),
        _ => format!("{total:.2} {currency}"),
    }
}

/// What a direct API key was charged through AETHER (odd/tasks/chat-envelope-direct-apis-spend-prompt.md S3). Neither
/// Anthropic nor OpenAI lets a standard key read its balance, so this is money SPENT, estimated from the tokens each
/// call reported and the list prices (`assistant::pricing`): «≈», and never the word «saldo».
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Spend {
    today: String,
    month: String,
    /// Calls of the month without a listed price: said beside the sums, never counted as free.
    unpriced: u64,
}

const SPEND_LABEL: &str = "Gasto";

impl Spend {
    fn of(spend: &ApiSpend) -> Self {
        let dollars = |micro_usd: u64| money(micro_usd as f64 / 1e6, "USD");
        Self { today: dollars(spend.today_micro_usd), month: dollars(spend.month_micro_usd), unpriced: spend.month_unpriced }
    }

    /// `hoy ≈$0.12 · mes ≈$3.40`, and how many calls have no price when any does.
    fn text(&self) -> String {
        self.sums(true).iter().map(|s| s.content.as_ref()).collect()
    }

    /// The two sums, the words quiet and the amounts plain bold text: `hoy ≈$0.12 · mes ≈$3.40` with `words`, and
    /// `≈$0.12 / ≈$3.40` (today's, then the month's) where a row has no room for them.
    fn sums(&self, words: bool) -> Vec<Span<'static>> {
        let muted = Style::new().fg(theme::MUTED);
        let amount = |sum: &str| Span::styled(format!("≈{sum}"), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD));
        if !words {
            return vec![amount(&self.today), Span::styled(" / ", muted), amount(&self.month)];
        }
        let mut spans = vec![Span::styled("hoy ", muted), amount(&self.today), Span::styled(" · mes ", muted), amount(&self.month)];
        if self.unpriced > 0 {
            spans.push(Span::styled(format!(" · {} sin precio", self.unpriced), Style::new().fg(theme::AMBER)));
        }
        spans
    }

    /// `Gasto hoy ≈$0.12 · mes ≈$3.40`, the label held to `label` cells.
    fn spans(&self, label: usize) -> Vec<Span<'static>> {
        let mut spans = vec![Span::styled(pad(SPEND_LABEL, label), Style::new().fg(theme::NEUTRAL)), Span::raw(" ")];
        spans.extend(self.sums(true));
        spans
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Battery {
    pub(super) label: String,
    reading: Reading,
    /// How much of the window is still ahead, in hundredths; `None` when the provider did not say how long it lasts.
    ahead: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Reading {
    /// `used` is the clamped, rounded percent; `level` comes from the unrounded value; `reset` is the
    /// local clock of a future provider-reported reset.
    Used { used: u8, level: Level, reset: Option<ResetClock> },
    Expired,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    Ok,
    Mid,
    High,
}

impl Quota {
    /// Every provider without a reading: what the panel shows with no observer connection.
    pub(super) fn empty() -> Self {
        quota_model(&[], None, 0).without(&shown::hidden())
    }

    /// One plain summary per provider, the shape the session tests read.
    #[cfg(test)]
    pub(super) fn segments(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|e| match &e.body {
                Body::Windows(b) => format!("{} {}", e.name, b.iter().map(|b| format!("{} {}", b.label, b.text(true))).collect::<Vec<_>>().join(" · ")),
                Body::Missing { reason: Some(r) } => format!("{} {SIN_LECTURA} ({r})", e.name),
                Body::Missing { reason: None } => format!("{} {SIN_LECTURA}", e.name),
                Body::Balance(b) => format!("{} {BALANCE_LABEL} {}", e.name, b.text()),
                Body::Spend(s) => format!("{} {SPEND_LABEL} {}", e.name, s.text()),
            })
            .collect()
    }

    /// The same panel with what is left in DeepSeek as its last provider (T20f, S27), replacing an earlier reading.
    /// DeepSeek is listed only while there is something to say: an amount, «sin saldo» or why the
    /// reading failed. With no key stored, or before the first reading, it is absent, never an invented number (S13).
    pub(super) fn with_balance(mut self, report: Option<&Report>) -> Self {
        self.entries.retain(|e| e.id != DEEPSEEK);
        if let Some(balance) = report.and_then(Balance::of) {
            self.entries.push(Entry { id: DEEPSEEK, name: "DeepSeek", plan: None, age: None, body: Body::Balance(balance) });
        }
        self
    }

    /// The same panel with what each direct API key spent today and this month (S3), replacing an earlier reading. A
    /// key that was never charged through AETHER has no row; the rows come after everything else, Anthropic first.
    pub(super) fn with_spend(mut self, spend: &[ApiSpend]) -> Self {
        self.entries.retain(|e| !matches!(e.body, Body::Spend(_)));
        for engine in registry::ENGINES.iter().filter(|e| crate::assistant::pricing::is_priced(e.id)) {
            let (id, name) = (engine.id, engine.label);
            if let Some(spent) = spend.iter().find(|s| s.provider == id) {
                self.entries.push(Entry { id, name, plan: None, age: None, body: Body::Spend(Spend::of(spent)) });
            }
        }
        self
    }

    /// The same panel with why Antigravity has no reading, as the observer's status says it. A reading is never
    /// replaced by a reason; a status without one to give (none yet, or a reading on its way) leaves the quiet row.
    pub(super) fn with_agy(mut self, status: Option<AgyUsageStatus>) -> Self {
        if let Some(Body::Missing { reason }) = self.entries.iter_mut().find(|e| e.id == AGY).map(|e| &mut e.body) {
            *reason = status.and_then(agy_copy);
        }
        self
    }

    /// The same panel with the OpenCode Go subscription after the other subscriptions, replacing an earlier reading.
    /// Its windows are exactly what OpenCode's usage endpoint answered (`opencode_go_usage`): the five-hour window, the
    /// week and the month, each with its reset time. Without a key, or when the reading failed, it says why in fixed
    /// words and draws no bar; before the first reading it is the quiet «sin lectura». Never an invented number (S13).
    pub(super) fn with_opencode_go(mut self, report: Option<&crate::opencode_go_usage::Report>, now_ms: u64) -> Self {
        use crate::opencode_go_usage::Report as Go;
        self.entries.retain(|e| e.id != OPENCODE_GO);
        let body = match report {
            None => Body::Missing { reason: None },
            Some(Go::NoKey) => Body::Missing { reason: Some("sin clave: /key opencode-go".into()) },
            Some(Go::Error { reason }) => Body::Missing { reason: Some(go_why(reason).into()) },
            Some(Go::Ok { windows, .. }) if windows.is_empty() => Body::Missing { reason: None },
            Some(Go::Ok { windows, .. }) => Body::Windows(windows.iter().map(|w| Battery::new(w, now_ms)).collect()),
        };
        // After the last subscription (Claude, Codex, Antigravity), before any money row.
        let at = self.entries.iter().rposition(|e| ["claude", "codex", AGY].contains(&e.id)).map_or(0, |i| i + 1);
        self.entries.insert(at, Entry { id: OPENCODE_GO, name: OPENCODE_GO_NAME, plan: None, age: None, body });
        self
    }

    /// The same panel without the quotas the user took off the board (`/cuotas quitar`, `shown`).
    pub(super) fn without(mut self, hidden: &[String]) -> Self {
        self.entries.retain(|e| !hidden.iter().any(|id| id == e.id));
        self
    }

    /// The same panel with the machines in the place of the quotas, when that is what the person chose to see (`fleet`).
    /// The readings stay: the quotas that run low are said elsewhere too.
    pub(super) fn with_machines(mut self, machines: Option<fleet::Fleet>) -> Self {
        self.machines = machines;
        self
    }

    /// What the panel is called while it shows this.
    pub(super) fn title(&self) -> &'static str {
        if self.machines.is_some() { fleet::TITLE } else { TITLE }
    }

    fn batteries(&self) -> impl Iterator<Item = &Battery> {
        self.entries.iter().flat_map(|e| match &e.body {
            Body::Windows(batteries) => batteries.as_slice(),
            Body::Missing { .. } | Body::Balance(_) | Body::Spend(_) => &[],
        })
    }

    /// The columns every battery row shares at `width` cells: the widest label (held to `LABEL_MAX`), then the richest
    /// wording that still leaves a bar, first asking for a bar of `BAR_GOOD` cells and then for one of `BAR_MIN`.
    pub(super) fn columns(&self, width: usize) -> Columns {
        let label = self.batteries().map(|b| cells(&b.label)).max().unwrap_or(0).min(LABEL_MAX);
        let ladder = [(true, Reset::Words), (true, Reset::Short), (false, Reset::Short), (true, Reset::Hidden), (false, Reset::Hidden)];
        for least in [BAR_GOOD, BAR_MIN] {
            for (words, reset) in ladder {
                let columns = Columns { label, bar: 0, text: 0, words, reset };
                let (text, reset_width) = columns.widths(self.batteries());
                // The label, the gaps around the bar, the text and, when any battery has one, the reset column.
                let fixed = label + 1 + 1 + text + if reset_width > 0 { 2 + reset_width } else { 0 };
                if let Some(bar) = width.checked_sub(fixed).filter(|room| *room >= least) {
                    return Columns { bar: bar.min(BAR_MAX), text, ..columns };
                }
            }
        }
        Columns { label, bar: 0, text: 0, words: true, reset: Reset::Hidden }
    }

    /// The panel rows for an inner `width`×`height`. Full layout (a header and one row per window, blank rows between
    /// providers when they fit) when it fits `height`, otherwise one compact row per provider (three rows).
    pub(super) fn lines(&self, width: usize, height: usize) -> Vec<Line<'static>> {
        if let Some(machines) = &self.machines { return machines.column(width, height); }
        let columns = self.columns(width.saturating_sub(1));
        // The providers with nothing to say share the last row; the others keep their block, in the panel's order.
        let (quiet, loud): (Vec<&Entry>, Vec<&Entry>) = self.entries.iter().partition(|e| e.body == Body::Missing { reason: None });
        let mut quiet = (!quiet.is_empty()).then(|| quiet_row(&quiet.iter().map(|e| e.name).collect::<Vec<_>>(), width));
        let spend = |e: &Entry| matches!(e.body, Body::Spend(_));
        let money = |e: &Entry| matches!(e.body, Body::Spend(_) | Body::Balance(_));
        let has_spend = loud.iter().any(|e| spend(e));
        // Every provider in full; where the spend rows make that too tall, they take one row each, and then DeepSeek's
        // balance does too, so the windows keep the layout they had before those rows existed. Without spend rows
        // only the first of these is tried, as it always was.
        let one_row: [&dyn Fn(&Entry) -> bool; 3] = [&|_| false, &spend, &money];
        for one_row in one_row.into_iter().take(if has_spend { 3 } else { 1 }) {
            let mut blocks: Vec<Vec<Line<'static>>> = loud.iter().map(|e| if one_row(e) { vec![e.compact(width)] } else { e.full(width, columns) }).collect();
            blocks.extend(quiet.clone().map(|row| vec![row]));
            let rows: usize = blocks.iter().map(Vec::len).sum();
            let gaps = blocks.len().saturating_sub(1);
            if rows + gaps <= height || rows <= height {
                let blank = rows + gaps <= height;
                let mut out = Vec::new();
                for (i, block) in blocks.into_iter().enumerate() {
                    if i > 0 && blank {
                        out.push(Line::raw(""));
                    }
                    out.extend(block);
                }
                return out;
            }
        }
        // One row per provider, then the shared «sin lectura» row. With money listed there are more rows than the band
        // was sized for. A band too short for all of them first puts every money reading on one shared row (nothing
        // is lost); then the «sin lectura» row gives way, then a provider that only says why it has none, from the
        // last one. Without money rows every row is kept, as it always was.
        let mut rows = loud;
        let listed_balance = rows.iter().any(|e| money(e));
        let mut shared = None;
        let readings: Vec<&Entry> = rows.iter().copied().filter(|e| money(e)).collect();
        // A single reading keeps its own row, with its name: there is nothing to share it with.
        if has_spend && readings.len() > 1 && rows.len() + usize::from(quiet.is_some()) > height.max(1) {
            rows.retain(|e| !money(e));
            shared = Some(money_row(&readings, width));
        }
        let taken = usize::from(shared.is_some());
        if listed_balance && rows.len() + taken + usize::from(quiet.is_some()) > height.max(1) {
            quiet = None;
        }
        while listed_balance && rows.len() + taken > height.max(1) {
            match rows.iter().rposition(|e| matches!(e.body, Body::Missing { .. })) {
                Some(at) => drop(rows.remove(at)),
                None => break,
            }
        }
        rows.into_iter().map(|e| e.compact(width)).chain(shared).chain(quiet).collect()
    }
}

/// Every money reading on one row, each under its brand's mark: `◈ $5.00  ✻ hoy ≈$0.12 · mes ≈$3.40  ⬡ hoy …`. Where
/// the words do not fit, the spend keeps its two amounts (`≈$0.12 / ≈$3.40`, today's then the month's).
fn money_row(readings: &[&Entry], width: usize) -> Line<'static> {
    let row = |words: bool| {
        let mut spans: Vec<Span<'static>> = Vec::new();
        for entry in readings {
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
            }
            spans.extend([entry.mark(), Span::raw(" ")]);
            match &entry.body {
                Body::Spend(spend) => spans.extend(spend.sums(words)),
                Body::Balance(balance) => spans.push(Span::styled(balance.text().to_owned(), balance.style())),
                Body::Windows(_) | Body::Missing { .. } => {}
            }
        }
        spans
    };
    let wide = row(true);
    if Line::from(wide.clone()).width() <= width {
        return Line::from(wide);
    }
    clip_line(row(false), width)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResetClock {
    time: String,
    later_day: bool,
}

impl ResetClock {
    fn new(at: u64, now: u64) -> Option<Self> {
        let (date, hour, minute) = local_clock(at)?;
        let (year, month, day) = date;
        if !(1..=9999).contains(&year) {
            return None;
        }
        let later_day = date != local_clock(now)?.0;
        let time = if later_day { format!("{day:02}/{month:02} {hour:02}:{minute:02}") } else { format!("{hour:02}:{minute:02}") };
        Some(Self { time, later_day })
    }
}

/// How the reset time of a battery is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reset {
    /// `reinicia a las 14:05` or `reinicia el 23/01 14:05`.
    Words,
    /// `↻ 14:05` or `↻ 23/01 14:05`; a date and its clock are always kept together.
    Short,
    /// `↻ 14:05` or `↻ 23/01`: a reset on another day says only which day, in the cells a clock takes.
    Day,
    Hidden,
}

/// The columns of a battery row: `label bar percent  reset`, the same for every battery of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Columns {
    pub(super) label: usize,
    /// Cells of the bar; 0 draws none.
    pub(super) bar: usize,
    /// Cells of the widest text: the percents are right-aligned in it.
    pub(super) text: usize,
    /// «N% restante» instead of «N%».
    pub(super) words: bool,
    pub(super) reset: Reset,
}

impl Columns {
    /// Cells of the widest text and of the widest reset time among `batteries`, as these columns write them.
    fn widths<'a>(&self, batteries: impl Iterator<Item = &'a Battery>) -> (usize, usize) {
        batteries.fold((0, 0), |(text, reset), b| (text.max(cells(&b.text(self.words))), reset.max(b.reset(self.reset).map_or(0, |r| cells(&r)))))
    }
}

/// The quota panel data for the given real data. `claude` of `None` reads as the initial status
/// (`ClaudeUsageStatus::default()`, waiting for the status line).
pub(super) fn quota_model(usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>, now_ms: u64) -> Quota {
    let default = ClaudeUsageStatus::default();
    let claude = claude.unwrap_or(&default);
    let entries = [(Agent::Claude, "claude", "Claude"), (Agent::Codex, "codex", "Codex"), (Agent::Agy, "agy", "Antigravity")]
        .into_iter()
        .map(|(agent, id, name)| {
            let found = usage.iter().find(|u| u.agent == agent).filter(|u| !u.windows.is_empty());
            match found {
                Some(u) => Entry {
                    id, name, plan: u.plan.clone().filter(|p| !p.trim().is_empty()),
                    age: (agent == Agent::Agy).then(|| Age::of(u.updated_ms, now_ms)),
                    body: Body::Windows(u.windows.iter().map(|w| Battery::new(w, now_ms)).collect()),
                },
                None => Entry { id, name, plan: None, age: None, body: Body::Missing { reason: (agent == Agent::Claude).then(|| claude_copy(claude)) } },
            }
        })
        .collect();
    Quota { entries, machines: None }
}

impl Battery {
    fn new(w: &UsageWindow, now_ms: u64) -> Self {
        let reading = if w.resets_at.is_some_and(|r| r <= now_ms) {
            Reading::Expired
        } else if !w.used_percent.is_finite() {
            Reading::Unreadable
        } else {
            let used = w.used_percent.clamp(0.0, 100.0);
            // What is left: under 10 % ruby, up to 30 % amber (S26); the unrounded value decides.
            let level = if used > 90.0 { Level::High } else if used >= 70.0 { Level::Mid } else { Level::Ok };
            let reset = w.resets_at.and_then(|at| ResetClock::new(at, now_ms));
            Reading::Used { used: js_round(used) as u8, level, reset }
        };
        let ahead = w.resets_at.zip(w.window_mins).filter(|(at, mins)| *at > now_ms && *mins > 0)
            .map(|(at, mins)| ((at - now_ms) as f64 / (mins as f64 * 60_000.0) * 100.0).min(100.0).round() as u8);
        Self { label: window_label(w), reading, ahead }
    }

    pub(super) fn level(&self) -> Level {
        match self.reading {
            Reading::Used { level, .. } => level,
            _ => Level::Ok,
        }
    }

    /// «N% restante» (`words`) or «N%», «reiniciado» or «sin lectura».
    fn text(&self, words: bool) -> String {
        match &self.reading {
            Reading::Used { used, .. } if words => format!("{}% restante", 100 - used),
            Reading::Used { used, .. } => format!("{}%", 100 - used),
            Reading::Expired => "reiniciado".to_string(),
            Reading::Unreadable => SIN_LECTURA.to_string(),
        }
    }

    /// The reset time as `form` writes it; `None` when the window has none ahead or the form hides it.
    fn reset(&self, form: Reset) -> Option<String> {
        let Reading::Used { reset: Some(clock), .. } = &self.reading else { return None };
        let time = &clock.time;
        match form {
            Reset::Words if clock.later_day => Some(format!("reinicia el {time}")),
            Reset::Words => Some(format!("reinicia a las {time}")),
            Reset::Short => Some(format!("↻ {time}")),
            Reset::Day => Some(format!("↻ {}", if clock.later_day { time.split(' ').next().unwrap_or(time.as_str()) } else { time.as_str() })),
            Reset::Hidden => None,
        }
    }

    /// Eighths of a `cells`-wide bar that are filled: the share that is left (anything left shows at least one, and a
    /// window that has reset is full); `None` when the window has no number to draw a bar from.
    fn filled(&self, cells: usize) -> Option<usize> {
        let left = match &self.reading {
            Reading::Used { used, .. } => 100 - usize::from(*used),
            Reading::Expired => 100,
            Reading::Unreadable => return None,
        };
        Some(((left * cells * 8 + 50) / 100).max(usize::from(left > 0)))
    }

    /// This battery as one row of at most `width` cells, laid out in the panel's `columns`. Without a bar column the
    /// text gives way: «restante» first, then it is cut with «…».
    pub(super) fn row(&self, columns: Columns, width: usize) -> Row {
        let label = pad(&clip(&self.label, columns.label), columns.label);
        let level = self.level();
        let bar = self.filled(columns.bar).filter(|_| columns.bar > 0).map(|eighths| (eighths, columns.bar));
        let room = width.saturating_sub(cells(&label) + 1 + bar.map_or(0, |(_, c)| c + 1));
        if room == 0 {
            return Row { label: clip(&label, width), bar: None, indent: 0, text: String::new(), reset: None, level, percent: false };
        }
        let text = [self.text(columns.words), self.text(false)].into_iter().find(|t| cells(t) <= room).unwrap_or_else(|| clip(&self.text(false), room));
        let percent = matches!(self.reading, Reading::Used { .. });
        // Percents end in the same column; the words («reiniciado», «sin lectura») start in it.
        let indent = if percent { columns.text.saturating_sub(cells(&text)).min(room - cells(&text)) } else { 0 };
        let left = width - room + indent + cells(&text);
        let reset = self.reset(columns.reset).filter(|r| left + 2 + cells(r) <= width).map(|r| (width - left - cells(&r), r));
        Row { label, bar, indent, text, reset, level, percent }
    }

    /// The compact unit `label bar NN% ↻ time`, with an optional reset and a `c`-cell bar.
    fn unit(&self, c: usize, reset: Option<&str>) -> Vec<Span<'static>> {
        let label = Style::new().fg(theme::NEUTRAL);
        let short = match &self.reading {
            Reading::Used { .. } => self.text(false),
            Reading::Expired => "—".to_string(),
            Reading::Unreadable => return vec![Span::styled(self.label.clone(), label), Span::styled(format!(" {SIN_LECTURA}"), Style::new().fg(theme::MUTED))],
        };
        let mut spans = vec![Span::styled(format!("{} ", self.label), label)];
        spans.extend(bar_spans(self.filled(c).unwrap_or(0), c, self.level()));
        spans.push(Span::styled(format!(" {short}"), level_style(self.level())));
        if let Some(reset) = reset {
            spans.push(reset_span(reset));
        }
        spans
    }
}

/// One battery row, fitted: `label bar text  reset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    label: String,
    /// Filled eighths and total cells of the bar.
    bar: Option<(usize, usize)>,
    /// Spaces before the text, so the percents of the panel end in one column.
    indent: usize,
    text: String,
    /// The reset time and the spaces that push it to the right edge.
    reset: Option<(usize, String)>,
    level: Level,
    /// The text is a percent: it wears the level's colour.
    percent: bool,
}

impl Row {
    /// The row without its alignment spaces, the bar between `▕` `▏` with `░` for the track:
    /// `5h ▕████▌░░░░░▏ 55% restante · reinicia a las 14:05`.
    #[cfg(test)]
    pub(super) fn plain(&self) -> String {
        let mut out = self.label.clone();
        if let Some((eighths, cells)) = self.bar {
            let (full, part) = (eighths / 8, eighths % 8);
            let tip = if part > 0 { EIGHTHS[part - 1] } else { "" };
            out.push_str(&format!(" ▕{}{tip}{}▏", "█".repeat(full), "░".repeat(cells - full - usize::from(part > 0))));
        }
        if !self.text.is_empty() {
            out.push(' ');
            out.push_str(&self.text);
        }
        if let Some((_, reset)) = &self.reset {
            out.push_str(&format!(" · {reset}"));
        }
        out
    }

    fn spans(&self) -> Vec<Span<'static>> {
        let muted = Style::new().fg(theme::MUTED);
        let mut spans = vec![Span::styled(self.label.clone(), Style::new().fg(theme::NEUTRAL))];
        if let Some((eighths, cells)) = self.bar {
            spans.push(Span::raw(" "));
            spans.extend(bar_spans(eighths, cells, self.level));
        }
        if !self.text.is_empty() {
            spans.push(Span::raw(" ".repeat(1 + self.indent)));
            match self.text.split_once(' ').filter(|_| self.percent) {
                Some((number, word)) => {
                    spans.push(Span::styled(number.to_owned(), level_style(self.level)));
                    spans.push(Span::styled(format!(" {word}"), muted));
                }
                None if self.percent => spans.push(Span::styled(self.text.clone(), level_style(self.level))),
                None => spans.push(Span::styled(self.text.clone(), muted)),
            }
        }
        if let Some((gap, reset)) = &self.reset {
            spans.push(Span::raw(" ".repeat(*gap)));
            spans.push(Span::styled(reset.clone(), muted));
        }
        spans
    }
}

impl Entry {
    /// The provider's badge: its icon and name in the brand colour and, when it has one, the plan in a neutral pill.
    fn title(&self) -> Vec<Span<'static>> {
        self.titled(self.name)
    }

    /// The identity this entry wears. A direct API key wears the brand of who it pays (Anthropic's is Claude's, OpenAI's
    /// is Codex's) here only: the engine itself keeps its own look everywhere else (`theme::identity`).
    fn brand(&self) -> theme::Identity {
        theme::identity(self.brand_key())
    }

    fn brand_key(&self) -> &'static str {
        registry::get(self.id).map_or(self.id, |engine| engine.spend_brand)
    }

    /// The mark of the brand alone, for a row several providers share.
    fn mark(&self) -> Span<'static> {
        let who = self.brand();
        Span::styled(who.icon.to_string(), Style::new().fg(who.color).add_modifier(Modifier::BOLD))
    }

    fn titled(&self, name: &str) -> Vec<Span<'static>> {
        let who = self.brand();
        let mut spans = vec![Span::styled(format!("{} {name}", who.icon), Style::new().fg(who.color).add_modifier(Modifier::BOLD))];
        if let Some(plan) = &self.plan {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(format!(" {plan} "), Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG)));
        }
        spans
    }

    fn missing(reason: &Option<String>) -> Vec<String> {
        let mut rows = vec![SIN_LECTURA.to_string()];
        rows.extend(reason.iter().map(|r| format!("({r})")));
        rows
    }

    /// Header and one row per window (or per «sin lectura» line), each indented by one cell. A reading with an age
    /// says it at the right edge of the header, or under it when the two do not fit on one row.
    fn full(&self, width: usize, columns: Columns) -> Vec<Line<'static>> {
        let mut lines = match &self.age {
            Some(age) => named(self.title(), vec![age.span()], width).into_iter().map(|line| clip_line(line.spans, width)).collect(),
            None => vec![clip_line(self.title(), width)],
        };
        match &self.body {
            Body::Windows(batteries) => {
                for b in batteries {
                    let mut spans = vec![Span::raw(" ")];
                    spans.extend(b.row(columns, width.saturating_sub(1)).spans());
                    lines.push(Line::from(spans));
                }
            }
            Body::Missing { reason } => {
                for text in Self::missing(reason) {
                    lines.push(Line::styled(format!(" {}", clip(&text, width.saturating_sub(1))), Style::new().fg(theme::MUTED)));
                }
            }
            Body::Balance(balance) => {
                // In the batteries' label column, so «Saldo» lines up with «5h» and «Sem».
                let mut spans = vec![Span::raw(" ")];
                spans.extend(balance.spans(columns.label.max(cells(BALANCE_LABEL))));
                lines.push(clip_line(spans, width));
            }
            Body::Spend(spend) => {
                let mut spans = vec![Span::raw(" ")];
                spans.extend(spend.spans(columns.label.max(cells(SPEND_LABEL))));
                lines.push(clip_line(spans, width));
            }
        }
        lines
    }

    /// The whole provider on one row: keep windows first, then as many whole clocks as fit.
    fn compact(&self, width: usize) -> Line<'static> {
        let mut head = self.title();
        head.extend(self.age.as_ref().and_then(Age::mark));
        let fits = |spans: &[Span<'static>]| Line::from(spans.to_vec()).width() <= width;
        let batteries = match &self.body {
            Body::Windows(batteries) => batteries,
            Body::Missing { reason } => {
                let mut spans = head;
                let tail = reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default();
                spans.push(Span::styled(format!(" {SIN_LECTURA}{tail}"), Style::new().fg(theme::MUTED)));
                return clip_line(spans, width);
            }
            Body::Balance(balance) => {
                let mut spans = head;
                spans.push(Span::raw(" "));
                spans.extend(balance.spans(cells(BALANCE_LABEL)));
                return clip_line(spans, width);
            }
            Body::Spend(spend) => {
                // The sums are what the row is for: the label gives way first, then the word «API» of the name.
                let short = self.name.strip_suffix(" API").unwrap_or(self.name);
                let forms = [(self.name, true), (self.name, false), (short, false)].map(|(name, label)| {
                    let mut spans = self.titled(name);
                    spans.push(Span::raw(" "));
                    spans.extend(if label { spend.spans(cells(SPEND_LABEL)) } else { spend.sums(true) });
                    spans
                });
                let [.., last] = &forms;
                return clip_line(forms.iter().find(|spans| fits(spans)).unwrap_or(last).clone(), width);
            }
        };
        for keep in (1..=batteries.len()).rev() {
            let visible = &batteries[..keep];
            let row = |c, resets: &[Option<String>]| {
                let mut spans = head.clone();
                for (i, b) in visible.iter().enumerate() {
                    spans.push(Span::raw(if i == 0 { " " } else { "  " }));
                    spans.extend(b.unit(c, resets.get(i).and_then(Option::as_deref)));
                }
                if keep < batteries.len() {
                    spans.push(Span::styled(format!(" {ELLIPSIS}"), Style::new().fg(theme::MUTED)));
                }
                spans
            };
            let Some(room) = width.checked_sub(span_cells(&row(COMPACT_BAR_MIN, &[]))) else { continue };
            let resets = fit_resets(visible.iter().map(|b| b.reset(Reset::Short)), room);
            for c in (COMPACT_BAR_MIN..=COMPACT_BAR_MAX).rev() {
                let spans = row(c, &resets);
                if fits(&spans) {
                    return Line::from(spans);
                }
            }
        }
        let mut spans = head;
        spans.push(Span::raw(" "));
        spans.extend(batteries[0].unit(COMPACT_BAR_MIN, None));
        clip_line(spans, width)
    }
}

impl Level {
    /// The fill of a bar: quiet while more than 30 % is left, amber down to 10 %, ruby below.
    pub(super) fn color(self) -> Color {
        match self {
            Level::Ok => theme::CALM,
            Level::Mid => theme::AMBER,
            Level::High => theme::RUBY,
        }
    }
}

/// The percent beside a bar: plain bold text while the window is healthy (`theme::CALM` is not a colour for words),
/// the bar's own hue once it runs low.
fn level_style(level: Level) -> Style {
    Style::new().fg(if level == Level::Ok { theme::TEXT } else { level.color() }).add_modifier(Modifier::BOLD)
}

/// The providers that have no reading and nothing to add, on one quiet row of `width` cells: their names, then
/// «sin lectura» at the right edge. Too narrow for a gap between them, the reading follows the names and the row is cut.
fn quiet_row(names: &[&str], width: usize) -> Line<'static> {
    let names = names.join(" · ");
    let gap = width.saturating_sub(cells(&names) + cells(SIN_LECTURA)).max(1);
    clip_line(vec![Span::styled(names, Style::new().fg(theme::NEUTRAL)), Span::raw(" ".repeat(gap)), Span::styled(SIN_LECTURA, Style::new().fg(theme::MUTED))], width)
}

/// A bar of `cells` cells with `eighths` eighths filled, over the track: full blocks, then one partial block. The fill
/// wears the level's colour, deepening towards the start, so its tip is always the brightest cell.
fn bar_spans(eighths: usize, cells: usize, level: Level) -> Vec<Span<'static>> {
    let (full, part) = (eighths / 8, eighths % 8);
    let lit = full + usize::from(part > 0);
    let bright = level.color();
    let deep = theme::mix(bright, theme::CANVAS, 0.45);
    let tone = |i: usize| Style::new().fg(theme::mix(deep, bright, (i + 1) as f32 / lit.max(1) as f32)).bg(theme::TRACK);
    let mut spans: Vec<Span<'static>> = (0..full).map(|i| Span::styled("█", tone(i))).collect();
    if part > 0 {
        spans.push(Span::styled(EIGHTHS[part - 1], tone(full)));
    }
    if cells > lit {
        spans.push(Span::styled(" ".repeat(cells - lit), Style::new().bg(theme::TRACK)));
    }
    spans
}

fn reset_span(reset: &str) -> Span<'static> {
    Span::styled(format!(" {reset}"), Style::new().fg(theme::MUTED))
}

/// Maximize the number of whole clocks within the remaining row width. Pick shorter clocks first,
/// breaking ties in display order, then render the selected clocks beside their original percentages.
fn fit_resets(resets: impl Iterator<Item = Option<String>>, mut room: usize) -> Vec<Option<String>> {
    let mut resets: Vec<_> = resets.collect();
    let mut candidates: Vec<_> = resets.iter().enumerate().filter_map(|(i, r)| r.as_ref().map(|r| (1 + cells(r), i))).collect();
    candidates.sort_unstable();
    for (cost, i) in candidates {
        if let Some(left) = room.checked_sub(cost) {
            room = left;
        } else {
            resets[i] = None;
        }
    }
    resets
}

fn cells(text: &str) -> usize {
    Line::from(text).width()
}

fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(cells(text))))
}

/// `text` cut to `width` cells, ending in «…» when something was cut.
fn clip(text: &str, width: usize) -> String {
    if cells(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let next = format!("{out}{ch}");
        if cells(&next) + 1 > width {
            break;
        }
        out = next;
    }
    if width == 0 { out } else { format!("{out}{ELLIPSIS}") }
}

/// A row of spans cut to `width` cells (the styles of what is kept stay).
fn clip_line(spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    for span in spans {
        let w = cells(&span.content);
        if used + w <= width {
            used += w;
            out.push(span);
        } else {
            out.push(Span::styled(clip(&span.content, width - used), span.style));
            break;
        }
    }
    Line::from(out)
}

/// JavaScript `Math.round`: halves go up.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

pub(super) type LocalClock = ((i32, u16, u16), u16, u16);

/// The date, hour and minute of `epoch_ms` on this machine's clock, with the zone's rules of that day.
#[cfg(unix)]
pub(super) fn local_clock(epoch_ms: u64) -> Option<LocalClock> {
    let seconds = libc::time_t::try_from(epoch_ms / 1_000).ok()?;
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: the pointers refer to a valid time_t and writable tm storage. Success initializes the tm.
    let local = unsafe {
        if libc::localtime_r(&seconds, local.as_mut_ptr()).is_null() {
            return None;
        }
        local.assume_init()
    };
    Some(((local.tm_year.checked_add(1900)?, (local.tm_mon + 1) as u16, local.tm_mday as u16), local.tm_hour as u16, local.tm_min as u16))
}

/// The date, hour and minute of `epoch_ms` on this machine's clock, with the zone's rules of that day.
#[cfg(windows)]
pub(super) fn local_clock(epoch_ms: u64) -> Option<LocalClock> {
    #[repr(C)]
    struct FileTime { low: u32, high: u32 }
    #[repr(C)]
    struct SystemTime { year: u16, month: u16, weekday: u16, day: u16, hour: u16, minute: u16, second: u16, millis: u16 }
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(file: *const FileTime, utc: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTimeEx(zone: *const std::ffi::c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    }
    // FILETIME counts 100 ns intervals since 1601-01-01. Use the zone rules at the reported instant, not today's offset.
    let ticks = epoch_ms.checked_add(11_644_473_600_000)?.checked_mul(10_000)?;
    let file = FileTime { low: ticks as u32, high: (ticks >> 32) as u32 };
    let mut utc = std::mem::MaybeUninit::<SystemTime>::uninit();
    let mut local = std::mem::MaybeUninit::<SystemTime>::uninit();
    // SAFETY: layouts match the Win32 structs, null selects the current zone, and each output is read only on success.
    let local = unsafe {
        if FileTimeToSystemTime(&file, utc.as_mut_ptr()) == 0
            || SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), utc.as_ptr(), local.as_mut_ptr()) == 0 {
            return None;
        }
        local.assume_init()
    };
    Some(((i32::from(local.year), local.month, local.day), local.hour, local.minute))
}

/// Time left until renewal in the inbox: minutes under an hour, `Hh MMm` under 48 h, otherwise `Dd Hh`.
pub(super) fn fmt_in(ms: u64) -> String {
    let m = js_round(ms as f64 / 60_000.0) as u64;
    if m < 60 {
        return format!("{m}m");
    }
    let h = m / 60;
    if h < 48 {
        return format!("{h}h {:02}m", m % 60);
    }
    format!("{}d {}h", h / 24, h % 24)
}

/// The short label of a window: its time ("Sem" for the week) after its cleaned group, when it names one. The group
/// clean-up is done word by word: drop a leading `Gemini <version> `, drop the
/// words model/models, `and` becomes `+`, spaces around `+` go.
pub(super) fn window_label(w: &UsageWindow) -> String {
    let time = match w.window_mins.filter(|m| *m != 0) {
        Some(10_080) => "Sem".to_string(),
        Some(m) if m % 1440 == 0 => format!("{}d", m / 1440),
        Some(m) if m % 60 == 0 => format!("{}h", m / 60),
        Some(m) => format!("{m}m"),
        None => String::new(),
    };
    let parts: Vec<&str> = w.label.split('·').map(str::trim).filter(|s| !s.is_empty()).collect();
    if time.is_empty() || parts.len() < 2 {
        return if time.is_empty() { w.label.clone() } else { time };
    }
    let group = clean_group(&parts[..parts.len() - 1].join(" "));
    if group.is_empty() { time } else { format!("{group} {time}") }
}

fn clean_group(group: &str) -> String {
    let mut words: Vec<&str> = group.split_whitespace().collect();
    let is_version = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') && s.chars().any(|c| c.is_ascii_digit());
    if words.len() > 2 && words[0].eq_ignore_ascii_case("gemini") && is_version(words[1]) {
        words.drain(..2);
    }
    let kept: Vec<&str> = words
        .into_iter()
        .filter(|w| !(w.eq_ignore_ascii_case("model") || w.eq_ignore_ascii_case("models")))
        .map(|w| if w.eq_ignore_ascii_case("and") { "+" } else { w })
        .collect();
    kept.join(" ").replace(" + ", "+").replace(" +", "+").replace("+ ", "+")
}

/// Why Claude has no windows, in fixed words, with the
/// OAuth hint first while waiting (`oauth_hint`).
fn claude_copy(status: &ClaudeUsageStatus) -> String {
    match status.state {
        ClaudeUsageState::WaitingForStatusline => oauth_hint(status).unwrap_or_else(|| "Esperando la línea de estado".to_string()),
        ClaudeUsageState::ConnectedWithoutLimits => "No se informaron límites de cuota".to_string(),
        ClaudeUsageState::Available => "Esperando a Claude…".to_string(),
    }
}

fn oauth_hint(status: &ClaudeUsageStatus) -> Option<String> {
    let o = status.oauth?;
    Some(match o.state {
        OauthState::Ok => return None,
        OauthState::TokenExpired => "Token caducado: abre Claude Code para renovarlo".to_string(),
        OauthState::NoCredentials => "Sin acceso OAuth: no hay credenciales de Claude Code".to_string(),
        OauthState::NoOauthToken => "Sin acceso OAuth: la cuenta no usa token OAuth".to_string(),
        OauthState::CredentialsInvalid => "Sin acceso OAuth: credenciales de Claude Code ilegibles".to_string(),
        OauthState::Unauthorized => "Sin acceso OAuth: Anthropic rechazó el token; abre Claude Code".to_string(),
        OauthState::RateLimited => match o.retry_in_mins.filter(|m| *m != 0) {
            Some(m) => format!("Límite de consultas, reintento en {m} min"),
            None => "Límite de consultas, se reintentará".to_string(),
        },
        OauthState::Network => "Sin conexión con el endpoint de uso; se reintenta".to_string(),
        OauthState::ParseError => "Respuesta de uso ilegible; se reintenta".to_string(),
    })
}

/// Why Antigravity has no reading, in fixed words short enough for the rail's column; `None` when the status has
/// nothing to add.
fn agy_copy(status: AgyUsageStatus) -> Option<String> {
    let why = match status.state {
        AgyUsageState::NotInstalled => "Falta el hook de agy",
        AgyUsageState::Waiting => "Esperando a agy",
        AgyUsageState::Unreadable => "Lectura ilegible",
        AgyUsageState::NoQuota => "Sin cuotas en uso",
        AgyUsageState::Available | AgyUsageState::Unknown => return None,
    };
    Some(why.to_string())
}

/// What is left of a window under which «Riel · Órbita» says it in amber, and under which in ruby (bandeja-riel-orbita
/// S10: «cuotas como barras finas, ámbar < 25 %, rubí < 10 %»). The classic panel keeps its own marks (`Level`).
pub(super) const RAIL_LOW: u8 = 25;
pub(super) const RAIL_CRITICAL: u8 = 10;

/// The colour a share left is said in on the rail: calm while it is enough, amber under `RAIL_LOW`, ruby under
/// `RAIL_CRITICAL`.
fn rail_colour(left: u8) -> Color {
    if left < RAIL_CRITICAL {
        theme::RUBY
    } else if left < RAIL_LOW {
        theme::AMBER
    } else {
        theme::CALM
    }
}

/// A share left as the rail says it: `58%`, quiet while it is enough, in its colour and bold when it runs low.
fn rail_percent(left: u8, width: usize) -> Span<'static> {
    let style = if left >= RAIL_LOW { Style::new().fg(theme::NEUTRAL) } else { Style::new().fg(rail_colour(left)).add_modifier(Modifier::BOLD) };
    Span::styled(format!("{:>width$}", format!("{left}%")), style)
}

/// Cells `spans` take.
fn span_cells(spans: &[Span]) -> usize {
    spans.iter().map(|span| cells(&span.content)).sum()
}

/// `left` and `right` as one row of `width` cells: the right part at the right edge.
fn spread(mut left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize) -> Line<'static> {
    left.push(Span::raw(" ".repeat(width.saturating_sub(span_cells(&left) + span_cells(&right)))));
    left.extend(right);
    Line::from(left)
}

/// A provider's name and what it says beside it, as one row of `width` cells, or as two (the name, then what it says
/// at the right edge) when they do not fit together with a cell between them.
fn named(name: Vec<Span<'static>>, said: Vec<Span<'static>>, width: usize) -> Vec<Line<'static>> {
    if span_cells(&name) + 1 + span_cells(&said) <= width {
        return vec![spread(name, said, width)];
    }
    vec![Line::from(name), spread(Vec::new(), said, width)]
}

impl Battery {
    /// The share left, 0–100 (a window that has reset is whole); `None` when there is no number.
    fn left(&self) -> Option<u8> {
        match &self.reading {
            Reading::Used { used, .. } => Some(100 - used),
            Reading::Expired => Some(100),
            Reading::Unreadable => None,
        }
    }

    /// One row of the rail's right column: the label in `label_cells` cells, a hairline bar of what is left (`━` in its
    /// colour over a faint `─`; anything left shows at least one cell) and the percent; «sin lectura» without a number.
    ///
    /// With `clock` the row is laid out in the columns every window row of the panel shares (`Quota::rail_clock`): a
    /// cell of air after the label, the percent in five cells and the reset, written in the form the panel chose, in
    /// a column that many cells wide, kept clear on a row that has none, so the bars end and the numbers start at the
    /// same cell on every row. Without it (a column too narrow for that) each row is laid out alone and gives its bar
    /// every cell it can.
    fn rail_row(&self, width: usize, label_cells: usize, clock: Option<(usize, Reset)>) -> Line<'static> {
        let muted = Style::new().fg(theme::MUTED);
        let spaced = Span::styled(pad(&clip(&self.label, label_cells), label_cells + 1), muted);
        let Some(left) = self.left() else {
            return spread(vec![spaced], vec![Span::styled(SIN_LECTURA, muted)], width);
        };
        let reset = match clock {
            Some((_, form)) => self.reset(form),
            None => self.reset(Reset::Short).filter(|time| label_cells + 1 + 4 + 1 + cells(time) <= width),
        };
        let (label, percent, after) = match (clock, &reset) {
            (Some((clock, _)), _) => (spaced, RAIL_PERCENT, if clock > 0 { 1 + clock } else { 0 }),
            (None, Some(time)) => (Span::styled(pad(&clip(&self.label, label_cells), label_cells), muted), RAIL_PERCENT - 1, 1 + cells(time)),
            (None, None) => (spaced, RAIL_PERCENT, 0),
        };
        let bar = width.saturating_sub(label.width() + percent + after);
        let filled = ((usize::from(left) * bar + 50) / 100).max(usize::from(left > 0)).min(bar);
        let colour = rail_colour(left);
        let mut spans = vec![
            label,
            Span::styled("━".repeat(filled), Style::new().fg(colour)),
            Span::styled("─".repeat(bar - filled), Style::new().fg(theme::FAINT)),
            rail_percent(left, percent),
        ];
        if let Some(reset) = reset {
            spans.push(Span::styled(format!(" {reset}"), muted));
        }
        clip_line(spans, width)
    }
}

/// Cells of the percent of a rail row laid out in shared columns: a cell of air and `100%`.
const RAIL_PERCENT: usize = 5;
/// The shortest bar the shared columns of the rail leave; a column that cannot give it lays each row out alone.
const RAIL_BAR_MIN: usize = 6;
/// The shortest bar of the provider with the widest labels once the resets are cut to their day.
const RAIL_BAR_LEAST: usize = 2;

impl Entry {
    /// Cells of the window labels of this provider in the rail's column. Labels that name a family («Gem Sem», only
    /// Antigravity's) keep their cells; anything longer is cut to three, as every other provider's.
    fn rail_label(&self, windows: &[Battery]) -> usize {
        let widest = windows.iter().map(|battery| cells(&battery.label)).max().unwrap_or(0);
        if self.id == AGY && widest <= RAIL_LABEL_MAX { widest.max(RAIL_LABEL) } else { RAIL_LABEL }
    }
}

impl Quota {
    /// The reset column the window rows of the rail share at `width`: its cells (0 when no window has a reset) and
    /// how a reset is written in it. Whole (`↻ 23/01 14:05`) where that leaves every provider a bar of
    /// `RAIL_BAR_MIN`; in a narrower column a reset on another day says only its day (`Reset::Day`), which is as wide
    /// as a clock, while the usual three-cell label keeps that bar and the widest label one of `RAIL_BAR_LEAST`.
    /// `None` when not even that fits: each row is then laid out alone.
    fn rail_clock(&self, width: usize) -> Option<(usize, Reset)> {
        [Reset::Short, Reset::Day].into_iter().find_map(|form| {
            let (mut label, mut clock) = (0, 0);
            for entry in &self.entries {
                let Body::Windows(windows) = &entry.body else { continue };
                label = label.max(entry.rail_label(windows));
                let clocks = windows.iter().filter(|battery| battery.left().is_some()).filter_map(|battery| battery.reset(form));
                clock = clocks.map(|time| cells(&time)).fold(clock, usize::max);
            }
            let taken = 1 + RAIL_PERCENT + if clock > 0 { 1 + clock } else { 0 };
            let fits = match form {
                Reset::Day => width >= RAIL_LABEL + taken + RAIL_BAR_MIN && width >= label + taken + RAIL_BAR_LEAST,
                _ => width >= label + taken + RAIL_BAR_MIN,
            };
            fits.then_some((clock, form))
        })
    }

    /// The quotas of the rail's right column (bandeja-riel-orbita S10), `width` cells wide: each provider its icon and
    /// name, then one row per window (`Battery::rail_row`, in shared columns where the column has room for them), a
    /// blank row between providers. Money is a number at the right of the name (a balance, or what a direct key spent
    /// today / this month); a provider with no reading says «sin lectura» there. Nothing is invented: what has no
    /// number draws no bar.
    pub(super) fn rail_lines(&self, width: usize) -> Vec<Line<'static>> {
        self.column_lines(width, |entry| {
            let who = theme::identity(entry.id);
            vec![Span::styled(format!("{} ", who.icon), Style::new().fg(who.color)), Span::styled(entry.name, Style::new().fg(theme::NEUTRAL))]
        })
    }

    /// Órbita keeps Riel's window labels and reset columns but includes the subscription plan in the heading.
    pub(super) fn orbit_lines(&self, width: usize) -> Vec<Line<'static>> {
        self.column_lines(width, Entry::title)
    }

    fn column_lines(&self, width: usize, heading: fn(&Entry) -> Vec<Span<'static>>) -> Vec<Line<'static>> {
        let clock = self.rail_clock(width);
        let mut out = Vec::new();
        for entry in &self.entries {
            if !out.is_empty() {
                out.push(Line::raw(""));
            }
            let name = heading(entry);
            match &entry.body {
                Body::Windows(windows) => {
                    match &entry.age {
                        Some(age) => out.extend(named(name, vec![age.span()], width)),
                        None => out.push(Line::from(name)),
                    }
                    let label_cells = entry.rail_label(windows);
                    out.extend(windows.iter().map(|battery| battery.rail_row(width, label_cells, clock)));
                }
                Body::Balance(balance) => out.extend(named(name, vec![Span::styled(balance.text().to_owned(), balance.style())], width)),
                Body::Spend(spend) => out.extend(named(name, spend.sums(false), width)),
                Body::Missing { reason } => {
                    out.extend(named(name, vec![Span::styled(SIN_LECTURA, Style::new().fg(theme::MUTED))], width));
                    // Why, under it, only when the column has room for the whole of it.
                    if let Some(why) = reason.as_ref().map(|r| format!("({r})")).filter(|why| [AGY, OPENCODE_GO].contains(&entry.id) && cells(why) <= width) {
                        out.push(spread(Vec::new(), vec![Span::styled(why, Style::new().fg(theme::MUTED))], width));
                    }
                }
            }
        }
        out
    }

    /// The quotas as one line over the chat, for a rail screen without its right column (S14): each provider its icon
    /// and what is left of each window, with as many reset clocks as fit, or its money; providers with no reading
    /// are left out. At the right of `width` cells, cut from the left if the percentages alone do not fit.
    pub(super) fn rail_line(&self, width: usize) -> Line<'static> {
        if let Some(machines) = &self.machines { return machines.line(width); }
        let mut spans = self.rail_summary(std::iter::empty());
        let space = span_cells(&spans);
        if let Some(room) = width.checked_sub(space).filter(|room| *room > 0) {
            let clocks = self.batteries().filter(|b| b.left().is_some()).map(|b| b.reset(Reset::Short));
            let resets = fit_resets(clocks, room);
            if resets.iter().any(Option::is_some) {
                spans = self.rail_summary(resets.iter().map(Option::as_deref));
            }
        }
        while span_cells(&spans) > width && !spans.is_empty() {
            spans.remove(0);
        }
        Line::from(spans).right_aligned()
    }

    fn rail_summary<'a>(&self, mut resets: impl Iterator<Item = Option<&'a str>>) -> Vec<Span<'static>> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        for entry in &self.entries {
            let mut said: Vec<Span<'static>> = Vec::new();
            match &entry.body {
                Body::Windows(windows) => {
                    for left in windows.iter().filter_map(Battery::left) {
                        if !said.is_empty() {
                            said.push(Span::styled(" · ", Style::new().fg(theme::FAINT)));
                        }
                        said.push(rail_percent(left, 0));
                        if let Some(Some(reset)) = resets.next() {
                            said.push(reset_span(reset));
                        }
                    }
                    if !said.is_empty() {
                        said.extend(entry.age.as_ref().and_then(Age::mark));
                    }
                }
                Body::Balance(balance) => said.push(Span::styled(balance.text().to_owned(), Style::new().fg(theme::NEUTRAL))),
                Body::Spend(spend) => said.extend(spend.sums(false)),
                Body::Missing { .. } => {}
            }
            if said.is_empty() {
                continue;
            }
            if !spans.is_empty() {
                spans.push(Span::raw("    "));
            }
            let who = theme::identity(entry.id);
            spans.push(Span::styled(format!("{} ", who.icon), Style::new().fg(who.color)));
            spans.extend(said);
        }
        spans
    }
}

/// One provider as the designs show it (`designs`): a single reading, never a list of windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Gauge {
    /// The key of the brand it wears (`theme::identity`, `theme::agent_tone`).
    pub(super) brand: &'static str,
    pub(super) name: &'static str,
    pub(super) said: Said,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Said {
    /// What is left of its tightest window, which one that is and when it resets.
    Left { left: u8, short: Short, label: String, reset: Option<String> },
    /// Money, which has no bar.
    Money(String),
    /// Nobody could read it.
    Nothing,
}

/// Whether what is left will last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Short {
    Enough,
    /// Under `RAIL_LOW`, or spent much faster than the window goes by.
    Low,
    /// Under `RAIL_CRITICAL`.
    Critical,
}

impl Battery {
    /// A window is short when little of it is left, or when what is left is under three fifths of the time it has to
    /// last for.
    fn short(&self, left: u8) -> Short {
        let behind = self.ahead.is_some_and(|ahead| u16::from(left) * 10 < u16::from(ahead) * 6);
        match left {
            _ if left < RAIL_CRITICAL => Short::Critical,
            _ if left < RAIL_LOW || behind => Short::Low,
            _ => Short::Enough,
        }
    }
}

impl Quota {
    /// Every provider in one reading each: first the ones with windows, in the panel's order, then the ones that are
    /// money, then the ones nobody could read. Of several windows only the one with the least left counts: it is the
    /// one that will stop the work.
    pub(super) fn gauges(&self) -> Vec<Gauge> {
        let mut out: Vec<Gauge> = self.entries.iter().map(|entry| {
            let said = match &entry.body {
                Body::Windows(windows) => windows.iter().filter_map(|battery| battery.left().map(|left| (left, battery))).min_by_key(|(left, _)| *left)
                    .map_or(Said::Nothing, |(left, battery)| Said::Left {
                        left,
                        short: battery.short(left),
                        label: battery.label.clone(),
                        reset: battery.reset(Reset::Day).map(|time| time.trim_start_matches("↻ ").to_owned()),
                    }),
                Body::Balance(balance) => Said::Money(balance.text().to_owned()),
                Body::Spend(spend) => Said::Money(spend.sums(false).iter().map(|span| span.content.as_ref()).collect()),
                Body::Missing { .. } => Said::Nothing,
            };
            Gauge { brand: entry.brand_key(), name: entry.name, said }
        }).collect();
        out.sort_by_key(|gauge| match gauge.said { Said::Left { .. } => 0, Said::Money(_) => 1, Said::Nothing => 2 });
        out
    }
}

#[cfg(test)]
mod registry_pins {
    use super::*;

    #[test]
    fn the_brand_each_spend_row_wears_is_what_it_was() {
        let brand = |id: &'static str| Entry { id, name: "x", plan: None, age: None, body: Body::Missing { reason: None } }.brand();
        for (id, wears) in [("anthropic-api", "claude"), ("openai-api", "codex"), ("claude", "claude"), ("codex", "codex"), ("agy", "agy"), ("deepseek", "deepseek"), ("openai", "openai"), ("auto", "auto"), ("x", "x")] {
            assert_eq!(brand(id), theme::identity(wears), "{id}");
        }
    }
}
