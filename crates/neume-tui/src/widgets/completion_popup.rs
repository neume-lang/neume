//! Contextual package-completion menu.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::app::App;
use crate::theme::Role;
use neume_app::completion::ApplicabilityRecord;

/// Render package-authored, sort-aware completion metadata.
pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let popup = centre(area, 88, 18);
    frame.render_widget(Clear, popup);
    let theme = &app.theme;
    let selected = app.source_completion.selected();
    let mut lines = app
        .source_completion
        .response()
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let marker = if index == selected { "▶" } else { " " };
            let applicability = match &item.applicability {
                ApplicabilityRecord::Applicable => "applicable".to_owned(),
                ApplicabilityRecord::RequiresBridge { from, to } => {
                    format!("requires bridge {from} → {to}")
                }
            };
            Line::from(vec![
                Span::styled(
                    format!("{marker} {}  ", item.key),
                    if index == selected {
                        theme.style(Role::Playing)
                    } else {
                        theme.style(Role::Foreground)
                    },
                ),
                Span::styled(
                    format!("{} · {applicability}", item.kind),
                    theme.style(Role::ForegroundDim),
                ),
            ])
        })
        .collect::<Vec<_>>();
    if let Some(item) = app.source_completion.response().items.get(selected) {
        let parameters = if item.parameters.is_empty() {
            "no parameters".to_owned()
        } else {
            item.parameters
                .iter()
                .map(|parameter| {
                    format!(
                        "{}:{}{}",
                        parameter.key,
                        parameter.value_kind,
                        if parameter.required { "!" } else { "" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        lines.extend([
            Line::from(""),
            Line::from(Span::styled(
                format!("{} · {parameters}", item.package),
                theme.style(Role::Section),
            )),
            Line::from(Span::styled(
                item.summary.clone(),
                theme.style(Role::Foreground),
            )),
            Line::from(Span::styled(
                item.applicability_explanation.clone(),
                theme.style(Role::ForegroundDim),
            )),
            Line::from(Span::styled(
                format!("remediation: {}", item.remediation),
                theme.style(Role::Alert),
            )),
        ]);
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.style(Role::BorderActive))
        .title(" Package Completion · M-/ · Enter accept · Esc close ");
    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn centre(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}
