//! Menu state and pure key handling.
//!
//! Two panes: categories on the left, artifacts on the right. `/` searches
//! across the selected category with fuzzy ranking. Enter on an artifact asks
//! the caller to open it, and the menu stays up.

use std::path::Path;

use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::catalog::Entry;
use crate::core::artifact::Kind;
use crate::core::fuzzy;

/// A left-pane row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    All,
    Only(Kind),
}

impl Category {
    /// Menu order: everything first, then each kind.
    pub const MENU: [Category; 6] = [
        Category::All,
        Category::Only(Kind::System),
        Category::Only(Kind::Artboard),
        Category::Only(Kind::Doc),
        Category::Only(Kind::Diagram),
        Category::Only(Kind::Other),
    ];

    pub fn heading(self) -> &'static str {
        match self {
            Category::All => "Everything",
            Category::Only(kind) => kind.heading(),
        }
    }

    pub fn contains(self, entry: &Entry) -> bool {
        match self {
            Category::All => true,
            Category::Only(kind) => entry.kind == kind,
        }
    }
}

/// Which pane has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Categories,
    Artifacts,
}

/// What the caller should do after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Open `entries[index]` in the browser and keep the menu running.
    Open(usize),
    Quit,
}

/// One line of the right pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewLine {
    /// A group heading (a kind, or a project).
    Group(String),
    /// `entries[index]`, the `row`-th selectable row.
    Item { index: usize, row: usize },
}

/// All menu state. Rendering reads it; key handling mutates it.
#[derive(Debug, Clone)]
pub struct Menu {
    pub entries: Vec<Entry>,
    /// The project the menu was opened in (git root of the cwd), if any.
    pub here: Option<String>,
    /// Shown in the header.
    pub location: String,
    pub now: DateTime<Utc>,
    pub category: usize,
    pub focus: Pane,
    pub query: String,
    pub searching: bool,
    pub cursor: usize,
    /// Id of the expanded artifact.
    pub expanded: Option<String>,
    pub status: Option<String>,
}

impl Menu {
    pub fn new(
        entries: Vec<Entry>,
        here: Option<String>,
        location: String,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            entries,
            here,
            location,
            now,
            category: 0,
            focus: Pane::Artifacts,
            query: String::new(),
            searching: false,
            cursor: 0,
            expanded: None,
            status: None,
        }
    }

    pub fn selected_category(&self) -> Category {
        Category::MENU[self.category.min(Category::MENU.len() - 1)]
    }

    fn haystack(entry: &Entry) -> String {
        [
            entry.title.as_str(),
            entry.id.as_str(),
            entry.kind.as_str(),
            entry.system.as_deref().unwrap_or_default(),
            entry.label.as_deref().unwrap_or_default(),
            entry.project.as_deref().map(basename).unwrap_or_default(),
        ]
        .join(" ")
    }

    /// Entries of `category` that match the query, in display order.
    pub fn matches(&self, category: Category) -> Vec<usize> {
        let pool: Vec<usize> = (0..self.entries.len())
            .filter(|&index| category.contains(&self.entries[index]))
            .collect();
        if self.query.trim().is_empty() {
            let mut ordered = pool;
            ordered.sort_by(|&a, &b| self.browse_order(a, b));
            return ordered;
        }
        let haystacks: Vec<String> = pool
            .iter()
            .map(|&index| Self::haystack(&self.entries[index]))
            .collect();
        fuzzy::rank(&self.query, &haystacks)
            .into_iter()
            .map(|(position, _)| pool[position])
            .collect()
    }

    /// Kind, then this project first, then project name, then most recent.
    fn browse_order(&self, a: usize, b: usize) -> std::cmp::Ordering {
        let (a, b) = (&self.entries[a], &self.entries[b]);
        let rank = |entry: &Entry| match (&entry.project, &self.here) {
            (Some(project), Some(here)) if project == here => 0,
            (Some(_), _) => 1,
            (None, _) => 2,
        };
        a.kind
            .cmp(&b.kind)
            .then(rank(a).cmp(&rank(b)))
            .then_with(|| a.project.cmp(&b.project))
            .then_with(|| b.updated.cmp(&a.updated))
            .then_with(|| a.id.cmp(&b.id))
    }

    fn group_of(&self, entry: &Entry, category: Category) -> Option<String> {
        match category {
            Category::All => Some(entry.kind.heading().to_string()),
            Category::Only(Kind::System) => None,
            Category::Only(_) => Some(match &entry.project {
                Some(project) if Some(project) == self.here.as_ref() => {
                    format!("{} · here", basename(project))
                }
                Some(project) => basename(project).to_string(),
                None => "no project".to_string(),
            }),
        }
    }

    /// The right pane: group headings and rows. Search results are flat.
    pub fn view(&self) -> Vec<ViewLine> {
        let category = self.selected_category();
        let searching = !self.query.trim().is_empty();
        let mut lines = Vec::new();
        let mut current: Option<String> = None;
        for (row, index) in self.matches(category).into_iter().enumerate() {
            if !searching {
                let group = self.group_of(&self.entries[index], category);
                if group.is_some() && group != current {
                    lines.push(ViewLine::Group(group.clone().unwrap_or_default()));
                }
                current = group;
            }
            lines.push(ViewLine::Item { index, row });
        }
        lines
    }

    pub fn row_count(&self) -> usize {
        self.matches(self.selected_category()).len()
    }

    /// The entry under the cursor.
    pub fn selected(&self) -> Option<usize> {
        self.matches(self.selected_category())
            .get(self.cursor)
            .copied()
    }

    pub fn age(&self, entry: &Entry) -> String {
        entry
            .updated
            .as_deref()
            .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
            .map(|time| short_age(self.now, time.with_timezone(&Utc)))
            .unwrap_or_default()
    }

    fn clamp_cursor(&mut self) {
        let rows = self.row_count();
        self.cursor = if rows == 0 {
            0
        } else {
            self.cursor.min(rows - 1)
        };
    }

    fn move_cursor(&mut self, delta: isize) {
        match self.focus {
            Pane::Categories => {
                let last = Category::MENU.len() - 1;
                self.category = self.category.saturating_add_signed(delta).min(last);
                self.cursor = 0;
                self.expanded = None;
            }
            Pane::Artifacts => {
                let rows = self.row_count();
                if rows > 0 {
                    self.cursor = self.cursor.saturating_add_signed(delta).min(rows - 1);
                }
            }
        }
    }

    fn toggle_expanded(&mut self) {
        let id = self.selected().map(|index| self.entries[index].id.clone());
        self.expanded = if self.expanded == id { None } else { id };
    }

    /// Handle one key press.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Action> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Action::Quit);
        }
        self.status = None;
        if self.searching {
            return self.handle_search_key(key);
        }
        match key.code {
            KeyCode::Char('q') => return Some(Action::Quit),
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.clamp_cursor();
            }
            KeyCode::Esc => return Some(Action::Quit),
            KeyCode::Char('/') => {
                self.searching = true;
                self.focus = Pane::Artifacts;
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Home | KeyCode::Char('g') => self.move_cursor(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.move_cursor(isize::MAX),
            KeyCode::Left | KeyCode::Char('h') => self.focus = Pane::Categories,
            KeyCode::Right | KeyCode::Char('l') => self.focus = Pane::Artifacts,
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    Pane::Categories => Pane::Artifacts,
                    Pane::Artifacts => Pane::Categories,
                };
            }
            KeyCode::Char('e') | KeyCode::Char(' ') if self.focus == Pane::Artifacts => {
                self.toggle_expanded();
            }
            KeyCode::Enter => match self.focus {
                Pane::Categories => self.focus = Pane::Artifacts,
                Pane::Artifacts => return self.selected().map(Action::Open),
            },
            _ => {}
        }
        None
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> Option<Action> {
        match key.code {
            KeyCode::Esc => {
                self.searching = false;
                self.query.clear();
            }
            KeyCode::Enter => {
                self.searching = false;
                return self.selected().map(Action::Open);
            }
            KeyCode::Down => self.move_cursor(1),
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Backspace => {
                if self.query.pop().is_none() {
                    self.searching = false;
                }
                self.cursor = 0;
            }
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.query.push(ch);
                self.cursor = 0;
                self.expanded = None;
            }
            _ => {}
        }
        self.clamp_cursor();
        None
    }
}

/// The last path component, or the whole text when there is none.
pub fn basename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

/// `now`, `5m ago`, `3h ago`, `2d ago`, `3w ago`, `4mo ago`, `1y ago`.
pub fn short_age(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    let seconds = (now - then).num_seconds().max(0);
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if minutes < 1 {
        "now".to_string()
    } else if hours < 1 {
        format!("{minutes}m ago")
    } else if days < 1 {
        format!("{hours}h ago")
    } else if days < 14 {
        format!("{days}d ago")
    } else if days < 60 {
        format!("{}w ago", days / 7)
    } else if days < 365 {
        format!("{}mo ago", days / 30)
    } else {
        format!("{}y ago", days / 365)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn entry(kind: Kind, name: &str, project: Option<&str>, updated: &str) -> Entry {
        let id = if kind == Kind::System {
            name.to_string()
        } else {
            format!("{}/{name}", kind.as_str())
        };
        Entry {
            id,
            kind,
            name: name.to_string(),
            title: crate::commands::common::title_from_slug(name),
            label: (kind == Kind::Other).then(|| "moodboard".to_string()),
            system: (kind == Kind::Artboard).then(|| "penny".to_string()),
            project: project.map(str::to_string),
            path: format!("/store/{name}.html"),
            created: None,
            updated: Some(updated.to_string()),
            legacy: false,
            bound_dirs: Vec::new(),
        }
    }

    pub(crate) fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-07T12:00:00Z")
            .map(|time| time.with_timezone(&Utc))
            .unwrap_or_default()
    }

    pub(crate) fn sample() -> Menu {
        Menu::new(
            vec![
                entry(Kind::System, "penny", None, "2026-12-01T12:00:00Z"),
                entry(
                    Kind::Artboard,
                    "checkout",
                    Some("/work/shop"),
                    "2026-12-07T11:00:00Z",
                ),
                entry(
                    Kind::Artboard,
                    "onboarding",
                    Some("/work/loom"),
                    "2026-12-06T12:00:00Z",
                ),
                entry(
                    Kind::Doc,
                    "release-notes",
                    Some("/work/loom"),
                    "2026-12-07T11:58:00Z",
                ),
                entry(Kind::Diagram, "order-states", None, "2026-11-01T12:00:00Z"),
                entry(
                    Kind::Other,
                    "mood",
                    Some("/work/loom"),
                    "2025-11-01T12:00:00Z",
                ),
            ],
            Some("/work/loom".to_string()),
            "~/work/loom".to_string(),
            now(),
        )
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(menu: &mut Menu, text: &str) {
        for ch in text.chars() {
            menu.handle_key(key(KeyCode::Char(ch)));
        }
    }

    fn ids(menu: &Menu) -> Vec<String> {
        menu.matches(menu.selected_category())
            .into_iter()
            .map(|index| menu.entries[index].id.clone())
            .collect()
    }

    #[test]
    fn everything_groups_by_kind_with_this_project_first() {
        let menu = sample();
        assert_eq!(
            ids(&menu),
            [
                "penny",
                "artboard/onboarding",
                "artboard/checkout",
                "doc/release-notes",
                "diagram/order-states",
                "other/mood"
            ]
        );
        let groups: Vec<String> = menu
            .view()
            .into_iter()
            .filter_map(|line| match line {
                ViewLine::Group(name) => Some(name),
                ViewLine::Item { .. } => None,
            })
            .collect();
        assert_eq!(
            groups,
            ["Design systems", "Artboards", "Docs", "Diagrams", "Other"]
        );
    }

    #[test]
    fn a_kind_groups_by_project() {
        let mut menu = sample();
        menu.focus = Pane::Categories;
        menu.handle_key(key(KeyCode::Down));
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.selected_category(), Category::Only(Kind::Artboard));
        assert_eq!(
            menu.view(),
            [
                ViewLine::Group("loom · here".to_string()),
                ViewLine::Item { index: 2, row: 0 },
                ViewLine::Group("shop".to_string()),
                ViewLine::Item { index: 1, row: 1 },
            ]
        );
    }

    #[test]
    fn search_ranks_across_kinds_and_enter_opens() {
        let mut menu = sample();
        menu.handle_key(key(KeyCode::Char('/')));
        assert!(menu.searching);
        typed(&mut menu, "notes");
        assert_eq!(ids(&menu), ["doc/release-notes"]);
        assert!(menu
            .view()
            .iter()
            .all(|line| matches!(line, ViewLine::Item { .. })));
        assert_eq!(menu.handle_key(key(KeyCode::Enter)), Some(Action::Open(3)));
        assert!(!menu.searching);
        assert_eq!(menu.query, "notes", "the filter stays after Enter");
        assert_eq!(menu.handle_key(key(KeyCode::Esc)), None, "Esc clears first");
        assert_eq!(menu.row_count(), 6);
        assert_eq!(menu.handle_key(key(KeyCode::Esc)), Some(Action::Quit));
    }

    #[test]
    fn search_matches_project_system_and_label() {
        let mut menu = sample();
        menu.handle_key(key(KeyCode::Char('/')));
        typed(&mut menu, "shop");
        assert_eq!(ids(&menu), ["artboard/checkout"]);
        menu.handle_key(key(KeyCode::Esc));
        menu.handle_key(key(KeyCode::Char('/')));
        typed(&mut menu, "moodboard");
        assert_eq!(ids(&menu), ["other/mood"]);
        for _ in 0..9 {
            menu.handle_key(key(KeyCode::Backspace));
        }
        assert!(menu.searching);
        menu.handle_key(key(KeyCode::Backspace));
        assert!(!menu.searching, "backspace on an empty query leaves search");
    }

    #[test]
    fn panes_cursor_and_expand() {
        let mut menu = sample();
        menu.handle_key(key(KeyCode::Char('G')));
        assert_eq!(menu.cursor, 5);
        menu.handle_key(key(KeyCode::Char('j')));
        assert_eq!(menu.cursor, 5, "the cursor stops at the end");
        menu.handle_key(key(KeyCode::Char('e')));
        assert_eq!(menu.expanded.as_deref(), Some("other/mood"));
        menu.handle_key(key(KeyCode::Char('e')));
        assert_eq!(menu.expanded, None);

        menu.handle_key(key(KeyCode::Char('h')));
        assert_eq!(menu.focus, Pane::Categories);
        menu.handle_key(key(KeyCode::Char('j')));
        assert_eq!(menu.cursor, 0, "changing category resets the cursor");
        assert_eq!(menu.handle_key(key(KeyCode::Enter)), None);
        assert_eq!(menu.focus, Pane::Artifacts);
        assert_eq!(menu.handle_key(key(KeyCode::Enter)), Some(Action::Open(0)));
        menu.handle_key(key(KeyCode::Tab));
        assert_eq!(menu.focus, Pane::Categories);
        menu.handle_key(key(KeyCode::Char('G')));
        assert_eq!(menu.selected_category(), Category::Only(Kind::Other));
    }

    #[test]
    fn empty_menu_opens_nothing_and_quits() {
        let mut menu = Menu::new(Vec::new(), None, "~".to_string(), now());
        assert_eq!(menu.handle_key(key(KeyCode::Enter)), None);
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.cursor, 0);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(menu.handle_key(ctrl_c), Some(Action::Quit));
    }

    #[test]
    fn ages_are_short() {
        let menu = sample();
        let ages: Vec<String> = menu.entries.iter().map(|entry| menu.age(entry)).collect();
        assert_eq!(
            ages,
            ["6d ago", "1h ago", "1d ago", "2m ago", "5w ago", "1y ago"]
        );
        assert_eq!(short_age(now(), now()), "now");
    }

    fn any_key() -> impl proptest::strategy::Strategy<Value = KeyEvent> {
        use proptest::prelude::*;
        prop_oneof![
            prop::sample::select(vec![
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::Left,
                KeyCode::Right,
                KeyCode::Tab,
                KeyCode::Enter,
                KeyCode::Esc,
                KeyCode::Backspace,
                KeyCode::Home,
                KeyCode::End,
            ])
            .prop_map(key),
            "[a-z/ eqjkhlgG]"
                .prop_map(|text| key(KeyCode::Char(text.chars().next().unwrap_or('a')))),
        ]
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config {
            cases: 256,
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x100e),
            failure_persistence: None,
            ..proptest::test_runner::Config::default()
        })]

        /// No key sequence can push the cursor or category out of range, and
        /// every Open names an entry that is on screen.
        #[test]
        fn any_key_sequence_keeps_the_menu_consistent(keys in proptest::collection::vec(any_key(), 0..60)) {
            let mut menu = sample();
            for key in keys {
                let visible = menu.matches(menu.selected_category());
                match menu.handle_key(key) {
                    Some(Action::Quit) => break,
                    Some(Action::Open(index)) => proptest::prop_assert!(visible.contains(&index)),
                    None => {}
                }
                proptest::prop_assert!(menu.category < Category::MENU.len());
                let rows = menu.row_count();
                proptest::prop_assert!(menu.cursor < rows.max(1));
                if let Some(id) = &menu.expanded {
                    proptest::prop_assert!(menu.entries.iter().any(|entry| &entry.id == id));
                }
            }
        }
    }
}
