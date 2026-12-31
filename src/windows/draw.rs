//! Styles and helpers for drawing the windows.

use ratatui::Frame;
use ratatui::buffer::CellWidth;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use crate::text::collapse::CollapsedLine;

pub const ACCENT: Style = Style::new().blue();
pub const DIM: Style = Style::new().gray().dim();
pub const COMMENT: Style = Style::new().green();
pub const MARK: Style = Style::new().magenta().bold();
pub const WARNING: Style = Style::new().yellow();

/// The most rows a long message takes.
const MAX_MESSAGE_ROWS: u16 = 5;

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

/// A line of key hints with `separator` between them. The first word of a hint is its key;
/// a hint that starts with `!` is a warning.
pub fn hint_line<'a>(text: &'a str, separator: &'a str) -> Line<'a> {
    let mut line = Line::default();
    for (i, hint) in text.split(separator).enumerate() {
        if i > 0 {
            line.push_span(Span::styled(separator, DIM));
        }
        let start = hint.len() - hint.trim_start().len();
        if hint[start..].starts_with('!') {
            line.push_span(Span::styled(hint, WARNING.bold()));
            continue;
        }
        let key_end = hint[start..].find(' ').map_or(hint.len(), |length| start + length);
        let (key, words) = hint.split_at(key_end);
        line.push_span(Span::styled(key, ACCENT.bold()));
        line.push_span(Span::raw(words));
    }
    line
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

/// Draw a line of a shortened selection, with a bar before it.
pub fn draw_selection_line(frame: &mut Frame, area: Rect, line: CollapsedLine) {
    let style = match line {
        CollapsedLine::Text(_) => Style::new(),
        CollapsedLine::Hidden(_) => WARNING,
    };
    let text = fit(&line.to_string(), area.width.saturating_sub(2));
    let bar = Span::styled("┃ ", DIM);
    frame.render_widget(Line::from(vec![bar, Span::styled(text, style)]), area);
}

/// How many rows `draw_message` needs for `message`.
pub fn message_rows(message: &str, width: u16) -> u16 {
    let columns = Span::raw(message).width();
    if columns < usize::from(width) {
        return 1;
    }
    // One more, because rows that end between words aren't full.
    let rows = columns / usize::from(width.max(1)) + 2;
    u16::try_from(rows).unwrap_or(u16::MAX).min(MAX_MESSAGE_ROWS)
}

/// Draw a message, indented by a column and wrapped between words.
pub fn draw_message(frame: &mut Frame, area: Rect, message: &str, style: Style) {
    let indented = Rect {
        x: area.x + area.width.min(1),
        width: area.width.saturating_sub(1),
        ..area
    };
    let message = Paragraph::new(message).style(style);
    frame.render_widget(message.wrap(Wrap { trim: true }), indented);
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

/// `text` in rows of at most `width` columns, broken between words where possible.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = Span::raw(line.replace('\t', "    "));
        let mut row = String::new();
        // Where the row's last word starts.
        let mut word = 0;
        for grapheme in line.styled_graphemes(Style::new()) {
            let symbol = grapheme.symbol;
            while !row.is_empty() && Span::raw(&row).width() + usize::from(symbol.cell_width()) > width {
                let cut = if word == 0 || symbol == " " { row.len() } else { word };
                let next = row.split_off(cut);
                rows.push(std::mem::replace(&mut row, next));
                word = 0;
            }
            // The space a row is broken at is left out.
            if symbol == " " && row.is_empty() && !rows.is_empty() {
                continue;
            }
            row.push_str(symbol);
            if symbol == " " {
                word = row.len();
            }
        }
        rows.push(row);
    }
    rows
}
