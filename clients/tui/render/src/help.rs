use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind};

use super::help_constants::*;
use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    text::Line,
    widgets::{Block, Borders, Paragraph},
};

pub fn draw(frame: &mut Frame<'_>, requested: u16) -> Viewport {
    let rows = Layout::vertical([Constraint::Min(0), Constraint::Length(HELP_FOOTER_ROWS)])
        .split(frame.area());
    let block = Block::default().borders(Borders::ALL).title(HELP_TITLE);
    let body = block.inner(rows[0]);
    let lines = crate::wrap(HELP_TEXT, body.width);
    let total = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let maximum = total.saturating_sub(body.height);
    let offset = requested.min(maximum);
    frame.render_widget(block, rows[0]);
    frame.render_widget(
        Paragraph::new(
            lines
                .into_iter()
                .skip(usize::from(offset))
                .collect::<Vec<_>>(),
        ),
        body,
    );
    let hint = [HELP_FOOTER, HELP_COMPACT_FOOTER, HELP_CLOSE_HINT]
        .into_iter()
        .find(|hint| Line::raw(*hint).width() <= usize::from(rows[1].width))
        .unwrap_or(HELP_CLOSE_HINT);
    frame.render_widget(Paragraph::new(hint), rows[1]);
    Viewport {
        offset,
        rows: body.height,
        maximum,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Viewport {
    pub offset: u16,
    pub rows: u16,
    pub maximum: u16,
}

/// Returns false when the operator closes the modal.
pub fn navigate(viewport: Viewport, requested: &mut u16, event: &Event) -> bool {
    let offset = viewport.offset;
    let page = viewport.rows.max(HELP_SCROLL_STEP);
    let code = match event {
        Event::Mouse(mouse) => {
            *requested = match mouse.kind {
                MouseEventKind::ScrollDown => offset.saturating_add(HELP_SCROLL_STEP),
                MouseEventKind::ScrollUp => offset.saturating_sub(HELP_SCROLL_STEP),
                _ => offset,
            }
            .min(viewport.maximum);
            return true;
        }
        Event::Key(key) if key.kind == KeyEventKind::Press => {
            if !key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
                return true;
            }
            key.code
        }
        _ => return true,
    };
    match code {
        KeyCode::Esc | KeyCode::Char(HELP_KEY | QUIT_KEY) | KeyCode::F(1) => {
            *requested = 0;
            return false;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            *requested = offset
                .saturating_add(HELP_SCROLL_STEP)
                .min(viewport.maximum);
        }
        KeyCode::Up | KeyCode::Char('k') => *requested = offset.saturating_sub(HELP_SCROLL_STEP),
        KeyCode::PageDown | KeyCode::Char(' ') => {
            *requested = offset.saturating_add(page).min(viewport.maximum);
        }
        KeyCode::PageUp => *requested = offset.saturating_sub(page),
        KeyCode::Home => *requested = 0,
        KeyCode::End => *requested = viewport.maximum,
        _ => {}
    }
    true
}
