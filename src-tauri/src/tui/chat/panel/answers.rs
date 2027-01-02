//! Receipt-bound presentation and non-executing text alternatives.
use super::*;

#[derive(Default)]
pub(super) struct Origins {
    models: Vec<String>,
    quotes: VecDeque<(String, u64)>,
    pending: Option<(String, Option<String>)>,
    pub(super) partial: bool,
    pub(super) compactions: usize,
}

impl Origins {
    pub(super) fn reset_turn(&mut self) {
        self.pending = None;
        self.partial = false;
    }
}

impl Panel {
    pub(in crate::tui) fn model_sequence(&self) -> &[String] {
        &self.origins.models
    }

    pub(super) fn record_origin(&mut self, model: &str, effort: Option<&str>, status: &str) {
        if !crate::assistant::valid_model(model) || model == "unknown" {
            self.origins.pending = None;
            return;
        }
        let origins = &mut self.origins;
        if origins.models.last().is_none_or(|m| m != model) {
            if let Some(previous) = origins.models.last() {
                let partial = if origins.partial && !status.contains("parcial") { " · parcial" } else { "" };
                self.log.push_background(Entry::Notice(format!("── {previous} → {model} · {status}{partial}")));
            }
            if origins.models.len() >= super::super::MAX_ENTRIES { origins.models.remove(0); }
            origins.models.push(model.into());
        }
        origins.pending = Some((model.into(), effort.map(|s| crate::assistant::clean(s, 24))));
    }

    pub(super) fn mark_response(&mut self, elapsed_ms: Option<u64>) {
        let Some(index) = self.log.entries.len().checked_sub(1) else { return };
        let (model, effort) = self.origins.pending.take().map(|(m, e)| (Some(m), e)).unwrap_or_default();
        self.log.annotate_answer(index, model, effort, elapsed_ms);
    }

    pub(in crate::tui) fn alternative(&mut self, text: String) {
        if self.busy() || !self.queue.is_empty() {
            self.note = Some(BUSY_NOTE.into());
        } else if self.question_waits() || self.launch_selection().is_some() {
            self.note = Some("Resuelve la pregunta pendiente antes de regenerar.".into());
        } else if let Some(engine) = self.engine.clone() {
            self.start(engine, "regenerando", move |engine| {
                let (answer, model) = engine.alternative(&text)?;
                Ok(Finished { effect: Some(Effect::Alternative(answer, model)), ..Finished::default() })
            });
        } else {
            self.note = Some("Sin chat no hay motor para regenerar.".into());
        }
    }

    /// Select a single rendered final answer, never a confirmation, an unfinished draft or a tool.
    pub(in crate::tui) fn selected_response(&self, selection: &mut crate::tui::selection::Selection) -> Option<String> {
        let rows = self.rendered_rows();
        let count = rows.len();
        selection.refresh(rows);
        let (first, last) = selection.transcript_range()?;
        let cache = self.rendered.borrow();
        let block = cache.as_ref()?.2.answers.iter().find(|block| {
            let start = count.saturating_sub(block.up + 1);
            first >= start && last < start + block.rows
        })?;
        match self.log.entries.get(block.index)? {
            Entry::Aether { text, is_final: true } => Some(text.clone()),
            _ => None,
        }
    }

    pub(in crate::tui) fn remember_quote(&mut self, quote: &str, response: &str) {
        let quotes = &mut self.origins.quotes;
        if quotes.len() == super::super::MAX_ENTRIES { quotes.pop_front(); }
        quotes.push_back((quote.to_owned(), crate::aether::history_window::turn_key(false, response)));
    }

    pub(in crate::tui) fn jump_quote(&mut self, quote: Option<&str>) {
        let sent = self.log.entries.iter().rev().find_map(|entry| {
            let Entry::User(sent) = entry else { return None };
            let (prefix, _) = sent.text.split_once("\n\n")?;
            Some(prefix.strip_prefix("> ")?.replace("\n> ", "\n"))
        });
        let Some(passage) = quote.or(sent.as_deref()) else {
            self.tell_transient("No hay una cita en esta conversación.".into());
            return;
        };
        let source = self.origins.quotes.iter().rev().find(|(q, _)| q == passage).map(|(_, key)| *key);
        self.rendered_rows();
        let needle = passage.trim().trim_end_matches('…').split_whitespace().collect::<Vec<_>>().join(" ");
        if needle.is_empty() { return; }
        let mut matched = None;
        if let Some((_, _, noted)) = self.rendered.borrow().as_ref() {
            for block in &noted.answers {
                let Some(Entry::Aether { text, .. }) = self.log.entries.get(block.index) else { continue };
                if source.map_or_else(|| text.split_whitespace().collect::<Vec<_>>().join(" ").contains(&needle),
                    |key| crate::aether::history_window::turn_key(false, text) == key) {
                    if matched.is_some() {
                        self.note = Some("La cita aparece en varias respuestas. Usa la búsqueda.".into());
                        return;
                    }
                    matched = Some(block.up);
                }
            }
        }
        if let Some(up) = matched {
            self.scroll.set(up.saturating_add(1).saturating_sub(self.clear_rows()).min(self.max_scroll()));
        } else {
            self.note = Some("No encontré la cita en esta conversación.".into());
        }
    }

    /// A click on the «Copiar» of a block of code (chat-mejoras S2), at column `x` of row `row` of the drawn
    /// conversation: that block alone goes to the loop as `Request::Copy`, the note says how much it was and its header
    /// says it was copied until another one is. False when the click is on no such offer.
    pub(in crate::tui) fn copy_block(&mut self, (x, row): (usize, usize)) -> bool {
        if self.find.is_some() { return false; }
        let rows = self.rendered_rows();
        let spot = self.rendered.borrow().as_ref().and_then(|(_, _, noted)| noted.codes.iter().find(|spot| spot.up + row + 1 == rows.len()).copied());
        let Some(spot) = spot else { return false };
        let done = self.log.details.copied == Some((spot.index, spot.block));
        let Some((at, width)) = rows.get(row).cloned().and_then(|mut line| super::super::offer_copy(&mut line, done)) else { return false };
        if !(at..at + width).contains(&x) { return false; }
        let Some(Entry::Aether { text, .. }) = self.log.entries.get(spot.index) else { return false };
        let Some(code) = super::super::named_blocks(text).into_iter().nth(spot.block) else { return false };
        let lines = code.lines().count();
        self.note = Some(format!("Copiando ese bloque de código ({lines} {}).", if lines == 1 { "línea" } else { "líneas" }));
        self.requests.push(Request::Copy(code));
        self.log.details.copied = Some((spot.index, spot.block));
        true
    }

    pub(in crate::tui) fn fold_user(&mut self, click: Option<(usize, usize)>) -> bool {
        if self.find.is_some() { return false; }
        let n = self.rendered_rows().len();
        let below = self.scroll.get();
        let (height, clear) = (self.view.get().1, self.clear_rows());
        let fold = self.rendered.borrow().as_ref().and_then(|(_, _, noted)| {
            let folds = || noted.user_folds.iter();
            if let Some((x, row)) = click {
                folds().find(|f| f.up + row + 1 == n && (f.x..f.x + f.width).contains(&x))
            } else {
                // The key is for what the user wrote or is asked, before what a job left.
                let words = |f: &super::super::UserFold| !matches!(self.log.entries.get(f.index), Some(Entry::Receipt(_)));
                let seen = |f: &super::super::UserFold| (below..below + height).contains(&f.up);
                folds().find(|f| seen(f) && words(f)).or_else(|| folds().find(|f| seen(f))).or_else(|| folds().find(|f| words(f)))
            }.copied()
        });
        let Some(fold) = fold else { return false };
        if !self.log.toggle_user_fold(fold.index) { return false; }
        let end = n.saturating_sub(below).max(clear);
        self.rendered.take();
        let new_len = self.rendered_rows().len();
        self.scroll.set(new_len.saturating_sub(end).min(self.max_scroll()));
        true
    }
}
