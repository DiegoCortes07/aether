//! Live work belongs to the composer, not to the scrolling transcript or the current model turn.
use super::*;
use crate::aether::merge_activity::{Phase, Update};
use crate::assistant::{base_name, clean};
use std::time::Instant;

#[derive(Default)]
pub(in crate::tui) struct Strip {
    jobs: Vec<Job>,
    open: Option<usize>,
    frame: usize,
}

struct Job {
    update: Update,
    since: Instant,
    steps: VecDeque<String>,
}

/// Whether two details are the same step seen at different times: only a count of seconds («20 s») tells them apart.
fn same_step(old: &str, new: &str) -> bool {
    fn untimed(text: &str) -> Vec<&str> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let is_seconds = |at: usize| words[at].bytes().all(|b| b.is_ascii_digit())
            && words.get(at + 1).is_some_and(|unit| unit.trim_end_matches([')', ',', '.']) == "s");
        (0..words.len()).filter(|at| !is_seconds(*at)).map(|at| words[at]).collect()
    }
    untimed(old) == untimed(new)
}

impl Strip {
    pub(in crate::tui) fn active(&self) -> bool { !self.jobs.is_empty() }

    pub(in crate::tui) fn update(&mut self, update: Update) {
        let index = self.jobs.iter().position(|j| j.update.project == update.project);
        if update.phase == Phase::Done {
            if let Some(i) = index { self.remove(i); }
            return;
        }
        let attention = matches!(update.phase, Phase::Failed | Phase::Prompt(_));
        let i = if let Some(i) = index {
            let job = &mut self.jobs[i];
            if job.update.phase == Phase::Failed {
                job.steps.clear();
                job.since = Instant::now();
            } else if !same_step(&job.update.detail, &update.detail) {
                if job.steps.len() == 6 { job.steps.pop_front(); }
                job.steps.push_back(std::mem::take(&mut job.update.detail));
            }
            let changed = job.update.phase != update.phase;
            job.update = update;
            if !changed { return; }
            i
        } else {
            self.jobs.push(Job { update, since: Instant::now(), steps: VecDeque::new() });
            self.jobs.len() - 1
        };
        if attention { self.open = Some(i); }
    }

    fn remove(&mut self, i: usize) {
        self.jobs.remove(i);
        self.open = match self.open {
            Some(j) if j == i => self.jobs.iter().position(|j| matches!(j.update.phase, Phase::Failed | Phase::Prompt(_))),
            Some(j) if j > i => Some(j - 1),
            other => other,
        };
    }

    pub(in crate::tui) fn toggle(&mut self) {
        match self.open {
            Some(i) if self.jobs[i].update.phase == Phase::Failed => self.remove(i),
            Some(i) => self.open = (i + 1 < self.jobs.len()).then_some(i + 1),
            None if !self.jobs.is_empty() => self.open = Some(0),
            None => {}
        }
    }

    pub(in crate::tui) fn draft(&self) -> Option<String> {
        let u = &self.jobs.get(self.open?)?.update;
        match &u.phase {
            Phase::Prompt(id) => Some(format!("/integrator-prompt {id}")),
            Phase::Failed => Some(format!("Revisa «{}» ({}) y propón cómo continuar sin cambiar nada.", u.title, clean(base_name(&u.project), 60))),
            _ => None,
        }
    }

    pub(super) fn animate(&mut self) -> bool {
        let Some(job) = self.jobs.get(self.open.unwrap_or(0)) else { return false };
        if matches!(job.update.phase, Phase::Failed | Phase::Prompt(_)) { return false; }
        let frame = (job.since.elapsed().as_millis() / 150) as usize;
        std::mem::replace(&mut self.frame, frame) != frame
    }

    pub(super) fn watch(&mut self, engine: &crate::aether::Aether, log: &mut Log) -> bool {
        let mut changed = false;
        for i in (0..self.jobs.len()).rev() {
            let Phase::Watching(id) = &self.jobs[i].update.phase else { continue };
            if let Some((text, failed)) = engine.resolution_end(id) {
                log.apply(&AetherEvent::IntegratorResult { text: text.clone() });
                let project = self.jobs[i].update.project.clone();
                self.update(Update { project, title: "Resolución detenida".into(), detail: text,
                    phase: if failed { Phase::Failed } else { Phase::Done } });
                changed = true;
            }
        }
        changed
    }

    pub(super) fn lines(&self, width: usize, room: usize) -> Vec<Line<'static>> {
        let index = self.open.unwrap_or(0);
        let Some(job) = self.jobs.get(index).filter(|_| room > 0 && width > 0) else { return vec![] };
        let u = &job.update;
        let attention = matches!(u.phase, Phase::Failed | Phase::Prompt(_));
        let accent = if attention { theme::AMBER } else { LAVENDER };
        let lit = base().fg(accent).add_modifier(Modifier::BOLD);
        let quiet = base().fg(MUTED);
        let glyph = if attention { "◆" } else { spinner(self.frame) };
        let expanded = self.open.is_some();
        let extra = if self.jobs.len() > 1 { format!(" +{}", self.jobs.len() - 1) } else { String::new() };
        let status = match &u.phase {
            Phase::Failed => " · Detenida",
            Phase::Prompt(_) => " · Tu respuesta",
            _ => "",
        };
        let mut title = format!("{glyph} {}{status}", u.title);
        // The target and real branch counter precede optional project context.
        let project = (!u.project.starts_with("integrator:")).then(|| clean(base_name(&u.project), 60));
        if room >= 2 && width >= 64 {
            if let Some(project) = &project { title.push_str(&format!(" · {project}")); }
        }
        if room == 1 { title.push_str(&format!(" · {}", u.detail)); }
        let hint = if attention { format!("{extra}  Alt+R · ←") }
            else if expanded { format!("{extra}  ←") } else { format!("{extra}  ← abrir") };
        let indent = tool_cell_clip(" ", width.min(MARGIN));
        let available = width.saturating_sub(cells(&indent) + 2);
        let hint = tool_cell_clip(&hint, available);
        let title = tool_cell_clip(&title, available.saturating_sub(cells(&hint)));
        let pad = " ".repeat(available.saturating_sub(cells(&title) + cells(&hint)));
        let edge = tool_cell_clip(if expanded { "╭ " } else { "▸ " }, width.saturating_sub(cells(&indent)));
        let mut lines = vec![Line::from(vec![Span::styled(indent.clone(), base()), Span::styled(edge, lit),
            Span::styled(title, lit), Span::styled(pad, base()), Span::styled(hint, quiet)])];
        let line = |edge: &str, text: &str, style| {
            let edge = tool_cell_clip(edge, width.saturating_sub(cells(&indent)));
            Line::from(vec![Span::styled(indent.clone(), base()), Span::styled(edge.clone(), base().fg(accent)),
                Span::styled(tool_cell_clip(text, width.saturating_sub(cells(&indent) + cells(&edge))), style)])
        };
        if room >= 2 {
            let detail = match &u.phase {
                Phase::Prompt(id) if room == 2 => format!("Alt+R /integrator-prompt {id} · {}", u.detail),
                _ => u.detail.clone(),
            };
            lines.push(line(if expanded && room == 2 { "╰ " } else { "│ " }, &detail, base().fg(TEXT)));
        }
        if !expanded || room < 3 { return lines; }
        // History is a quiet trail, not proof that these steps passed. The active
        // phase always keeps its own row, even with only two rows available.
        for step in job.steps.iter().skip(job.steps.len().saturating_sub(room - 3)) {
            lines.push(line("│ ", &format!("· {step}"), quiet));
        }
        let close = if u.phase == Phase::Failed { "cerrar" } else if index + 1 < self.jobs.len() { "siguiente" } else { "plegar" };
        let action = match &u.phase {
            Phase::Prompt(id) => format!("Alt+R  /integrator-prompt {id}"),
            Phase::Failed => "Alt+R  Preparar consulta".into(),
            _ => format!("{} · {}", project.as_deref().unwrap_or("Resolución"), elapsed(job.since.elapsed().as_secs())),
        };
        let group = if self.jobs.len() > 1 { format!(" · Proyecto {}/{}", index + 1, self.jobs.len()) } else { String::new() };
        lines.push(line("╰ ", &format!("← {close} · {action}{group}"), base().fg(accent)));
        lines
    }
}
