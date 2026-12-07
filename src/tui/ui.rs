//! Rendering for the artifact menu.
//!
//! The look follows the Grok Build TUI: a near-black ground, one light ink,
//! grey for everything secondary, a square-cornered box with a search line
//! and a rule, `name ────` group headings, `›` rows with a right-aligned age,
//! a filled bar on the selected row, and a key-hint line at the bottom.
//! `NO_COLOR` drops every color and marks the selection with reverse video.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::app::{basename, Category, Menu, Pane, ViewLine};
use crate::catalog::Entry;
use crate::core::artifact::Kind;

/// Width of the category pane, separator excluded.
const CATEGORY_WIDTH: u16 = 24;

const fn rgb(value: u8) -> Color {
    Color::Rgb(value, value, value)
}

/// The palette, read off Grok Build's own escape codes.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    ground: Style,
    ink: Style,
    subtle: Style,
    dim: Style,
    faint: Style,
    divider: Style,
    selected: Style,
    resting: Style,
    caret: Style,
}

impl Theme {
    pub fn detect() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        if no_color {
            Self::plain()
        } else {
            Self::grok()
        }
    }

    /// `#141414` ground, `#e1e1e1` ink, `#c8c8c8` / `#6c6c6c` / `#585858`
    /// greys, `#363636` selection.
    pub fn grok() -> Self {
        let ground = Style::new().bg(rgb(20)).fg(rgb(225));
        Self {
            ground,
            ink: Style::new().fg(rgb(225)),
            subtle: Style::new().fg(rgb(200)),
            dim: Style::new().fg(rgb(108)),
            faint: Style::new().fg(rgb(88)),
            divider: Style::new().fg(rgb(65)),
            selected: Style::new().bg(rgb(54)),
            resting: Style::new().bg(rgb(36)),
            caret: Style::new().bg(rgb(225)).fg(rgb(20)),
        }
    }

    pub fn plain() -> Self {
        Self {
            ground: Style::new(),
            ink: Style::new(),
            subtle: Style::new(),
            dim: Style::new(),
            faint: Style::new(),
            divider: Style::new(),
            selected: Style::new().add_modifier(Modifier::REVERSED),
            resting: Style::new().add_modifier(Modifier::UNDERLINED),
            caret: Style::new().add_modifier(Modifier::REVERSED),
        }
    }
}

/// Cut `text` to `width` columns, ending in `…` when it had to cut.
fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Cut `text` to `width` columns from the left, so a path keeps its tail.
fn fit_tail(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let mut kept: Vec<char> = Vec::new();
    let mut used = 0;
    for ch in text.chars().rev() {
        let w = ch.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        kept.push(ch);
        used += w;
    }
    let mut out = String::from(if width > 0 { "…" } else { "" });
    out.extend(kept.into_iter().rev());
    out
}

fn pad(width: usize) -> String {
    " ".repeat(width)
}

/// Draw the whole menu.
pub fn render(frame: &mut Frame, menu: &Menu, theme: &Theme) {
    let area = frame.area();
    frame.render_widget(Block::new().style(theme.ground), area);
    if area.height < 8 || area.width < 40 {
        frame.render_widget(
            Paragraph::new(Line::styled(" loom: enlarge the terminal", theme.dim)),
            area,
        );
        return;
    }

    let [header, _, boxed, _] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(1),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(header_line(menu, theme, header.width)),
        header,
    );

    let boxed = Rect {
        x: boxed.x + 2,
        width: boxed.width.saturating_sub(4),
        ..boxed
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(theme.faint)
        .title(Line::from(vec![
            Span::styled("─ ", theme.faint),
            Span::styled("loom", theme.subtle.add_modifier(Modifier::BOLD)),
            Span::styled(" ", theme.faint),
        ]));
    let inner = block.inner(boxed);
    frame.render_widget(block, boxed);

    let [_, search, rule, body, hints] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(
        Paragraph::new(search_line(menu, theme, search.width)),
        search,
    );
    frame.render_widget(
        Paragraph::new(Line::styled("─".repeat(rule.width as usize), theme.faint)),
        rule,
    );

    let [left, divider, right] = Layout::horizontal([
        Constraint::Length(CATEGORY_WIDTH),
        Constraint::Length(1),
        Constraint::Min(10),
    ])
    .areas(body);
    frame.render_widget(
        Paragraph::new(category_lines(menu, theme, left.width)),
        left,
    );
    let bar: Vec<Line> = (0..divider.height)
        .map(|_| Line::styled("│", theme.faint))
        .collect();
    frame.render_widget(Paragraph::new(bar), divider);
    frame.render_widget(
        Paragraph::new(artifact_lines(menu, theme, right.width, right.height)),
        right,
    );
    frame.render_widget(Paragraph::new(hint_line(menu, theme, hints.width)), hints);
}

fn header_line(menu: &Menu, theme: &Theme, width: u16) -> Line<'static> {
    let total = menu.entries.len();
    let noun = if total == 1 { "artifact" } else { "artifacts" };
    let right = vec![
        Span::styled(format!("{total} {noun}"), theme.ink),
        Span::styled(" │ ", theme.divider),
        Span::styled("[menu]", theme.dim),
        Span::raw(" "),
    ];
    let right_width: usize = right.iter().map(|span| span.content.width()).sum();
    let room = (width as usize).saturating_sub(right_width + 3);
    let location = fit(&menu.location, room);
    let gap = (width as usize).saturating_sub(2 + location.width() + right_width);
    let mut spans = vec![
        Span::raw("  "),
        Span::styled(location, theme.subtle),
        Span::raw(pad(gap)),
    ];
    spans.extend(right);
    Line::from(spans)
}

fn search_line(menu: &Menu, theme: &Theme, width: u16) -> Line<'static> {
    let mut left = if menu.searching || !menu.query.is_empty() {
        let mut spans = vec![
            Span::raw("  "),
            Span::styled("search: ", theme.ink.add_modifier(Modifier::BOLD)),
            Span::styled(menu.query.clone(), theme.ink),
        ];
        if menu.searching {
            spans.push(Span::styled(" ", theme.caret));
        }
        spans
    } else {
        vec![Span::raw("  "), Span::styled("/ to search", theme.faint)]
    };
    let right = match &menu.status {
        Some(status) => Span::styled(status.clone(), theme.subtle),
        None => {
            let rows = menu.row_count();
            let noun = if rows == 1 { "artifact" } else { "artifacts" };
            Span::styled(format!("{rows} {noun}"), theme.faint)
        }
    };
    let used: usize = left.iter().map(|span| span.content.width()).sum();
    let right = Span::styled(
        fit(&right.content, (width as usize).saturating_sub(used + 4)),
        right.style,
    );
    let gap = (width as usize).saturating_sub(used + right.content.width() + 2);
    left.push(Span::raw(pad(gap)));
    left.push(right);
    left.push(Span::raw("  "));
    Line::from(left)
}

fn category_lines(menu: &Menu, theme: &Theme, width: u16) -> Vec<Line<'static>> {
    let width = width as usize;
    Category::MENU
        .iter()
        .enumerate()
        .map(|(position, category)| {
            let count = menu.matches(*category).len();
            let selected = position == menu.category;
            let focused = selected && menu.focus == Pane::Categories;
            let marker = if focused { "❯ " } else { "  " };
            let count_text = count.to_string();
            let name_room = width.saturating_sub(2 + 2 + count_text.len() + 2);
            let name = fit(category.heading(), name_room);
            let gap = width.saturating_sub(2 + 2 + name.width() + count_text.len() + 1);
            let text_style = if count == 0 { theme.faint } else { theme.ink };
            let row_style = if focused {
                theme.selected
            } else if selected {
                theme.resting
            } else {
                Style::new()
            };
            let name_style = if selected {
                text_style.add_modifier(Modifier::BOLD)
            } else {
                text_style
            };
            Line::from(vec![
                Span::raw("  "),
                Span::styled(marker, theme.ink.add_modifier(Modifier::BOLD)),
                Span::styled(name, name_style),
                Span::raw(pad(gap)),
                Span::styled(count_text, theme.faint),
                Span::raw(" "),
            ])
            .style(row_style)
        })
        .collect()
}

/// The dim text between a row's title and its age.
fn row_meta(menu: &Menu, entry: &Entry) -> String {
    let category = menu.selected_category();
    let flat = !menu.query.trim().is_empty();
    let mut parts: Vec<String> = Vec::new();
    if flat {
        parts.push(entry.kind.as_str().to_string());
    }
    if let Some(label) = &entry.label {
        parts.push(label.clone());
    } else if let Some(system) = &entry.system {
        parts.push(system.clone());
    }
    let grouped_by_project =
        !flat && matches!(category, Category::Only(kind) if kind != Kind::System);
    if !grouped_by_project {
        if let Some(project) = &entry.project {
            parts.push(basename(project).to_string());
        }
    }
    parts.join(" · ")
}

fn group_line(name: &str, theme: &Theme, width: usize) -> Line<'static> {
    let name = fit(name, width.saturating_sub(6));
    let rule = width.saturating_sub(name.width() + 5);
    Line::from(vec![
        Span::raw("  "),
        Span::styled(format!(" {name} "), theme.dim.add_modifier(Modifier::BOLD)),
        Span::styled("─".repeat(rule), theme.faint),
    ])
}

fn item_line(
    menu: &Menu,
    entry: &Entry,
    selected: bool,
    theme: &Theme,
    width: usize,
) -> Line<'static> {
    let focused = selected && menu.focus == Pane::Artifacts;
    let expanded = menu.expanded.as_deref() == Some(entry.id.as_str());
    let chevron = if expanded { "⌄ " } else { "› " };
    let age = menu.age(entry);
    let age = format!("{age:>8}");
    let meta = row_meta(menu, entry);
    let fixed = 3 + 2 + age.width() + 2;
    let title_room = width.saturating_sub(fixed).max(1);
    let title = fit(&entry.title, title_room);
    let meta_room = width.saturating_sub(fixed + title.width() + 3);
    let meta = if meta.is_empty() || meta_room < 6 {
        String::new()
    } else {
        format!("{}  ", fit(&meta, meta_room - 2))
    };
    let gap = width.saturating_sub(fixed + title.width() + meta.width());
    let title_style = if selected {
        theme.ink.add_modifier(Modifier::BOLD)
    } else {
        theme.ink
    };
    Line::from(vec![
        Span::raw("   "),
        Span::styled(chevron, theme.faint),
        Span::styled(title, title_style),
        Span::raw(pad(gap)),
        Span::styled(meta, theme.dim),
        Span::styled(age, theme.dim),
        Span::raw("  "),
    ])
    .style(if focused {
        theme.selected
    } else {
        Style::new()
    })
}

fn detail_lines(menu: &Menu, entry: &Entry, theme: &Theme, width: usize) -> Vec<Line<'static>> {
    let mut rows: Vec<(&str, String)> = Vec::new();
    if entry.id != entry.path {
        rows.push(("ID", entry.id.clone()));
    }
    rows.push(("Kind", entry.kind.as_str().to_string()));
    if let Some(label) = &entry.label {
        rows.push(("Label", label.clone()));
    }
    if let Some(system) = &entry.system {
        rows.push(("System", system.clone()));
    }
    if let Some(project) = &entry.project {
        rows.push(("Project", project.clone()));
    }
    rows.push(("Path", entry.path.clone()));
    if let Some(created) = &entry.created {
        rows.push(("Created", created.clone()));
    }
    let age = menu.age(entry);
    if !age.is_empty() {
        rows.push(("Updated", age));
    }
    rows.into_iter()
        .map(|(key, value)| {
            let room = width.saturating_sub(21);
            let value = if key == "Path" || key == "Project" {
                fit_tail(&value, room)
            } else {
                fit(&value, room)
            };
            Line::from(vec![
                Span::raw("      "),
                Span::styled(format!("{key:<13}"), theme.dim),
                Span::styled(value, theme.subtle),
            ])
        })
        .collect()
}

fn artifact_lines(menu: &Menu, theme: &Theme, width: u16, height: u16) -> Vec<Line<'static>> {
    let width = width as usize;
    if menu.entries.is_empty() {
        return vec![
            Line::from(""),
            Line::from(vec![
                Span::raw("   "),
                Span::styled("Nothing here yet.", theme.ink),
            ]),
            Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    fit("Agents add artifacts with", width.saturating_sub(4)),
                    theme.dim,
                ),
            ]),
            Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    fit("`loom new <kind> <name>`.", width.saturating_sub(4)),
                    theme.dim,
                ),
            ]),
        ];
    }
    let view = menu.view();
    if view.is_empty() {
        let message = if menu.query.trim().is_empty() {
            "Nothing in this category.".to_string()
        } else {
            format!("No matches for “{}”.", menu.query)
        };
        return vec![
            Line::from(""),
            Line::from(vec![
                Span::raw("   "),
                Span::styled(fit(&message, width.saturating_sub(4)), theme.dim),
            ]),
        ];
    }

    let mut lines = Vec::new();
    let mut selected_span = (0, 0);
    for line in view {
        match line {
            ViewLine::Group(name) => {
                if !lines.is_empty() {
                    lines.push(Line::from(""));
                }
                lines.push(group_line(&name, theme, width));
            }
            ViewLine::Item { index, row } => {
                let entry = &menu.entries[index];
                let selected = row == menu.cursor;
                let start = lines.len();
                lines.push(item_line(menu, entry, selected, theme, width));
                if menu.expanded.as_deref() == Some(entry.id.as_str()) {
                    lines.extend(detail_lines(menu, entry, theme, width));
                }
                if selected {
                    selected_span = (start, lines.len());
                }
            }
        }
    }

    // Scroll just far enough to keep the selected row and its details visible.
    let height = height as usize;
    let offset = selected_span.1.saturating_sub(height).min(selected_span.0);
    lines.into_iter().skip(offset).take(height).collect()
}

fn hint_line(menu: &Menu, theme: &Theme, width: u16) -> Line<'static> {
    let hints: &[(&str, &str)] = if menu.searching {
        &[
            ("type", " to filter"),
            ("↑/↓", " nav"),
            ("enter", " open"),
            ("esc", " clear"),
        ]
    } else {
        &[
            ("↑/↓", " nav"),
            ("←/→", " pane"),
            ("/", " search"),
            ("e", " expand"),
            ("enter", " open"),
            ("q", " quit"),
        ]
    };
    let mut spans = Vec::new();
    for (position, (key, label)) in hints.iter().enumerate() {
        if position > 0 {
            spans.push(Span::styled("  |  ", theme.faint));
        }
        spans.push(Span::styled(
            *key,
            theme.subtle.add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(*label, theme.dim));
    }
    let used: usize = spans.iter().map(|span| span.content.width()).sum();
    let lead = (width as usize).saturating_sub(used) / 2;
    spans.insert(0, Span::raw(pad(lead)));
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    use super::*;
    use crate::tui::app::tests::{now, sample};

    fn draw(
        menu: &Menu,
        theme: &Theme,
        width: u16,
        height: u16,
    ) -> (String, ratatui::buffer::Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, menu, theme)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let text = (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("\n");
        (text, buffer)
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn renders_the_grok_frame() {
        let menu = sample();
        let (text, _) = draw(&menu, &Theme::grok(), 100, 30);
        insta::assert_snapshot!(text);
    }

    #[test]
    fn renders_search_and_expanded_details() {
        let mut menu = sample();
        menu.handle_key(key(KeyCode::Char('/')));
        for ch in "notes".chars() {
            menu.handle_key(key(KeyCode::Char(ch)));
        }
        let (text, _) = draw(&menu, &Theme::grok(), 100, 20);
        assert!(text.contains("search: notes"), "{text}");
        assert!(text.contains("1 artifact"), "{text}");
        assert!(text.contains("Release Notes"), "{text}");
        assert!(text.contains("doc · loom"), "{text}");
        assert!(!text.contains("Checkout"), "{text}");

        menu.handle_key(key(KeyCode::Enter));
        menu.handle_key(key(KeyCode::Char('e')));
        let (text, _) = draw(&menu, &Theme::grok(), 100, 20);
        assert!(text.contains("⌄ Release Notes"), "{text}");
        assert!(
            text.contains("Path         /store/release-notes.html"),
            "{text}"
        );
    }

    #[test]
    fn selection_uses_the_grok_bar_and_plain_mode_has_no_color() {
        let menu = sample();
        let (text, buffer) = draw(&menu, &Theme::grok(), 100, 30);
        let row = text
            .lines()
            .position(|line| line.contains("› Penny"))
            .unwrap() as u16;
        let line = text.lines().nth(row as usize).unwrap();
        let col = line[..line.find("Penny").unwrap()].width() as u16;
        let cell = &buffer[(col, row)];
        assert_eq!(cell.bg, rgb(54));
        assert!(cell.modifier.contains(Modifier::BOLD));
        assert_eq!(buffer[(0, 0)].bg, rgb(20), "the whole ground is painted");

        let (_, plain) = draw(&menu, &Theme::plain(), 100, 30);
        for y in 0..30 {
            for x in 0..100 {
                let cell = &plain[(x, y)];
                assert!(!matches!(cell.fg, Color::Rgb(..)) && !matches!(cell.bg, Color::Rgb(..)));
            }
        }
    }

    #[test]
    fn empty_store_and_tiny_terminal() {
        let menu = Menu::new(Vec::new(), None, "~".to_string(), now());
        let (text, _) = draw(&menu, &Theme::grok(), 80, 16);
        assert!(text.contains("Nothing here yet."), "{text}");
        assert!(text.contains("loom new <kind> <name>"), "{text}");
        let (text, _) = draw(&menu, &Theme::grok(), 30, 5);
        assert!(text.contains("enlarge the terminal"), "{text}");
    }

    #[test]
    fn long_lists_scroll_to_the_cursor() {
        let mut menu = sample();
        menu.handle_key(key(KeyCode::Char('G')));
        menu.handle_key(key(KeyCode::Char('e')));
        let (text, _) = draw(&menu, &Theme::grok(), 100, 14);
        assert!(text.contains("⌄ Mood"), "{text}");
    }

    #[test]
    fn fit_truncates_by_display_width() {
        assert_eq!(fit("hello", 10), "hello");
        assert_eq!(fit("hello world", 6), "hello…");
        assert_eq!(fit("日本語テキスト", 5), "日本…");
        assert_eq!(
            fit_tail("/a/b/artifacts/landing.html", 15),
            "…s/landing.html"
        );
        assert_eq!(fit_tail("short", 15), "short");
    }
}
