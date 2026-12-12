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

impl Strip {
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
            } else if job.update.detail != update.detail {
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
        let Some(job) = self.jobs.get(self.open.unwrap_or(0)).filter(|_| room > 0) else { return vec![] };
        let u = &job.update;
        let attention = matches!(u.phase, Phase::Failed | Phase::Prompt(_));
        let accent = if attention { theme::AMBER } else { LAVENDER };
        let lit = base().fg(accent).add_modifier(Modifier::BOLD);
        let quiet = base().fg(MUTED);
        let glyph = if attention { "◆" } else { spinner(self.frame) };
        let arrow = if self.open.is_some() { "▾" } else { "▸" };
        let extra = if self.jobs.len() > 1 { format!(" +{}", self.jobs.len() - 1) } else { String::new() };
        let clock = if attention || width < 52 { String::new() } else { format!("  {}", elapsed(job.since.elapsed().as_secs())) };
        let hint = format!("{extra}{clock}  {arrow} Alt+M");
        let name = if u.project.starts_with("integrator:") { String::new() } else { format!("{} · ", tool_cell_clip(&clean(base_name(&u.project), 60), width / 4)) };
        let title = format!("{name}{}", u.title);
        let head = format!("{title} · {}", u.detail);
        let space = width.saturating_sub(MARGIN + 2 + cells(&hint));
        let split = room >= 2 && (self.open.is_some() || cells(&head) > space);
        let mut lines = vec![Line::from(vec![margin(), Span::styled(format!("{glyph} "), lit),
            Span::styled(tool_cell_clip(if split { &title } else { &head }, space), lit), Span::styled(hint, quiet)])];
        let line = |text: &str, style| Line::from(vec![margin(), Span::styled("│ ", base().fg(accent)),
            Span::styled(tool_cell_clip(text, width.saturating_sub(3)), style)]);
        let Some(i) = self.open.filter(|_| room >= 2) else {
            if split { lines.push(line(&u.detail, quiet)); }
            return lines;
        };
        let close = if u.phase == Phase::Failed { "cerrar" } else if i + 1 < self.jobs.len() { "siguiente" } else { "plegar" };
        let action = match &u.phase {
            Phase::Prompt(id) => format!("Alt+R  /integrator-prompt {id}"),
            Phase::Failed => "Alt+R  Preparar consulta".into(),
            _ => format!("Proyecto {}/{}", i + 1, self.jobs.len()),
        };
        if room >= 3 {
            for step in job.steps.iter().skip(job.steps.len().saturating_sub(room - 3)) {
                lines.push(line(step, quiet));
            }
            lines.push(line(&u.detail, base().fg(TEXT)));
        }
        lines.push(line(&format!("{action}   ·   Alt+M {close}"), base().fg(accent)));
        lines
    }
}
