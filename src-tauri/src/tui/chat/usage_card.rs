//! Prototipo A ("Carta Estelar Inline"): cosmic usage & spend breakdown for `/usage` and `/cost`.
//!
//! Renders an inline universe-themed card directly in the chat log with:
//! - Hero summary: estimated API spend, token totals, and token-weighted global cache hit bar.
//! - Per-provider / per-model breakdown with constellation brand glyphs, eighth-block cache hit bars,
//!   compact human token formatting, latency, and estimated USD cost (or `plan` for CLI subscriptions).
//! - Per-provider rollup (calls, token-weighted cache hit, estimated cost) summing each provider's models.
//!
//! Pure data (`UsageCard`) + pure rendering (`render`), using only `theme::*` and `universe::*`
//! tokens so runtime theme repainting (`constelación`, `alto-contraste`, `claro`) stays intact.

use crate::assistant::clean;
use crate::assistant::registry;
use crate::assistant::usage::{ProviderUsage, UsageTotals};
use crate::assistant_deepseek::AetherSpend;
use crate::tui::last;
use crate::tui::theme;
use crate::tui::universe::{self, NIGHT};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::BTreeMap;

/// Partial-cell glyphs for eighth-block progress bars (matching `tui/quota.rs`).
const EIGHTHS: [&str; 7] = ["▏", "▎", "▍", "▌", "▋", "▊", "▉"];
/// Base width of cache hit progress bars in cells (scales up on wider chat panels).
const BAR_CELLS: usize = 10;
/// Left margin matching `chat::MARGIN`.
const MARGIN: usize = 1;

/// Estimated cost of a provider/model row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum CostKind {
    /// Estimated USD in micro-dollars (`1_000_000` = `$1.00`), for direct API providers.
    EstimatedUsd(u64),
    /// Covered by a subscription/CLI plan (Claude Code, Codex, AGY, OpenCode).
    Plan,
    /// Direct API provider had calls but reported no token counts: never invent `$0.0000`.
    NoData,
}

/// Coverage status of an optional token or time total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Metric {
    /// Known sum; `partial` is `Some((covered, total_calls))` when not every call reported it.
    Value { amount: u64, partial: Option<(u64, u64)> },
    /// Sum overflowed `u64::MAX`.
    Overflowed,
    /// Provider did not report this field on any call.
    Missing,
}

impl Metric {
    fn from_totals(value: Option<u64>, covered: u64, calls: u64) -> Self {
        match value {
            Some(amount) => {
                let partial = (covered > 0 && covered < calls).then_some((covered, calls));
                Self::Value { amount, partial }
            }
            None if covered > 0 => Self::Overflowed,
            None => Self::Missing,
        }
    }

    fn amount(self) -> Option<u64> {
        match self {
            Self::Value { amount, .. } => Some(amount),
            Self::Overflowed | Self::Missing => None,
        }
    }
}

/// One provider + model row inside the usage card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct ProviderRow {
    pub(in crate::tui) provider: String,
    pub(in crate::tui) model: String,
    pub(in crate::tui) calls: u64,
    pub(in crate::tui) input: Metric,
    pub(in crate::tui) output: Metric,
    pub(in crate::tui) cache_read: Metric,
    pub(in crate::tui) cache_write: Metric,
    pub(in crate::tui) cache_miss: Metric,
    pub(in crate::tui) elapsed_ms: Metric,
    /// Cache hit percentage in basis points (`0..=10_000` => `0.00%..=100.00%`).
    pub(in crate::tui) cache_hit_bps: Option<u16>,
    /// Calls with valid paired `(input, cache_read)` counts.
    pub(in crate::tui) cache_hit_calls: u64,
    pub(in crate::tui) cost: CostKind,
    /// Whether this row's USD cost came from DeepSeek peak-hour upper-bound rates.
    pub(in crate::tui) peak_upper_bound: bool,
}

/// One provider's rollup over all of its model rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct ProviderTotal {
    pub(in crate::tui) provider: String,
    /// How many model rows were summed.
    pub(in crate::tui) models: usize,
    pub(in crate::tui) calls: u64,
    /// Token-weighted cache hit over the provider's valid `(input, cache_read)` pairs, in basis points.
    pub(in crate::tui) cache_hit_bps: Option<u16>,
    /// Calls with valid paired `(input, cache_read)` counts.
    pub(in crate::tui) cache_hit_calls: u64,
    /// Sum of the models' estimated USD; `Plan` when it only has subscription rows; `NoData` otherwise.
    pub(in crate::tui) cost: CostKind,
}

/// Complete, width-independent usage snapshot rendered by `/usage` and `/cost`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct UsageCard {
    pub(in crate::tui) active_engine: String,
    pub(in crate::tui) active_provider_key: String,
    pub(in crate::tui) rows: Vec<ProviderRow>,
    pub(in crate::tui) total_calls: u64,
    pub(in crate::tui) total_elapsed_ms: Option<u64>,
    pub(in crate::tui) total_input: Option<u64>,
    pub(in crate::tui) total_output: Option<u64>,
    pub(in crate::tui) total_cache_read: Option<u64>,
    pub(in crate::tui) total_cache_write: Option<u64>,
    pub(in crate::tui) total_cache_miss: Option<u64>,
    /// Token-weighted global cache hit rate in basis points (`0..=10_000`).
    pub(in crate::tui) global_cache_hit_bps: Option<u16>,
    pub(in crate::tui) global_cache_pairs: u64,
    /// Total estimated USD across direct API providers in micro-dollars.
    pub(in crate::tui) total_usd_micros: Option<u64>,
    pub(in crate::tui) has_plan_calls: bool,
    /// One rollup per provider, most expensive first.
    pub(in crate::tui) provider_totals: Vec<ProviderTotal>,
}

impl UsageCard {
    /// Builds a structured usage card from the process's DeepSeek spend log, unified provider
    /// usage log, and active engine line.
    pub(in crate::tui) fn build(deepseek: &[(String, AetherSpend)], providers: &[ProviderUsage], engine: &str) -> Self {
        let active_engine = clean(engine.strip_prefix("Proveedor: ").unwrap_or(engine), 80);
        let active_provider_key = detect_provider_key(&active_engine);

        let mut ds_by_model: BTreeMap<String, AetherSpend> = deepseek
            .iter()
            .filter(|(_, s)| s.calls > 0)
            .map(|(m, s)| (m.clone(), s.clone()))
            .collect();

        let mut rows: Vec<ProviderRow> = Vec::new();
        let mut paired_input: u128 = 0;
        let mut paired_read: u128 = 0;
        let mut global_cache_pairs: u64 = 0;
        // Per provider: paired input, paired cache reads and calls with a valid pair.
        let mut provider_pairs: BTreeMap<String, (u128, u128, u64)> = BTreeMap::new();

        for p in providers {
            if p.totals.calls == 0 {
                continue;
            }
            let model_clean = clean(&p.model, 60);
            let ds_spend = if p.provider == "deepseek" { ds_by_model.remove(&p.model) } else { None };
            let (cost, peak_upper_bound) = match ds_spend {
                Some(ref s) => (CostKind::EstimatedUsd(usd_to_micros(s.est_usd)), true),
                None => estimate_cost(&p.provider, &p.model, &p.totals),
            };
            let cache_hit_bps = p.totals.cache_hit_percent().map(pct_to_bps);
            if let (Some(inp), Some(read)) = (p.totals.usage.input, p.totals.usage.cache_read) {
                if p.totals.cache_hit_calls > 0 && inp > 0 && read <= inp {
                    paired_input = paired_input.saturating_add(u128::from(inp));
                    paired_read = paired_read.saturating_add(u128::from(read));
                    global_cache_pairs = global_cache_pairs.saturating_add(p.totals.cache_hit_calls);
                    add_pair(&mut provider_pairs, &p.provider, inp, read, p.totals.cache_hit_calls);
                }
            }
            let t = &p.totals;
            let u = &t.usage;
            let c = &t.coverage;
            rows.push(ProviderRow {
                provider: p.provider.clone(),
                model: model_clean,
                calls: t.calls,
                input: Metric::from_totals(u.input, c.input_tokens, t.calls),
                output: Metric::from_totals(u.output, c.output_tokens, t.calls),
                cache_read: Metric::from_totals(u.cache_read, c.cache_read_tokens, t.calls),
                cache_write: Metric::from_totals(u.cache_write, c.cache_creation_tokens, t.calls),
                cache_miss: Metric::from_totals(u.cache_miss, c.cache_miss_tokens, t.calls),
                elapsed_ms: Metric::from_totals(u.elapsed_ms, c.elapsed_ms, t.calls),
                cache_hit_bps,
                cache_hit_calls: t.cache_hit_calls,
                cost,
                peak_upper_bound,
            });
        }

        // DeepSeek calls recorded only in `SpendLog` (e.g. legacy callers or unit tests).
        for (model, s) in ds_by_model {
            let miss = s.input.checked_sub(s.cache_hit);
            let cache_hit_bps = (s.input > 0 && s.cache_hit <= s.input)
                .then(|| pct_to_bps(s.cache_hit as f64 * 100.0 / s.input as f64));
            let cache_hit_calls = if cache_hit_bps.is_some() { s.calls } else { 0 };
            if cache_hit_bps.is_some() {
                paired_input = paired_input.saturating_add(u128::from(s.input));
                paired_read = paired_read.saturating_add(u128::from(s.cache_hit));
                global_cache_pairs = global_cache_pairs.saturating_add(s.calls);
                add_pair(&mut provider_pairs, "deepseek", s.input, s.cache_hit, s.calls);
            }
            rows.push(ProviderRow {
                provider: "deepseek".to_owned(),
                model: clean(&model, 60),
                calls: s.calls,
                input: Metric::Value { amount: s.input, partial: None },
                output: Metric::Value { amount: s.output, partial: None },
                cache_read: Metric::Value { amount: s.cache_hit, partial: None },
                cache_write: Metric::Missing,
                cache_miss: miss.map_or(Metric::Missing, |amount| Metric::Value { amount, partial: None }),
                elapsed_ms: Metric::Missing,
                cache_hit_bps,
                cache_hit_calls,
                cost: CostKind::EstimatedUsd(usd_to_micros(s.est_usd)),
                peak_upper_bound: true,
            });
        }

        // Order by estimated spend descending, then call count descending, then provider/model name.
        rows.sort_by(|a, b| {
            let usd_a = match a.cost { CostKind::EstimatedUsd(u) => u, _ => 0 };
            let usd_b = match b.cost { CostKind::EstimatedUsd(u) => u, _ => 0 };
            usd_b
                .cmp(&usd_a)
                .then_with(|| b.calls.cmp(&a.calls))
                .then_with(|| a.provider.cmp(&b.provider))
                .then_with(|| a.model.cmp(&b.model))
        });

        let total_calls: u64 = rows.iter().map(|r| r.calls).fold(0u64, u64::saturating_add);
        let total_elapsed_ms = sum_metric(rows.iter().map(|r| r.elapsed_ms));
        let total_input = sum_metric(rows.iter().map(|r| r.input));
        let total_output = sum_metric(rows.iter().map(|r| r.output));
        let total_cache_read = sum_metric(rows.iter().map(|r| r.cache_read));
        let total_cache_write = sum_metric(rows.iter().map(|r| r.cache_write));
        let total_cache_miss = sum_metric(rows.iter().map(|r| r.cache_miss));

        let mut usd_sum: u64 = 0;
        let mut any_usd = false;
        let mut has_plan_calls = false;
        for row in &rows {
            match row.cost {
                CostKind::EstimatedUsd(u) => {
                    any_usd = true;
                    usd_sum = usd_sum.saturating_add(u);
                }
                CostKind::Plan => has_plan_calls = true,
                CostKind::NoData => {}
            }
        }
        let total_usd_micros = any_usd.then_some(usd_sum);

        let global_cache_hit_bps = (global_cache_pairs > 0 && paired_input > 0)
            .then(|| pct_to_bps(paired_read as f64 * 100.0 / paired_input as f64));

        let provider_totals = rollup_providers(&rows, &provider_pairs);

        Self {
            active_engine,
            active_provider_key,
            rows,
            total_calls,
            total_elapsed_ms,
            total_input,
            total_output,
            total_cache_read,
            total_cache_write,
            total_cache_miss,
            global_cache_hit_bps,
            global_cache_pairs,
            total_usd_micros,
            has_plan_calls,
            provider_totals,
        }
    }

    /// Sanitizes all user/provider-facing strings before storing in the chat `Log`.
    pub(in crate::tui) fn sanitize(mut self, max_chars: usize) -> Self {
        let one_line = |s: String| last::sanitize_bounded(&s, max_chars).replace('\n', " ");
        self.active_engine = one_line(self.active_engine);
        self.active_provider_key = one_line(self.active_provider_key);
        for row in &mut self.rows {
            row.provider = one_line(std::mem::take(&mut row.provider));
            row.model = one_line(std::mem::take(&mut row.model));
        }
        for total in &mut self.provider_totals {
            total.provider = one_line(std::mem::take(&mut total.provider));
        }
        self
    }
}

/// Renders Prototipo A ("Carta Estelar Inline") as styled `ratatui` lines fitted to `inner` cells.
pub(in crate::tui) fn render(card: &UsageCard, inner: usize) -> Vec<Line<'static>> {
    let card_w = inner.max(1);
    let pad_x = if card_w >= 38 { 2 } else { 1 };
    // Inside width between `│` + pad_x and pad_x + `│`.
    let body_w = card_w.saturating_sub(2 + pad_x * 2).max(1);
    let mut out: Vec<Line<'static>> = Vec::new();

    // 1. Cosmic star header above the rounded box.
    out.push(cosmic_header(card, card_w));

    // 2. Top border.
    out.push(box_border('╭', '─', '╮', card_w, theme::LAVENDER));

    // 3. Hero metrics (3 columns on wide terminals, stacked cleanly on narrow).
    render_hero(card, body_w, pad_x, &mut out);

    // 4. Per-provider breakdown.
    out.push(box_divider(card_w));
    out.push(card_line(vec![Span::styled("POR PROVEEDOR", surface().fg(theme::MUTED).add_modifier(Modifier::BOLD))], body_w, pad_x));
    if card.rows.is_empty() {
        out.push(card_line(
            vec![Span::styled("Sin llamadas registradas en esta sesión todavía.", surface().fg(theme::MUTED))],
            body_w,
            pad_x,
        ));
    } else {
        for (idx, row) in card.rows.iter().enumerate() {
            if idx > 0 {
                out.push(card_line(vec![], body_w, pad_x));
            }
            render_provider_row(row, body_w, pad_x, &mut out);
        }
    }

    // 5. Per-provider rollup: the models' rows above, summed.
    if !card.provider_totals.is_empty() {
        out.push(box_divider(card_w));
        out.push(card_line(vec![Span::styled("RESUMEN POR PROVEEDOR", surface().fg(theme::MUTED).add_modifier(Modifier::BOLD))], body_w, pad_x));
        let label_w = card.provider_totals.iter().map(|t| cells(provider_label(&t.provider))).max().unwrap_or(0).min(14);
        for total in &card.provider_totals {
            render_provider_total(total, label_w, body_w, pad_x, &mut out);
        }
    }

    // 6. Bottom border + quiet footer.
    out.push(box_border('╰', '─', '╯', card_w, theme::LAVENDER));
    let footer = if card.rows.iter().any(|r| r.peak_upper_bound) {
        "Sesión en memoria · no se guarda al cerrar · API estimada (DeepSeek en hora punta)"
    } else {
        "Sesión en memoria · no se guarda al cerrar · tarifas de API estimadas"
    };
    for wrapped in last::wrap(footer, card_w) {
        out.push(Line::from(vec![margin(), Span::styled(wrapped, night().fg(theme::MUTED))]));
    }
    out
}

fn render_hero(card: &UsageCard, body_w: usize, pad_x: usize, out: &mut Vec<Line<'static>>) {
    let cost_primary = match (card.total_usd_micros, card.has_plan_calls) {
        (Some(micros), _) => Span::styled(format!("≈ {}", fmt_usd(micros)), surface().fg(theme::GOLD).add_modifier(Modifier::BOLD)),
        (None, true) => Span::styled("plan", surface().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)),
        (None, false) => Span::styled("—", surface().fg(theme::MUTED)),
    };
    let cost_sub = if card.total_calls == 0 {
        "0 llamadas".to_owned()
    } else {
        let calls_word = fmt_calls(card.total_calls);
        match card.total_elapsed_ms {
            Some(ms) => format!("{calls_word} · {}", fmt_elapsed(ms)),
            None => calls_word,
        }
    };

    let tokens_primary = match (card.total_input, card.total_output) {
        (Some(inp), Some(out_t)) => format!("{} in · {} out", fmt_tokens(inp), fmt_tokens(out_t)),
        (Some(inp), None) => format!("{} in", fmt_tokens(inp)),
        (None, Some(out_t)) => format!("{} out", fmt_tokens(out_t)),
        (None, None) => "sin datos".to_owned(),
    };
    let tokens_sub = hero_tokens_sub(card);

    let cache_pct_span = cache_pct_label(card.global_cache_hit_bps);
    let cache_sub = if card.global_cache_pairs > 0 {
        format!("{}/{} pares válidos", card.global_cache_pairs, card.total_calls)
    } else {
        "sin pares válidos".to_owned()
    };

    if body_w >= 62 {
        // 3 balanced proportional columns across the full available chat width.
        let c1 = body_w / 3;
        let c2 = body_w / 3;
        let c3 = body_w.saturating_sub(c1 + c2);
        let hero_bar_w = c3.saturating_sub(7).clamp(BAR_CELLS, 20);
        let cache_bar_spans = cache_bar(card.global_cache_hit_bps, hero_bar_w);

        // Row 1: Column headers.
        let mut h = Vec::new();
        push_col(&mut h, vec![Span::styled("GASTO ESTIMADO", surface().fg(theme::MUTED).add_modifier(Modifier::BOLD))], c1);
        push_col(&mut h, vec![Span::styled("TOKENS", surface().fg(theme::MUTED).add_modifier(Modifier::BOLD))], c2);
        push_col(&mut h, vec![Span::styled("CACHE HIT GLOBAL", surface().fg(theme::MUTED).add_modifier(Modifier::BOLD))], c3);
        out.push(card_line(h, body_w, pad_x));

        // Row 2: Hero numbers + cache bar.
        let mut v = Vec::new();
        push_col(&mut v, vec![cost_primary], c1);
        let tok_style = if card.total_input.is_some() || card.total_output.is_some() {
            surface().fg(theme::TEXT).add_modifier(Modifier::BOLD)
        } else {
            surface().fg(theme::MUTED)
        };
        push_col(&mut v, vec![Span::styled(tokens_primary, tok_style)], c2);
        let mut col3 = cache_bar_spans;
        col3.push(Span::styled(" ", surface()));
        col3.push(cache_pct_span);
        push_col(&mut v, col3, c3);
        out.push(card_line(v, body_w, pad_x));

        // Row 3: Sub-labels.
        let mut s = Vec::new();
        push_col(&mut s, vec![Span::styled(cost_sub, surface().fg(theme::MUTED))], c1);
        push_col(&mut s, vec![Span::styled(tokens_sub, surface().fg(theme::MUTED))], c2);
        push_col(&mut s, vec![Span::styled(cache_sub, surface().fg(theme::MUTED))], c3);
        out.push(card_line(s, body_w, pad_x));
    } else {
        let cache_bar_spans = cache_bar(card.global_cache_hit_bps, BAR_CELLS);
        // Compact stacked hero for narrower panes.
        out.push(card_line(
            vec![
                Span::styled("Gasto   ", surface().fg(theme::MUTED)),
                cost_primary,
                Span::styled(format!("  ({cost_sub})"), surface().fg(theme::MUTED)),
            ],
            body_w,
            pad_x,
        ));
        let tok_style = if card.total_input.is_some() || card.total_output.is_some() {
            surface().fg(theme::TEXT).add_modifier(Modifier::BOLD)
        } else {
            surface().fg(theme::MUTED)
        };
        out.push(card_line(
            vec![Span::styled("Tokens  ", surface().fg(theme::MUTED)), Span::styled(tokens_primary, tok_style)],
            body_w,
            pad_x,
        ));
        if !tokens_sub.is_empty() && tokens_sub != "—" {
            out.push(card_line(vec![Span::styled(format!("        {tokens_sub}"), surface().fg(theme::MUTED))], body_w, pad_x));
        }
        let mut cache_line = vec![Span::styled("Caché   ", surface().fg(theme::MUTED))];
        cache_line.extend(cache_bar_spans);
        cache_line.push(Span::styled(" ", surface()));
        cache_line.push(cache_pct_span);
        if card.global_cache_pairs > 0 {
            cache_line.push(Span::styled(format!("  ({cache_sub})"), surface().fg(theme::MUTED)));
        }
        out.push(card_line(cache_line, body_w, pad_x));
    }
}

fn hero_tokens_sub(card: &UsageCard) -> String {
    let mut parts = Vec::new();
    if let Some(r) = card.total_cache_read {
        parts.push(format!("{} caché", fmt_tokens(r)));
    }
    if let Some(w) = card.total_cache_write {
        if w > 0 {
            parts.push(format!("{} write", fmt_tokens(w)));
        }
    }
    if let Some(m) = card.total_cache_miss {
        parts.push(format!("{} nuevos", fmt_tokens(m)));
    }
    if parts.is_empty() { "—".to_owned() } else { parts.join(" · ") }
}

fn render_provider_row(row: &ProviderRow, body_w: usize, pad_x: usize, out: &mut Vec<Line<'static>>) {
    let who = provider_identity(&row.provider);
    let label = provider_label(&row.provider);

    // Left part: `◈ DeepSeek · deepseek-flash`
    let left_spans = vec![
        Span::styled(format!("{} {label}", who.icon), surface().fg(who.color).add_modifier(Modifier::BOLD)),
        Span::styled(" · ", surface().fg(theme::MUTED)),
        Span::styled(row.model.clone(), surface().fg(theme::TEXT)),
    ];

    // Right part: `4 llamadas · 8.4s   ≈ $0.0042`
    let mut meta = fmt_calls(row.calls);
    if let Metric::Value { amount, partial } = row.elapsed_ms {
        meta.push_str(" · ");
        meta.push_str(&fmt_elapsed(amount));
        if let Some((c, n)) = partial {
            meta.push_str(&format!(" ({c}/{n})"));
        }
    }
    let right_spans = vec![
        Span::styled(meta, surface().fg(theme::MUTED)),
        Span::styled("  ", surface()),
        cost_span(row.cost),
    ];

    let left_w = spans_width(&left_spans);
    let right_w = spans_width(&right_spans);
    if left_w + 2 + right_w <= body_w {
        let gap = body_w - left_w - right_w;
        let mut line = left_spans;
        line.push(Span::styled(" ".repeat(gap), surface()));
        line.extend(right_spans);
        out.push(card_line(line, body_w, pad_x));
    } else {
        out.push(card_line(left_spans, body_w, pad_x));
        let mut sub = vec![Span::styled("  ", surface())];
        sub.extend(right_spans);
        out.push(card_line(sub, body_w, pad_x));
    }

    // Second line: `  Caché  ███████▍░░  74%   18.2k hit · 6.3k miss · 3.2k out`
    let detail = provider_token_detail(row);
    let mut line2 = vec![Span::styled("  Caché  ", surface().fg(theme::MUTED))];
    let bar_w = if body_w >= 96 { 16 } else if body_w >= 46 { BAR_CELLS } else { 6 };
    line2.extend(cache_bar(row.cache_hit_bps, bar_w));
    line2.push(Span::styled(" ", surface()));
    line2.push(cache_pct_label(row.cache_hit_bps));
    if !detail.is_empty() {
        let used_w = spans_width(&line2);
        if used_w + 3 + cells(&detail) <= body_w {
            line2.push(Span::styled("   ", surface()));
            line2.push(Span::styled(detail, surface().fg(theme::NEUTRAL)));
            out.push(card_line(line2, body_w, pad_x));
        } else {
            out.push(card_line(line2, body_w, pad_x));
            for wrapped in last::wrap(&detail, body_w.saturating_sub(4).max(1)) {
                out.push(card_line(
                    vec![Span::styled("    ", surface()), Span::styled(wrapped, surface().fg(theme::NEUTRAL))],
                    body_w,
                    pad_x,
                ));
            }
        }
    } else {
        out.push(card_line(line2, body_w, pad_x));
    }
}

fn provider_token_detail(row: &ProviderRow) -> String {
    let mut parts = Vec::new();
    let push_metric = |parts: &mut Vec<String>, m: Metric, suffix: &str| match m {
        Metric::Value { amount, partial } => {
            let mut s = format!("{} {suffix}", fmt_tokens(amount));
            if let Some((c, n)) = partial {
                s.push_str(&format!(" ({c}/{n})"));
            }
            parts.push(s);
        }
        Metric::Overflowed => parts.push(format!("{suffix}: desbordado")),
        Metric::Missing => {}
    };

    push_metric(&mut parts, row.cache_read, "hit");
    if matches!(row.cache_write, Metric::Value { amount, .. } if amount > 0) || matches!(row.cache_write, Metric::Overflowed) {
        push_metric(&mut parts, row.cache_write, "write");
    }
    push_metric(&mut parts, row.cache_miss, "miss");
    // If neither cache_read nor cache_miss was reported, show input when available.
    if matches!(row.cache_read, Metric::Missing) && matches!(row.cache_miss, Metric::Missing) {
        push_metric(&mut parts, row.input, "in");
    }
    push_metric(&mut parts, row.output, "out");
    if row.cache_hit_calls > 0 && row.cache_hit_calls < row.calls {
        parts.push(format!("{}/{} pares", row.cache_hit_calls, row.calls));
    }
    if parts.is_empty() {
        "sin lectura de tokens".to_owned()
    } else {
        parts.join(" · ")
    }
}

fn cost_span(cost: CostKind) -> Span<'static> {
    match cost {
        CostKind::EstimatedUsd(micros) => {
            Span::styled(format!("≈ {}", fmt_usd(micros)), surface().fg(theme::GOLD).add_modifier(Modifier::BOLD))
        }
        CostKind::Plan => Span::styled(" plan ", Style::new().fg(theme::LAVENDER).bg(theme::PILL_BG).add_modifier(Modifier::BOLD)),
        CostKind::NoData => Span::styled("sin datos", surface().fg(theme::MUTED)),
    }
}

/// `◈ DeepSeek  caché ███▌░░  26%   3 llamadas · 2 modelos        ≈ $0.0042`; on narrow panes the cost stays on the
/// name's line and the cache bar and the counts drop to the lines below.
fn render_provider_total(total: &ProviderTotal, label_w: usize, body_w: usize, pad_x: usize, out: &mut Vec<Line<'static>>) {
    let who = provider_identity(&total.provider);
    let label_w = label_w.max(1);
    let left = vec![Span::styled(
        format!("{} {}", who.icon, pad_right(&clip(provider_label(&total.provider), label_w), label_w)),
        surface().fg(who.color).add_modifier(Modifier::BOLD),
    )];
    let bar_w = if body_w >= 96 { 16 } else if body_w >= 62 { BAR_CELLS } else { 6 };
    let mut cache = vec![Span::styled("caché ", surface().fg(theme::MUTED))];
    cache.extend(cache_bar(total.cache_hit_bps, bar_w));
    cache.push(Span::styled(" ", surface()));
    cache.push(cache_pct_label(total.cache_hit_bps));
    let mut meta = fmt_calls(total.calls);
    if total.models > 1 {
        meta.push_str(&format!(" · {} modelos", total.models));
    }
    let meta = Span::styled(meta, surface().fg(theme::MUTED));
    let cost = cost_span(total.cost);

    let (left_w, cache_w, meta_w, cost_w) = (spans_width(&left), spans_width(&cache), cells(&meta.content), cells(&cost.content));
    if left_w + 2 + cache_w + 3 + meta_w + 2 + cost_w <= body_w {
        let gap = body_w - left_w - 2 - cache_w - 3 - meta_w - cost_w;
        let mut line = left;
        line.push(Span::styled("  ", surface()));
        line.extend(cache);
        line.push(Span::styled("   ", surface()));
        line.push(meta);
        line.push(Span::styled(" ".repeat(gap), surface()));
        line.push(cost);
        out.push(card_line(line, body_w, pad_x));
        return;
    }
    let gap = body_w.saturating_sub(left_w + cost_w).max(1);
    let mut head = left;
    head.push(Span::styled(" ".repeat(gap), surface()));
    head.push(cost);
    out.push(card_line(head, body_w, pad_x));
    let mut line2 = vec![Span::styled("  ", surface())];
    line2.extend(cache);
    if spans_width(&line2) + 3 + meta_w <= body_w {
        line2.push(Span::styled("   ", surface()));
        line2.push(meta);
        out.push(card_line(line2, body_w, pad_x));
    } else {
        out.push(card_line(line2, body_w, pad_x));
        out.push(card_line(vec![Span::styled("  ", surface()), meta], body_w, pad_x));
    }
}

/// Top cosmic header row with star glyphs and active provider pill.
fn cosmic_header(card: &UsageCard, card_w: usize) -> Line<'static> {
    let star_dim = night().fg(universe::STAR_COLORS[0]);
    let star_cyan = night().fg(universe::STAR_COLORS[1]);
    let star_bright = night().fg(universe::BRIGHT_STAR);
    let title_style = night().fg(theme::LAVENDER).add_modifier(Modifier::BOLD);

    let full_left = vec![
        Span::styled("· ", star_dim),
        Span::styled("⋆ ", star_cyan),
        Span::styled("· ", star_dim),
        Span::styled("✦  ", star_bright),
        Span::styled("CONSUMO DE ESTA SESIÓN", title_style),
        Span::styled("  ✦ ", star_bright),
        Span::styled("· ", star_dim),
        Span::styled("⋆ ", star_cyan),
        Span::styled("·", star_dim),
    ];
    let short_left = vec![
        Span::styled("✦ ", star_bright),
        Span::styled("CONSUMO DE ESTA SESIÓN", title_style),
    ];

    let who = provider_identity(&card.active_provider_key);
    let pill_label = if card.active_provider_key == "auto" {
        clean(&card.active_engine, 24)
    } else {
        format!("{} {}", who.icon, provider_label(&card.active_provider_key))
    };
    let pill_accent = if card.active_provider_key == "auto" { theme::LAVENDER } else { who.color };
    let right_pill = theme::pill(pill_label, pill_accent);
    let pill_w = cells(&right_pill.content);

    let mut spans = vec![margin()];
    let full_w = spans_width(&full_left);
    let short_w = spans_width(&short_left);

    if full_w + 2 + pill_w <= card_w {
        spans.extend(full_left);
        spans.push(Span::styled(" ".repeat(card_w - full_w - pill_w), night()));
        spans.push(right_pill);
    } else if short_w + 2 + pill_w <= card_w {
        spans.extend(short_left);
        spans.push(Span::styled(" ".repeat(card_w - short_w - pill_w), night()));
        spans.push(right_pill);
    } else if short_w <= card_w {
        spans.extend(short_left);
    } else {
        spans.push(Span::styled(clip("✦ CONSUMO", card_w), title_style));
    }
    Line::from(spans)
}

fn box_border(left: char, fill: char, right: char, card_w: usize, color: Color) -> Line<'static> {
    let mid = fill.to_string().repeat(card_w.saturating_sub(2));
    Line::from(vec![margin(), Span::styled(format!("{left}{mid}{right}"), night().fg(color))])
}

fn box_divider(card_w: usize) -> Line<'static> {
    let mid = "─".repeat(card_w.saturating_sub(2));
    Line::from(vec![
        margin(),
        Span::styled("├", surface().fg(theme::LAVENDER)),
        Span::styled(mid, surface().fg(theme::BORDER)),
        Span::styled("┤", surface().fg(theme::LAVENDER)),
    ])
}

fn card_line(spans: Vec<Span<'static>>, body_w: usize, pad_x: usize) -> Line<'static> {
    let clipped = clip_spans(spans, body_w);
    let used = spans_width(&clipped);
    let rem = body_w.saturating_sub(used);
    let mut line = Vec::with_capacity(clipped.len() + 5);
    line.push(margin());
    line.push(Span::styled("│", surface().fg(theme::LAVENDER)));
    line.push(Span::styled(" ".repeat(pad_x), surface()));
    line.extend(clipped);
    if rem > 0 {
        line.push(Span::styled(" ".repeat(rem), surface()));
    }
    line.push(Span::styled(" ".repeat(pad_x), surface()));
    line.push(Span::styled("│", surface().fg(theme::LAVENDER)));
    Line::from(line)
}

fn push_col(dst: &mut Vec<Span<'static>>, spans: Vec<Span<'static>>, width: usize) {
    let clipped = clip_spans(spans, width);
    let used = spans_width(&clipped);
    dst.extend(clipped);
    if width > used {
        dst.push(Span::styled(" ".repeat(width - used), surface()));
    }
}

/// Gradient eighth-block bar for cache hit percentage (0..=10_000 bps).
fn cache_bar(bps: Option<u16>, cells_count: usize) -> Vec<Span<'static>> {
    let Some(bps) = bps else {
        return vec![Span::styled("░".repeat(cells_count), Style::new().fg(theme::FAINT).bg(theme::TRACK))];
    };
    let clamped = bps.min(10_000);
    let total_eighths = ((u32::from(clamped) * (cells_count as u32 * 8) + 5_000) / 10_000) as usize;
    let total_eighths = total_eighths.min(cells_count * 8);
    let (full, part) = (total_eighths / 8, total_eighths % 8);
    let lit = full + usize::from(part > 0);
    let bright = cache_color(clamped);
    let deep = theme::mix(bright, theme::CANVAS, 0.45);
    let tone = |i: usize| Style::new().fg(theme::mix(deep, bright, (i + 1) as f32 / lit.max(1) as f32)).bg(theme::TRACK);

    let mut spans: Vec<Span<'static>> = (0..full).map(|i| Span::styled("█", tone(i))).collect();
    if part > 0 {
        spans.push(Span::styled(EIGHTHS[part - 1], tone(full)));
    }
    if cells_count > lit {
        spans.push(Span::styled(" ".repeat(cells_count - lit), Style::new().bg(theme::TRACK)));
    }
    spans
}

fn cache_pct_label(bps: Option<u16>) -> Span<'static> {
    match bps {
        Some(bps) => {
            let pct = ((u32::from(bps.min(10_000)) + 50) / 100) as u8;
            Span::styled(format!("{pct:>3}%"), surface().fg(cache_color(bps)).add_modifier(Modifier::BOLD))
        }
        None => Span::styled("  — ", surface().fg(theme::MUTED)),
    }
}

fn cache_color(bps: u16) -> Color {
    if bps >= 6_000 {
        theme::EMERALD
    } else if bps >= 3_000 {
        theme::CYAN
    } else {
        theme::AMBER
    }
}

/// Estimates USD cost for direct API providers (`deepseek`, `anthropic-api`, `openai-api`).
/// Subscription/CLI providers (`claude`, `openai`, `agy`, `opencode`) return `CostKind::Plan`.
pub(in crate::tui) fn estimate_cost(provider: &str, model: &str, totals: &UsageTotals) -> (CostKind, bool) {
    match provider {
        "claude" | "openai" | "agy" | "opencode" => (CostKind::Plan, false),
        "deepseek" => {
            if !totals.usage.reports_tokens() {
                return (CostKind::NoData, true);
            }
            let (hit_rate, miss_rate, out_rate) = deepseek_peak_rates(model);
            let hit = totals.usage.cache_read.unwrap_or(0) as f64;
            let miss = totals
                .usage
                .cache_miss
                .or_else(|| totals.usage.input.and_then(|i| i.checked_sub(totals.usage.cache_read.unwrap_or(0))))
                .or(totals.usage.input)
                .unwrap_or(0) as f64;
            let out = totals.usage.output.unwrap_or(0) as f64;
            let usd = (hit * hit_rate + miss * miss_rate + out * out_rate) / 1_000_000.0;
            (CostKind::EstimatedUsd(usd_to_micros(usd)), true)
        }
        "anthropic-api" => {
            if !totals.usage.reports_tokens() {
                return (CostKind::NoData, false);
            }
            let (in_rate, read_rate, write_rate, out_rate) = anthropic_rates(model);
            let read = totals.usage.cache_read.unwrap_or(0);
            let write = totals.usage.cache_write.unwrap_or(0);
            let uncached = totals
                .usage
                .cache_miss
                .map(|m| m.saturating_sub(write))
                .or_else(|| totals.usage.input.map(|i| i.saturating_sub(read).saturating_sub(write)))
                .unwrap_or(0);
            let out = totals.usage.output.unwrap_or(0);
            let usd = (uncached as f64 * in_rate
                + read as f64 * read_rate
                + write as f64 * write_rate
                + out as f64 * out_rate)
                / 1_000_000.0;
            (CostKind::EstimatedUsd(usd_to_micros(usd)), false)
        }
        "openai-api" => {
            if !totals.usage.reports_tokens() {
                return (CostKind::NoData, false);
            }
            let (in_rate, read_rate, out_rate) = openai_api_rates(model);
            let read = totals.usage.cache_read.unwrap_or(0);
            let uncached = totals
                .usage
                .cache_miss
                .or_else(|| totals.usage.input.map(|i| i.saturating_sub(read)))
                .unwrap_or(0);
            let out = totals.usage.output.unwrap_or(0);
            let usd = (uncached as f64 * in_rate + read as f64 * read_rate + out as f64 * out_rate) / 1_000_000.0;
            (CostKind::EstimatedUsd(usd_to_micros(usd)), false)
        }
        _ => (CostKind::NoData, false),
    }
}

/// DeepSeek peak-hour USD per 1M tokens: `(cache_hit, cache_miss, output)`.
fn deepseek_peak_rates(model: &str) -> (f64, f64, f64) {
    match model {
        "deepseek-flash" => (0.006, 0.30, 1.20),
        _ => (0.044, 1.32, 3.96),
    }
}

/// Anthropic API estimated USD per 1M tokens: `(uncached_input, cache_read, cache_write, output)`.
fn anthropic_rates(model: &str) -> (f64, f64, f64, f64) {
    let m = model.to_ascii_lowercase();
    if m.contains("haiku") {
        (1.00, 0.10, 1.25, 5.00)
    } else if m.contains("opus") {
        (15.00, 1.50, 18.75, 75.00)
    } else {
        // Sonnet / Fable / default Anthropic tier.
        (3.00, 0.30, 3.75, 15.00)
    }
}

/// OpenAI API estimated USD per 1M tokens: `(uncached_input, cache_read, output)`.
fn openai_api_rates(model: &str) -> (f64, f64, f64) {
    let m = model.to_ascii_lowercase();
    if m.contains("nano") {
        (0.05, 0.005, 0.40)
    } else if m.contains("mini") || m.contains("luna") {
        (0.25, 0.025, 2.00)
    } else {
        (2.00, 0.20, 8.00)
    }
}

fn provider_label(name: &str) -> &str {
    match registry::get(name) {
        Some(engine) => engine.label,
        // Not an engine of AETHER's, but its usage is read from disk all the same.
        None if name == "opencode" => "OpenCode",
        None => name,
    }
}

fn provider_identity(key: &str) -> theme::Identity {
    theme::identity(registry::get(key).map_or(key, |engine| engine.identity))
}

fn detect_provider_key(engine: &str) -> String {
    let lower = engine.to_ascii_lowercase();
    for key in ["anthropic-api", "openai-api", "deepseek", "claude", "codex", "openai", "agy", "opencode"] {
        if lower.contains(key) {
            return key.to_owned();
        }
    }
    "auto".to_owned()
}

fn add_pair(pairs: &mut BTreeMap<String, (u128, u128, u64)>, provider: &str, input: u64, read: u64, calls: u64) {
    let acc = pairs.entry(provider.to_owned()).or_default();
    acc.0 = acc.0.saturating_add(u128::from(input));
    acc.1 = acc.1.saturating_add(u128::from(read));
    acc.2 = acc.2.saturating_add(calls);
}

/// Sums the (already sorted) model rows per provider; the cache rate is weighted by tokens, never a mean of rates.
fn rollup_providers(rows: &[ProviderRow], pairs: &BTreeMap<String, (u128, u128, u64)>) -> Vec<ProviderTotal> {
    let mut by_provider: BTreeMap<&str, ProviderTotal> = BTreeMap::new();
    for row in rows {
        let total = by_provider.entry(&row.provider).or_insert_with(|| ProviderTotal {
            provider: row.provider.clone(),
            models: 0,
            calls: 0,
            cache_hit_bps: None,
            cache_hit_calls: 0,
            cost: CostKind::NoData,
        });
        total.models += 1;
        total.calls = total.calls.saturating_add(row.calls);
        total.cost = merge_cost(total.cost, row.cost);
    }
    let mut totals: Vec<ProviderTotal> = by_provider.into_values().collect();
    for total in &mut totals {
        if let Some(&(input, read, calls)) = pairs.get(&total.provider) {
            total.cache_hit_calls = calls;
            total.cache_hit_bps = (calls > 0 && input > 0).then(|| pct_to_bps(read as f64 * 100.0 / input as f64));
        }
    }
    totals.sort_by(|a, b| {
        let usd = |t: &ProviderTotal| match t.cost { CostKind::EstimatedUsd(u) => u, _ => 0 };
        usd(b).cmp(&usd(a)).then_with(|| b.calls.cmp(&a.calls)).then_with(|| a.provider.cmp(&b.provider))
    });
    totals
}

/// Estimated USD wins over `Plan`, which wins over `NoData`; two estimates add up.
fn merge_cost(a: CostKind, b: CostKind) -> CostKind {
    match (a, b) {
        (CostKind::EstimatedUsd(x), CostKind::EstimatedUsd(y)) => CostKind::EstimatedUsd(x.saturating_add(y)),
        (CostKind::EstimatedUsd(x), _) | (_, CostKind::EstimatedUsd(x)) => CostKind::EstimatedUsd(x),
        (CostKind::Plan, _) | (_, CostKind::Plan) => CostKind::Plan,
        _ => CostKind::NoData,
    }
}

fn sum_metric(iter: impl Iterator<Item = Metric>) -> Option<u64> {
    let mut sum = 0u64;
    let mut any = false;
    for m in iter {
        if let Some(v) = m.amount() {
            any = true;
            sum = sum.saturating_add(v);
        }
    }
    any.then_some(sum)
}

fn usd_to_micros(usd: f64) -> u64 {
    if !usd.is_finite() || usd <= 0.0 {
        return 0;
    }
    (usd * 1_000_000.0).round() as u64
}

fn pct_to_bps(pct: f64) -> u16 {
    if !pct.is_finite() || pct <= 0.0 {
        return 0;
    }
    (pct * 100.0).round().clamp(0.0, 10_000.0) as u16
}

/// Formats micro-dollars as `$0.0042` (4 decimals under `$1`, 2 decimals from `$1` up).
pub(in crate::tui) fn fmt_usd(micros: u64) -> String {
    let usd = micros as f64 / 1_000_000.0;
    if usd == 0.0 {
        "$0.0000".to_owned()
    } else if usd < 1.0 {
        format!("${usd:.4}")
    } else {
        format!("${usd:.2}")
    }
}

/// Formats token counts compactly: `950`, `18.2k`, `1.4M`.
pub(in crate::tui) fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Formats elapsed milliseconds compactly: `840ms`, `8.4s`, `2m 14s`.
pub(in crate::tui) fn fmt_elapsed(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1_000.0)
    } else {
        let secs = ms / 1_000;
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

fn fmt_calls(calls: u64) -> String {
    if calls == 1 { "1 llamada".to_owned() } else { format!("{calls} llamadas") }
}

fn night() -> Style {
    Style::new().bg(NIGHT)
}

fn surface() -> Style {
    Style::new().bg(theme::SURFACE)
}

fn margin() -> Span<'static> {
    Span::styled(" ".repeat(MARGIN), night())
}

fn cells(text: &str) -> usize {
    Line::from(text).width()
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| cells(&s.content)).sum()
}

fn pad_right(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(cells(text))))
}

fn clip(text: &str, width: usize) -> String {
    if cells(text) <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let next = format!("{out}{ch}");
        if cells(&next) + 1 > width {
            break;
        }
        out = next;
    }
    if width == 0 { out } else { format!("{out}…") }
}

fn clip_spans(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut used = 0usize;
    for span in spans {
        if used >= width {
            break;
        }
        let w = cells(&span.content);
        if used + w <= width {
            used += w;
            out.push(span);
        } else {
            let cut = clip(&span.content, width - used);
            out.push(Span::styled(cut, span.style));
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::usage::Usage;

    fn rendered_text(card: &UsageCard, width: usize) -> String {
        render(card, width)
            .into_iter()
            .map(|l| l.spans.into_iter().map(|s| s.content.into_owned()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn empty_session_shows_clean_empty_state_without_inventing_zeros() {
        let card = UsageCard::build(&[], &[], "Proveedor: auto (responde agy) · modelo: gemini");
        assert_eq!(card.total_calls, 0);
        assert_eq!(card.total_usd_micros, None);
        assert_eq!(card.global_cache_hit_bps, None);
        let text = rendered_text(&card, 80);
        assert!(text.contains("CONSUMO DE ESTA SESIÓN"), "{text}");
        assert!(text.contains("Sin llamadas registradas en esta sesión todavía."), "{text}");
        assert!(card.provider_totals.is_empty());
        assert!(!text.contains("CUOTAS CONOCIDAS"), "the quota section is gone: {text}");
        assert!(!text.contains("RESUMEN POR PROVEEDOR"), "no rollup without calls: {text}");
        assert!(!text.contains("$0.0000"), "never invent a zero dollar spend: {text}");
    }

    #[test]
    fn deepseek_spend_and_unified_usage_merge_without_duplication() {
        let spend = [(
            "deepseek-flash".to_owned(),
            AetherSpend { calls: 2, input: 4_000, output: 600, cache_hit: 3_000, est_usd: 0.001_038 },
        )];
        let mut ds_totals = UsageTotals::default();
        ds_totals.add(&Usage {
            input: Some(2_000),
            output: Some(300),
            cache_read: Some(1_500),
            cache_miss: Some(500),
            elapsed_ms: Some(1_200),
            ..Usage::default()
        });
        ds_totals.add(&Usage {
            input: Some(2_000),
            output: Some(300),
            cache_read: Some(1_500),
            cache_miss: Some(500),
            elapsed_ms: Some(1_300),
            ..Usage::default()
        });
        let providers = [ProviderUsage {
            provider: "deepseek".into(),
            model: "deepseek-flash".into(),
            totals: ds_totals,
        }];
        let card = UsageCard::build(&spend, &providers, "Proveedor: deepseek · modelo: deepseek-flash");
        assert_eq!(card.rows.len(), 1, "merged into one row, never duplicated");
        assert_eq!(card.rows[0].calls, 2);
        assert_eq!(card.rows[0].cost, CostKind::EstimatedUsd(1_038));
        assert_eq!(card.rows[0].cache_hit_bps, Some(7_500));
        assert_eq!(card.global_cache_hit_bps, Some(7_500));
        let text = rendered_text(&card, 80);
        assert!(text.contains("≈ $0.0010"), "{text}");
        assert!(text.contains("75%"), "{text}");
        assert!(text.contains("2.5s"), "{text}");
    }

    #[test]
    fn multi_provider_card_estimates_api_spend_marks_cli_as_plan_and_weights_cache_hit() {
        let mut anthropic = UsageTotals::default();
        anthropic.add(&Usage {
            input: Some(10_000),
            output: Some(1_000),
            cache_read: Some(8_000),
            cache_write: Some(1_000),
            cache_miss: Some(2_000),
            elapsed_ms: Some(2_400),
        });
        let mut openai = UsageTotals::default();
        openai.add(&Usage {
            input: Some(4_000),
            output: Some(500),
            cache_read: Some(2_000),
            cache_miss: Some(2_000),
            elapsed_ms: Some(1_100),
            ..Usage::default()
        });
        let mut agy = UsageTotals::default();
        agy.add(&Usage { output: Some(400), elapsed_ms: Some(800), ..Usage::default() });

        let providers = [
            ProviderUsage { provider: "anthropic-api".into(), model: "claude-sonnet-5-5".into(), totals: anthropic },
            ProviderUsage { provider: "openai-api".into(), model: "gpt-6.2-sol".into(), totals: openai },
            ProviderUsage { provider: "agy".into(), model: "gemini-4-neon-medium".into(), totals: agy },
        ];
        let card = UsageCard::build(&[], &providers, "Proveedor: anthropic-api");
        assert_eq!(card.rows.len(), 3);
        // Anthropic API is most expensive -> sorted first.
        assert_eq!(card.rows[0].provider, "anthropic-api");
        assert!(matches!(card.rows[0].cost, CostKind::EstimatedUsd(u) if u > 0));
        assert_eq!(card.rows[1].provider, "openai-api");
        assert!(matches!(card.rows[1].cost, CostKind::EstimatedUsd(u) if u > 0));
        assert_eq!(card.rows[2].provider, "agy");
        assert_eq!(card.rows[2].cost, CostKind::Plan);
        // Weighted global cache hit: (8000 + 2000) / (10000 + 4000) = 71.43% -> 7143 bps.
        assert_eq!(card.global_cache_hit_bps, Some(7_143));
        assert_eq!(card.provider_totals.len(), 3);

        let wide = rendered_text(&card, 84);
        assert!(wide.contains("Anthropic API"), "{wide}");
        assert!(wide.contains("OpenAI API"), "{wide}");
        assert!(wide.contains("AGY"), "{wide}");
        assert!(wide.contains("plan"), "{wide}");
        assert!(wide.contains("71%"), "{wide}");
        assert!(wide.contains("RESUMEN POR PROVEEDOR"), "{wide}");
        assert!(!wide.contains("CUOTAS CONOCIDAS"), "{wide}");

        // Narrow terminal renders cleanly without panic or overflow.
        let narrow_lines = render(&card, 40);
        assert!(!narrow_lines.is_empty());
        for line in &narrow_lines {
            assert!(line.width() <= 41, "line exceeded narrow width: {}", line.width());
        }

        // Wide chat panel fills the full available inner width instead of capping at 82 cells.
        let wide_lines = render(&card, 128);
        assert_eq!(wide_lines[1].width(), 129, "top border should span full inner width + 1 margin");
    }

    #[test]
    fn provider_rollup_sums_models_weights_cache_by_tokens_and_prices_each_provider() {
        let usage = |input, read, output| Usage {
            input: Some(input),
            output: Some(output),
            cache_read: Some(read),
            cache_miss: Some(input - read),
            ..Usage::default()
        };
        let mut flash = UsageTotals::default();
        flash.add(&usage(1_000, 900, 100));
        let mut pro = UsageTotals::default();
        pro.add(&usage(3_000, 300, 100));
        pro.add(&usage(1_000, 100, 100));
        let mut agy = UsageTotals::default();
        agy.add(&Usage { output: Some(400), ..Usage::default() });
        let providers = [
            ProviderUsage { provider: "deepseek".into(), model: "deepseek-flash".into(), totals: flash },
            ProviderUsage { provider: "deepseek".into(), model: "deepseek-v4-pro".into(), totals: pro },
            ProviderUsage { provider: "agy".into(), model: "gemini-4-neon-medium".into(), totals: agy },
        ];
        let card = UsageCard::build(&[], &providers, "Proveedor: deepseek");

        assert_eq!(card.rows.len(), 3, "the per-model rows stay");
        assert_eq!(card.provider_totals.len(), 2);
        let ds = &card.provider_totals[0];
        assert_eq!((ds.provider.as_str(), ds.models, ds.calls), ("deepseek", 2, 3));
        // Token-weighted over both models: (900 + 400) / (1000 + 4000) = 26%, not the 50% mean of the two rates.
        assert_eq!(ds.cache_hit_bps, Some(2_600));
        assert_eq!(ds.cache_hit_calls, 3);
        let row_sum: u64 = card
            .rows
            .iter()
            .filter(|r| r.provider == "deepseek")
            .map(|r| match r.cost {
                CostKind::EstimatedUsd(u) => u,
                _ => 0,
            })
            .sum();
        assert!(row_sum > 0);
        assert_eq!(ds.cost, CostKind::EstimatedUsd(row_sum));
        let agy = &card.provider_totals[1];
        assert_eq!((agy.provider.as_str(), agy.models, agy.calls), ("agy", 1, 1));
        assert_eq!(agy.cache_hit_bps, None, "no paired counts is a dash, never 0%");
        assert_eq!(agy.cost, CostKind::Plan);
        assert_eq!(card.global_cache_hit_bps, ds.cache_hit_bps, "the only provider with pairs sets the global rate");

        for width in [128, 84, 40] {
            let text = rendered_text(&card, width);
            assert!(text.contains("RESUMEN POR PROVEEDOR"), "{width}: {text}");
            assert!(text.contains("2 modelos"), "{width}: {text}");
            assert!(text.contains("26%"), "{width}: {text}");
            assert!(!text.contains("CUOTAS CONOCIDAS"), "{width}: {text}");
            for line in render(&card, width) {
                assert!(line.width() <= width + 1, "{width}: line exceeded the card: {}", line.width());
            }
        }
        let summary: Vec<String> = rendered_text(&card, 84)
            .lines()
            .skip_while(|l| !l.contains("RESUMEN POR PROVEEDOR"))
            .map(str::to_owned)
            .collect();
        assert!(summary.iter().any(|l| l.contains("DeepSeek") && l.contains("≈ $")), "{summary:?}");
        assert!(summary.iter().any(|l| l.contains("AGY") && l.contains("plan")), "{summary:?}");
    }

    #[test]
    fn partial_coverage_and_overflow_are_disclosed_and_formatting_is_compact() {
        let mut t = UsageTotals::default();
        t.add(&Usage { input: Some(100), output: Some(u64::MAX), cache_read: Some(20), elapsed_ms: Some(500), ..Usage::default() });
        t.add(&Usage { output: Some(1), cache_read: Some(99), ..Usage::default() });
        let providers = [ProviderUsage { provider: "deepseek".into(), model: "deepseek-flash".into(), totals: t }];
        let card = UsageCard::build(&[], &providers, "x");
        assert_eq!(card.rows[0].output, Metric::Overflowed);
        assert_eq!(card.rows[0].cache_hit_bps, Some(2_000));
        assert_eq!(card.rows[0].cache_hit_calls, 1);
        let text = rendered_text(&card, 80);
        assert!(text.contains("out: desbordado"), "{text}");
        assert!(text.contains("1/2 pares"), "{text}");
        assert!(text.contains("20%"), "{text}");
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(18_200), "18.2k");
        assert_eq!(fmt_tokens(1_450_000), "1.4M");
        assert_eq!(fmt_elapsed(840), "840ms");
        assert_eq!(fmt_elapsed(8_420), "8.4s");
        assert_eq!(fmt_elapsed(134_000), "2m 14s");
    }
}

#[cfg(test)]
mod registry_pins {
    use super::*;

    #[test]
    fn the_gemini_api_row_does_not_wear_agy() {
        assert_ne!(provider_identity("gemini"), theme::identity("agy"), "the Gemini API row is not Antigravity");
        assert_eq!(provider_identity("agy"), theme::identity("agy"));
    }

    #[test]
    fn the_label_and_the_identity_of_every_provider_are_what_they_were() {
        let labels = [("auto", "auto"), ("claude", "Claude"), ("openai", "Codex"), ("deepseek", "DeepSeek"), ("agy", "AGY"), ("anthropic-api", "Anthropic API"), ("openai-api", "OpenAI API"), ("opencode", "OpenCode")];
        for (id, label) in labels { assert_eq!(provider_label(id), label, "{id}"); }
        for id in ["", "codex", "AUTO", "Claude", "anthropic", "x"] { assert_eq!(provider_label(id), id, "{id}"); }
        for (id, wears) in [("anthropic-api", "claude"), ("openai-api", "openai"), ("auto", "auto"), ("claude", "claude"), ("openai", "openai"), ("deepseek", "deepseek"), ("agy", "agy"), ("codex", "codex"), ("opencode", "opencode"), ("x", "x")] {
            assert_eq!(provider_identity(id), theme::identity(wears), "{id}");
        }
    }
}
