//! Styles and helpers for drawing the windows.

use ratatui::Frame;
use ratatui::buffer::CellWidth;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

pub const ACCENT: Style = Style::new().cyan();
pub const DIM: Style = Style::new().gray().dim();
pub const WARNING: Style = Style::new().yellow();

/// Cut `rows` rows off the top of `area`, or as many as leave it one row.
pub fn take_top(area: &mut Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height.saturating_sub(1));
    let taken = Rect { height: rows, ..*area };
    area.y += rows;
    area.height -= rows;
    taken
}

/// Cut `rows` rows off the bottom of `area`, or as many as leave it one row.
pub fn take_bottom(area: &mut Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height.saturating_sub(1));
    area.height -= rows;
    Rect {
        y: area.y + area.height,
        height: rows,
        ..*area
    }
}

/// Draw one row of text, cut to fit.
pub fn draw_line(frame: &mut Frame, area: Rect, text: &str, style: Style) {
    frame.render_widget(Line::styled(fit(text, area.width), style), area);
}

/// Draw a horizontal line with a title in it.
pub fn draw_rule(frame: &mut Frame, area: Rect, title: &str) {
    let start = if title.is_empty() {
        String::new()
    } else {
        format!("─ {title} ")
    };
    let start_width = Span::raw(&start).width();
    let line = "─".repeat(usize::from(area.width).saturating_sub(start_width));
    draw_line(frame, area, &format!("{start}{line}"), DIM);
}

/// `text` for one row of `width` columns: tabs become spaces, other control characters are
/// left out, and text that is too long ends in `…`.
pub fn fit(text: &str, width: u16) -> String {
    let text = Span::raw(text.replace('\t', "    "));
    let width = usize::from(width);
    let mut fitted = String::new();
    let mut used = 0;
    // Where to cut to have a column left for the `…`.
    let mut cut = 0;
    for grapheme in text.styled_graphemes(Style::new()) {
        used += usize::from(grapheme.symbol.cell_width());
        if used > width {
            fitted.truncate(cut);
            if width > 0 {
                fitted.push('…');
            }
            break;
        }
        fitted.push_str(grapheme.symbol);
        if used < width {
            cut = fitted.len();
        }
    }
    fitted
}
