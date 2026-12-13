//! Compact mission timeline. Its minute/second bucket is part of the layout key.
use super::{base, cells, last, margin, theme, tool_ui_text};
use crate::aether::mission_card::{MissionCard, Phase};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

impl MissionCard {
    pub(super) fn lines(&self, inner: usize) -> Vec<Line<'static>> {
        let width = inner.saturating_sub(2).max(1);
        let mut lines = Vec::new();
        let mut section = |text: &str, style| {
            for line in last::wrap(text, width) {
                lines.push(Line::from(vec![
                    margin(), Span::styled("▌ ", base().fg(theme::LAVENDER)), Span::styled(line, style),
                ]));
            }
        };
        let title = format!("✦ {}", self.name);
        let observed = self.observed_model.is_some() || self.observed_effort.is_some();
        let (model, effort) = if observed { (&self.observed_model, &self.observed_effort) }
            else { (&self.chosen_model, &self.chosen_effort) };
        let mut detail = format!("{} · {} · {}", self.program, model.as_deref().unwrap_or("sin datos"), effort.as_deref().unwrap_or("sin datos"));
        if !observed && (model.is_some() || effort.is_some()) { detail.push_str(" · elegido"); }
        let accent = base().fg(theme::LAVENDER).add_modifier(Modifier::BOLD);
        if cells(&title) + 3 + cells(&detail) <= width {
            section(&format!("{title}   {detail}"), accent);
        } else {
            section(&title, accent);
            section(&detail, base().fg(theme::TEXT));
        }
        let mut timeline = String::new();
        for (phase, label) in [(Phase::Launched, "lanzada"), (Phase::Started, "arrancó"),
            (Phase::Working, "trabajando"), (Phase::Verifying, "verificando"), (Phase::Ready, "lista")] {
            let mark = if phase == self.phase { "● " } else { "" };
            let link = if phase <= self.phase { " ━━ " } else { " ── " };
            if !timeline.is_empty() {
                if cells(&timeline) + cells(link) + cells(mark) + cells(label) > width {
                    section(&timeline, base().fg(theme::CYAN));
                    timeline.clear();
                } else { timeline.push_str(link); }
            }
            timeline.push_str(mark);
            timeline.push_str(label);
        }
        section(&timeline, base().fg(theme::CYAN));
        let count = |v: Option<usize>, noun: &str| match v {
            Some(1) => format!("1 {noun}"),
            Some(n) => format!("{n} {noun}s"),
            None => format!("{noun}s: sin datos"),
        };
        let secs = self.age_at_ms.saturating_sub(self.started_ms) / 1_000;
        let age = if secs < 60 { format!("{secs} s") } else if secs < 3600 { format!("{} min", secs / 60) } else { format!("{} h", secs / 3600) };
        let footer = format!("{} · {} · hace {age}", count(self.subagents, "subagente"), count(self.commits, "commit"));
        if cells(&footer) <= width {
            section(&footer, base().fg(theme::NEUTRAL));
        } else {
            section(&format!("{} · {}", count(self.subagents, "subagente"), count(self.commits, "commit")), base().fg(theme::NEUTRAL));
            section(&format!("hace {age}"), base().fg(theme::NEUTRAL));
        }
        if let Some(warning) = &self.warning { section(&tool_ui_text(warning, 240), base().fg(theme::AMBER)); }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::AetherEvent;
    #[test]
    fn renders_observed_mission_and_unknowns_without_inventing_progress() {
        let card = MissionCard { id: "mission-17".into(), name: "revisar transcripción".into(), program: "codex".into(), chosen_model: Some("gpt-6.3-astra".into()), chosen_effort: Some("ultra".into()), observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 1_000, age_at_ms: 9_000, subagents: None, commits: None, warning: None };
        let lines = card.lines(48);
        assert!(lines.iter().all(|line| line.width() <= 48 + super::super::MARGIN));
        let text = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("revisar transcripción"));
        assert!(text.contains("codex · gpt-6.3-astra · ultra · elegido"));
        assert!(text.contains("● lanzada"));
        for label in ["arrancó", "trabajando", "verificando", "lista"] { assert!(text.contains(label)); }
        assert!(text.contains("sin datos"));
        assert!(text.contains("hace 8 s"));
        assert!(!text.contains("● trabajando"));
    }

    #[test]
    fn log_updates_only_the_exact_mission_id_and_keeps_unrelated_prose() {
        let card = MissionCard { id: "m-1".into(), name: "launch".into(), program: "codex".into(), chosen_model: None, chosen_effort: None, observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 10, age_at_ms: 10, subagents: None, commits: None, warning: None };
        let mut log = super::super::Log::default();
        log.apply(&AetherEvent::Say { text: "La misión m-1 usa una ruta del usuario.".into(), is_final: true });
        log.apply_mission_card(card.clone(), true);
        log.expect_launch_echo("m-1", "Hecho. Creé el worktree cielo".into());
        log.apply(&AetherEvent::Say { text: "Hecho. Creé el worktree cielo".into(), is_final: true });
        assert_eq!(log.entries().count(), 2);
        let mut updated = card;
        updated.phase = Phase::Working;
        updated.subagents = Some(2);
        log.apply_mission_card(updated.clone(), false);
        assert_eq!(log.entries().filter(|e| matches!(e, super::super::Entry::MissionCard(_))).count(), 1);
        assert!(log.entries().any(|e| matches!(e, super::super::Entry::Aether { text, .. } if text.contains("ruta del usuario"))));
        assert!(log.entries().any(|e| matches!(e, super::super::Entry::MissionCard(c) if c.id == "m-1" && c.phase == Phase::Working && c.subagents == Some(2))));
        log.clear();
        assert!(!log.apply_mission_card(updated, false));
    }
}
