use crate::about;
use crate::ai::Model;
use crate::assistant::{Assistant, Item, State, Talk};
use crate::github;
use crate::images::{Images, NoImages, human_size};
use crate::nodes::{NewNodes, Node, can_add_control_plane};
use crate::offers::Offers;
use crate::ops::{Action, MENU, Status};
use crate::picture::Picture;
use crate::plan;
use crate::session::{LineKind, Session, line_kind};
use crate::settings::{BLUE, Field, Form, GROUPS, Kind, Rgb, YELLOW, addon_hint, toggle_item};
use crate::storage::{self, FIELDS, TEMPLATES};
use crate::tools::{self, TOOLS, ToolInfo};
use crate::update;
use std::collections::HashSet;
use anyhow::Result;
use ratatui::Frame;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Flex, Layout, Margin, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph, Wrap};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::time::Duration;

/// A list row: a colored group heading (`None`) or an entry of that group.
type Row<T> = (&'static str, Rgb, Option<T>);

struct Tui {
    session: Session,
    list: ListState,
    rows: Vec<Row<Action>>,
    confirm: Option<(Action, String)>,
    review: Option<Review>,
    /// Lines scrolled up from the end of the log.
    scroll: usize,
    settings: Settings,
    images: ImagePage,
    /// Row on the nodes page while it is open.
    nodes: Option<usize>,
    /// Role (true for a control plane) and size being typed for a new node.
    new_node: Option<(bool, String)>,
    tools: Option<ToolPage>,
    assistant: Option<AssistantPage>,
    about: bool,
    /// Show cluster details instead of the output, scrolled down by this many lines.
    details: Option<usize>,
    /// Quit to start the new version.
    restart: bool,
}

/// The plan of an action before it runs, with the settings it uses.
struct Review {
    action: Action,
    settings: Settings,
    scroll: u16,
}

#[derive(Default)]
struct AssistantPage {
    typed: Editor,
    /// Path of a picture, while it is typed.
    picture: Option<String>,
    /// The list of conversations, while it is open.
    talks: Option<TalkList>,
    /// Lines scrolled up from the end.
    scroll: usize,
}

#[derive(Default)]
struct TalkList {
    list: ListState,
    /// The new name of the chosen one, while it is typed.
    name: Option<String>,
    /// Asks whether to delete the chosen one.
    delete: bool,
}

/// A text of several lines with a cursor.
#[derive(Default)]
struct Editor {
    text: Vec<char>,
    /// Index into `text`, or its length.
    at: usize,
    /// Of the field, when it was drawn last. Up and down go by the rows on the screen.
    width: usize,
}

impl TalkList {
    /// Returns true to close the list.
    fn on_key(&mut self, key: KeyCode, session: &mut Session) -> bool {
        let assistant = &mut session.assistant;
        let Some(talk) = self.list.selected().and_then(|i| assistant.talks.get(i)).cloned() else {
            return true;
        };
        let mut result = Ok(());
        let mut close = false;
        if let Some(name) = &mut self.name {
            match key {
                KeyCode::Char(c) => name.push(c),
                KeyCode::Backspace => _ = name.pop(),
                KeyCode::Esc => self.name = None,
                KeyCode::Enter => {
                    result = assistant.rename(&talk.id, name);
                    self.name = None;
                }
                _ => {}
            }
        } else if std::mem::take(&mut self.delete) {
            if key == KeyCode::Char('y') {
                result = assistant.remove(&talk.id);
                self.list.select(Some(0));
                close = assistant.talks.is_empty();
            }
        } else {
            match key {
                KeyCode::Up => self.list.select_previous(),
                KeyCode::Down => self.list.select_next(),
                KeyCode::Char('r') => self.name = Some(talk.title),
                KeyCode::Char('d') => self.delete = true,
                KeyCode::Esc | KeyCode::F(3) => close = true,
                KeyCode::Enter => {
                    if talk.id != assistant.id {
                        result = assistant.open(&talk.id);
                    }
                    close = true;
                }
                _ => {}
            }
        }
        if let Err(e) = result {
            assistant.notice = format!("{e:#}");
            close = true;
        }
        close
    }

    fn draw(&mut self, f: &mut Frame, body: Rect, assistant: &Assistant) {
        let area = body.inner(Margin::new(4, 2));
        f.render_widget(Clear, area);
        let row = |(i, talk): (usize, &Talk)| {
            let chosen = self.list.selected() == Some(i);
            let mark = if talk.id == assistant.id { "●" } else { " " };
            match &self.name {
                Some(name) if chosen => ListItem::new(format!(" {mark} {name}█")),
                _ if chosen && self.delete => ListItem::new(format!(" {mark} Delete \"{}\" with its pictures? y/n", talk.title).red()),
                _ => ListItem::new(Line::from(vec![format!(" {mark} {}  ", talk.title).into(), talk.age().dim()])),
            }
        };
        let items: Vec<_> = assistant.talks.iter().enumerate().map(row).collect();
        if items.is_empty() {
            return f.render_widget(Paragraph::new(" There are no conversations yet").block(block(" Conversations ")), area);
        }
        let list = List::new(items).block(block(" Conversations ")).highlight_style(Style::new().reversed());
        f.render_stateful_widget(list, area, &mut self.list);
    }
}

impl Editor {
    fn insert(&mut self, text: &str) {
        let new: Vec<char> = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "  ").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let count = new.len();
        self.text.splice(self.at..self.at, new);
        self.at += count;
    }

    fn take(&mut self) -> String {
        self.at = 0;
        std::mem::take(&mut self.text).into_iter().collect()
    }

    /// Start and end of every row on the screen. Together they cover the whole text except the line breaks.
    fn rows(&self) -> Vec<(usize, usize)> {
        let width = self.width.max(1);
        let mut rows = vec![];
        let mut start = 0;
        for line in self.text.split(|c| *c == '\n') {
            let end = start + line.len();
            while end - start > width {
                let row = &self.text[start..start + width];
                let cut = row.iter().rposition(|c| *c == ' ').filter(|i| *i > width / 2).map_or(width, |i| i + 1);
                rows.push((start, start + cut));
                start += cut;
            }
            rows.push((start, end));
            start = end + 1;
        }
        rows
    }

    /// The row with the cursor.
    fn row(&self, rows: &[(usize, usize)]) -> usize {
        rows.iter().rposition(|(start, _)| *start <= self.at).unwrap_or(0)
    }

    fn on_key(&mut self, key: KeyCode) {
        let rows = self.rows();
        let row = self.row(&rows);
        let start = rows[row].0;
        // The end of a broken row is the start of the next one.
        let last = |row: usize| if rows.get(row + 1).is_some_and(|next| next.0 == rows[row].1) { rows[row].1 - 1 } else { rows[row].1 };
        let same_column = |row: usize| (rows[row].0 + self.at - start).min(last(row));
        match key {
            KeyCode::Left => self.at = self.at.saturating_sub(1),
            KeyCode::Right => self.at = (self.at + 1).min(self.text.len()),
            KeyCode::Up if row > 0 => self.at = same_column(row - 1),
            KeyCode::Down if row + 1 < rows.len() => self.at = same_column(row + 1),
            KeyCode::Home => self.at = start,
            KeyCode::End => self.at = last(row),
            KeyCode::Backspace if self.at > 0 => {
                self.at -= 1;
                self.text.remove(self.at);
            }
            KeyCode::Delete if self.at < self.text.len() => _ = self.text.remove(self.at),
            KeyCode::Char(c) => self.insert(c.encode_utf8(&mut [0; 4])),
            _ => {}
        }
    }

    fn lines(&self) -> Vec<Line<'static>> {
        let rows = self.rows();
        let row = self.row(&rows);
        let text = |from: usize, to: usize| self.text[from..to].iter().collect::<String>();
        let line = |(i, &(start, end)): (usize, &(usize, usize))| {
            if i != row {
                Line::from(text(start, end))
            } else if self.at >= end {
                Line::from(text(start, end) + "█")
            } else {
                Line::from(vec![text(start, self.at).into(), text(self.at, self.at + 1).reversed(), text(self.at + 1, end).into()])
            }
        };
        rows.iter().enumerate().map(line).collect()
    }
}

#[derive(Default)]
struct ToolPage {
    /// Index into `TOOLS`.
    tool: usize,
    /// Row in the versions that match `typed`.
    row: usize,
    typed: String,
}

#[derive(Default)]
struct ImagePage {
    open: bool,
    cursor: usize,
    /// Cluster image ids and host image names.
    picked: HashSet<String>,
    /// Text being typed for a pull (`false`) or an archive path (`true`).
    typing: Option<(bool, String)>,
}

struct Settings {
    open: bool,
    form: Result<Form, String>,
    list: ListState,
    rows: Vec<Row<&'static Field>>,
    /// Text typed into the selected field, until Enter or Esc.
    editing: Option<String>,
    /// Addons minikube offers, while their checklist is open.
    addons: Option<(Vec<String>, ListState)>,
    /// Versions of Kubernetes, while the list to choose from is open.
    versions: Option<(Vec<String>, ListState)>,
    models: Option<(Vec<Model>, ListState)>,
    /// The list of models opens as soon as it is read.
    models_wanted: bool,
    /// Editor of the storage classes while it is open.
    classes: Option<ClassPage>,
    message: String,
}

#[derive(Default)]
struct ClassPage {
    class: usize,
    /// Selected field while one class is open.
    field: Option<usize>,
    /// Text typed into that field.
    text: Option<String>,
    /// Selected template while adding a class.
    template: Option<usize>,
}

pub fn run(config: Option<PathBuf>) -> Result<()> {
    let mut app = Tui::new(Session::new(config));
    app.session.assistant.restore();
    let result = ratatui::run(|terminal| -> Result<()> {
        // Else every line of a pasted text would be sent as a request.
        execute!(std::io::stdout(), EnableBracketedPaste)?;
        loop {
            app.session.poll();
            terminal.draw(|f| app.draw(f))?;
            if event::poll(Duration::from_millis(100))? && app.on_event(event::read()?) {
                return Ok(());
            }
        }
    });
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    result?;
    // Only now is the terminal back in its normal state.
    if app.restart { Err(update::restart()?.exec().into()) } else { Ok(()) }
}

fn rgb((r, g, b): Rgb) -> Color {
    Color::Rgb(r, g, b)
}

fn block(title: &'static str) -> Block<'static> {
    Block::bordered().border_type(BorderType::Rounded).border_style(Color::DarkGray).title(title.bold())
}

fn note(text: String) -> Line<'static> {
    Line::from(text).yellow()
}

/// Breaks lines at spaces, and longer words anywhere. Counting the rows is needed to scroll from the end.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = vec![];
    for line in text.lines() {
        let mut rest: Vec<char> = line.chars().filter(|c| !c.is_control()).collect();
        while rest.len() > width {
            let cut = rest[..width].iter().rposition(|c| *c == ' ').filter(|i| *i > width / 2).map_or(width, |i| i + 1);
            rows.push(rest.drain(..cut).collect());
        }
        rows.push(rest.into_iter().collect());
    }
    rows
}

fn default_size() -> String {
    let d = NewNodes::default();
    format!("{} {}", d.cpus, d.memory_mb)
}

fn bar(share: f32, color: Rgb) -> [Span<'static>; 2] {
    let full = (share.clamp(0.0, 1.0) * 20.0).round() as usize;
    [format!("  {}", "█".repeat(full)).fg(rgb(color)), "░".repeat(20 - full).dim()]
}

/// Moves by `step` rows, wrapping around and skipping headings.
fn select<T>(list: &mut ListState, rows: &[Row<T>], step: usize) {
    let mut i = list.selected().unwrap_or(0);
    loop {
        i = (i + step) % rows.len();
        if rows[i].2.is_some() {
            break;
        }
    }
    list.select(Some(i));
}

fn heading(title: &'static str, color: Rgb) -> ListItem<'static> {
    ListItem::new(format!("▌ {title}").bold().fg(rgb(color)))
}

impl Tui {
    fn new(session: Session) -> Self {
        let rows = MENU
            .iter()
            .flat_map(|(group, color, actions)| {
                std::iter::once((*group, *color, None)).chain(actions.iter().map(|a| (a.title(), *color, Some(a.clone()))))
            })
            .collect();
        let fields = |g: &'static crate::settings::Group| g.fields.iter().map(|f| (f.label, g.color, Some(f)));
        let all = GROUPS.iter().flat_map(|g| std::iter::once((g.title, g.color, None)).chain(fields(g)));
        let settings = Settings::new(session.form(), all.collect());
        let list = ListState::default().with_selected(Some(1));
        Self { session, list, rows, confirm: None, review: None, scroll: 0, settings, images: ImagePage::default(), nodes: None, new_node: None, tools: None, assistant: None, about: false, details: Some(0), restart: false }
    }

    /// Returns true to quit.
    fn on_event(&mut self, event: Event) -> bool {
        if let Event::Paste(text) = &event {
            if let Some(editor) = self.editor() {
                editor.insert(text);
                return false;
            }
            // Never as keys: a pasted `y` would agree to something.
            if self.takes_text() {
                text.chars().filter(|c| !c.is_control()).for_each(|c| _ = self.on_key(KeyCode::Char(c)));
            }
            return false;
        }
        let Some(key) = event.as_key_press_event() else { return false };
        // Many terminals send Shift+Enter as a plain Enter, but all know one of these.
        let new_line = match key.code {
            KeyCode::Enter => key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::CONTROL),
            KeyCode::Char('j') => key.modifiers.contains(KeyModifiers::CONTROL),
            _ => false,
        };
        if new_line && let Some(editor) = self.editor() {
            editor.insert("\n");
            return false;
        }
        self.on_key(key.code)
    }

    /// Whether a field of one line is open. In the same order as the pages get their keys.
    fn takes_text(&self) -> bool {
        if self.settings.open {
            return self.settings.typing();
        }
        if let Some(review) = &self.review {
            return review.settings.typing();
        }
        if self.confirm.is_some() {
            return false;
        }
        if self.images.open {
            return self.images.typing.is_some();
        }
        if self.nodes.is_some() {
            return self.new_node.is_some();
        }
        match &self.assistant {
            Some(page) => page.picture.is_some() || page.talks.as_ref().is_some_and(|t| t.name.is_some()),
            None => self.tools.is_some(),
        }
    }

    /// The field for a request, while it takes text.
    fn editor(&mut self) -> Option<&mut Editor> {
        let covered = self.settings.open || self.review.is_some() || self.confirm.is_some() || self.images.open || self.nodes.is_some();
        if covered || self.session.assistant.busy() {
            return None;
        }
        self.assistant.as_mut().filter(|page| page.picture.is_none() && page.talks.is_none()).map(|page| &mut page.typed)
    }

    /// Returns true to quit.
    fn on_key(&mut self, key: KeyCode) -> bool {
        if self.settings.open {
            self.settings.on_key(key, &mut self.session);
            return false;
        }
        if self.review.is_some() {
            self.on_review_key(key);
            return false;
        }
        if self.confirm.is_none() && self.images.open {
            if let Some(action) = self.images.on_key(key, &mut self.session) {
                self.request(action);
            }
            return false;
        }
        if self.confirm.is_none() && self.nodes.is_some() {
            self.on_node_key(key);
            return false;
        }
        if self.confirm.is_none() && self.assistant.is_some() {
            self.on_assistant_key(key);
            return false;
        }
        if self.confirm.is_none() && self.tools.is_some() {
            self.on_tool_key(key);
            return false;
        }
        if self.confirm.is_none() && self.about {
            let url = match key {
                KeyCode::Esc | KeyCode::Char('q' | 'b') => {
                    self.about = false;
                    return false;
                }
                KeyCode::Char('d') => about::docs(),
                KeyCode::Char('s') => about::SOURCE.into(),
                _ => return false,
            };
            if !self.session.browse(&url) {
                self.about = false;
                self.show_output();
            }
            return false;
        }
        if let Some((action, _)) = self.confirm.take() {
            if key == KeyCode::Char('y') {
                self.start(action);
            }
            return false;
        }
        match key {
            // Quitting would cut a running step off from its output.
            KeyCode::Char('q') | KeyCode::Esc => return !self.session.changing(),
            KeyCode::Tab => {
                self.settings.open = true;
                self.session.retry_offers();
                if self.settings.form.is_err() {
                    self.settings.form = self.session.form();
                }
            }
            KeyCode::Char('i') => {
                self.images.open = true;
                self.session.load_images();
            }
            KeyCode::Char('n') => self.nodes = Some(0),
            KeyCode::Char('a') => self.assistant = Some(AssistantPage::default()),
            KeyCode::Char('b') => {
                self.about = true;
                self.session.load_stars();
            }
            KeyCode::Char('t') => {
                self.tools = Some(ToolPage::default());
                self.session.load_tools();
            }
            KeyCode::Char('u') if self.session.updated => {
                self.restart = self.session.running.is_none();
                return self.restart;
            }
            KeyCode::Char('u') => match self.session.new_version().cloned() {
                Some(new) if self.session.running.is_none() => self.request(Action::Update(new)),
                Some(_) => {}
                None => {
                    // The answer appears in the output.
                    self.details = None;
                    self.session.check_update(true);
                }
            },
            KeyCode::Char('o') => self.details = if self.details.is_some() { None } else { Some(0) },
            KeyCode::Down | KeyCode::Char('j') => select(&mut self.list, &self.rows, 1),
            KeyCode::Up | KeyCode::Char('k') => select(&mut self.list, &self.rows, self.rows.len() - 1),
            KeyCode::PageUp if self.details.is_some() => self.details = self.details.map(|n| n.saturating_sub(10)),
            KeyCode::PageDown if self.details.is_some() => {
                let last = self.detail_lines().len().saturating_sub(1);
                self.details = self.details.map(|n| (n + 10).min(last));
            }
            KeyCode::PageUp => self.scroll = (self.scroll + 10).min(self.session.log.len().saturating_sub(1)),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Enter if self.session.running.is_none() => {
                if let Some(action) = self.list.selected().and_then(|i| self.rows[i].2.clone()) {
                    self.request(action);
                }
            }
            _ => {}
        }
        false
    }

    /// Runs the action, or first shows its plan or a question if it has one.
    fn request(&mut self, action: Action) {
        if let Some(keys) = plan::settings_of(&action) {
            self.session.load_facts(&action);
            let fields = keys.iter().filter_map(|k| crate::settings::field(k));
            let rows = std::iter::once(("Settings", crate::settings::CYAN, None))
                .chain(fields.map(|f| (f.label, crate::settings::CYAN, Some(f))))
                .collect();
            self.review = Some(Review { action, settings: Settings::new(self.session.form(), rows), scroll: 0 });
            return;
        }
        match self.session.confirmation(&action) {
            Some(question) => self.confirm = Some((action, question)),
            None => self.start(action),
        }
    }

    fn on_review_key(&mut self, key: KeyCode) {
        let Some(Review { action, settings, scroll }) = &mut self.review else { return };
        if !settings.is_editing() {
            match key {
                KeyCode::Esc | KeyCode::Tab | KeyCode::Char('q') => return self.review = None,
                KeyCode::PageUp => return *scroll = scroll.saturating_sub(5),
                KeyCode::PageDown => return *scroll += 5,
                KeyCode::Char('b') => {
                    if let Action::DiskExtend { backup, .. } = action {
                        *backup = !*backup;
                    }
                    return;
                }
                KeyCode::Char('y') => {
                    let Ok(form) = &mut settings.form else { return };
                    if !matches!(self.session.plan(action, form), Some(Ok(_))) {
                        return;
                    }
                    match self.session.save_and_start(action.clone(), form) {
                        Ok(()) => {
                            if let (Ok(old), Ok(new)) = (&mut self.settings.form, self.session.form()) {
                                old.rebase(new);
                            }
                            self.review = None;
                            self.show_output();
                        }
                        Err(e) => settings.message = format!("ERROR: {e}"),
                    }
                    return;
                }
                // These act on all settings, not only the ones shown here.
                KeyCode::Char('s' | 'd') => return,
                _ => {}
            }
        }
        if settings.form.is_ok() && settings.rows.len() > 1 {
            settings.on_key(key, &mut self.session);
        }
    }

    fn draw_review(&mut self, f: &mut Frame) {
        let Some(Review { action, settings, scroll }) = &mut self.review else { return };
        let [body, message, footer] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1), Constraint::Length(1)]).areas(f.area());
        let plan = match &settings.form {
            Ok(form) => self.session.plan(action, form),
            Err(e) => Some(Err(e.clone())),
        };
        let mut text: Vec<Line> = match &plan {
            None => vec!["Reading the current state...".dim().into()],
            Some(Err(e)) => e.lines().map(|l| Line::from(l.to_string()).red()).collect(),
            Some(Ok(plan)) => {
                let steps = plan.steps.iter().enumerate().map(|(i, s)| Line::from(format!("{}. {s}", i + 1)));
                steps.chain(plan.warnings.iter().map(|w| Line::from(format!("! {w}")).yellow())).collect()
            }
        };
        let mut hint = String::from(if matches!(plan, Some(Ok(_))) { " y apply  Esc cancel  PgUp/PgDn scroll" } else { " Esc cancel" });
        if let Action::DiskExtend { backup, .. } = action {
            text.push(format!("Backup of the disk: {}", if *backup { "yes" } else { "NO" }).bold().into());
            hint.push_str("  b backup on/off");
        }
        let count = settings.rows.len() as u16 - 1;
        let height = if count == 0 || settings.form.is_err() { 0 } else { count + 3 };
        let [top, bottom] = Layout::vertical([Constraint::Fill(1), Constraint::Length(height)]).areas(body);
        let block = block("").title(format!(" {}: what will be done ", action.title()).bold());
        f.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).scroll((*scroll, 0)).block(block), top);
        if height > 0 {
            hint.push_str("  Up/Down select  Enter edit  Left/Right/Space change  r revert");
            // Lists open over the plan, they need the room.
            let area = if settings.is_editing() && settings.editing.is_none() { body } else { bottom };
            settings.draw_in(f, area, message, footer, &hint, None);
        } else {
            f.render_widget(Line::from(hint).dim(), footer);
        }
    }

    fn start(&mut self, action: Action) {
        self.show_output();
        self.session.start(action);
    }

    fn show_output(&mut self) {
        self.scroll = 0;
        self.details = None;
        self.images.open = false;
        self.nodes = None;
        self.tools = None;
        self.assistant = None;
    }

    fn draw(&mut self, f: &mut Frame) {
        if std::mem::take(&mut self.session.settings_changed) {
            match (&mut self.settings.form, self.session.form()) {
                (Ok(old), Ok(new)) => old.rebase(new),
                (form, new) => *form = new,
            }
        }
        if self.settings.open {
            self.session.load_offers();
            self.settings.show_models(&self.session);
            return self.settings.draw(f, self.session.offers.as_ref());
        }
        if self.review.is_some() {
            return self.draw_review(f);
        }
        if self.nodes.is_some() {
            self.draw_nodes(f);
            return self.draw_confirm(f);
        }
        if self.assistant.is_some() {
            return self.draw_assistant(f);
        }
        if self.about {
            self.draw_about(f);
            return self.draw_confirm(f);
        }
        if self.tools.is_some() {
            self.draw_tools(f);
            return self.draw_confirm(f);
        }
        if self.images.open {
            self.images.draw(f, &self.session);
            return self.draw_confirm(f);
        }
        let [body, footer] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(f.area());
        let [menu, right] = Layout::horizontal([Constraint::Length(34), Constraint::Fill(1)]).areas(body);
        let status = self.status_lines();
        let [top, log] =
            Layout::vertical([Constraint::Length(status.len() as u16 + 2), Constraint::Fill(1)]).areas(right);

        let items = self.rows.iter().map(|(title, color, action)| match action {
            None => heading(title, *color),
            Some(action) => {
                let icon = action.icon();
                ListItem::new(Line::from(vec![format!("  {} ", icon.plain).fg(rgb(icon.color)), (*title).into()]))
            }
        });
        let stars = self.session.stars.map_or(String::new(), |n| format!(" ★ {n} on GitHub "));
        let list = List::new(items).block(block(" mkctl ").title_bottom(Line::from(stars).fg(rgb(YELLOW)))).highlight_style(Style::new().bg(Color::Rgb(45, 52, 68)).bold());
        f.render_stateful_widget(list, menu, &mut self.list);
        let news = if self.session.updated {
            Some(" The new version of mkctl is installed: press u to restart ".to_string())
        } else {
            self.session.new_version().map(|new| format!(" mkctl {} is available: press u to update ", new.version))
        };
        let mut frame = block(" Status ");
        if let Some(news) = news {
            frame = frame.title_bottom(Line::from(news).green().bold().right_aligned());
        }
        f.render_widget(Paragraph::new(status).block(frame), top);
        match self.details {
            None => self.draw_log(f, log),
            Some(scroll) => {
                let text = Paragraph::new(self.detail_lines()).scroll((scroll as u16, 0));
                f.render_widget(text.block(block(" Details ")), log);
            }
        }

        let hint = match &self.session.running {
            Some(a) => format!(" Running: {}...  PgUp/PgDn scroll", a.title()),
            None => " ↑↓ select  Enter run  Tab settings  n nodes  i images  t tools  a assistant  b about  u update  o details/output  PgUp/PgDn scroll  q quit".into(),
        };
        f.render_widget(Line::from(hint).dim(), footer);
        self.draw_confirm(f);
    }

    fn cluster_nodes(&self) -> &[Node] {
        match &self.session.status {
            Some(Ok(s)) => &s.nodes,
            _ => &[],
        }
    }

    fn on_node_key(&mut self, key: KeyCode) {
        if let Some((control_plane, text)) = &mut self.new_node {
            match key {
                KeyCode::Char(c) if c.is_ascii_digit() || c == ' ' => text.push(c),
                KeyCode::Backspace => _ = text.pop(),
                KeyCode::Esc => self.new_node = None,
                KeyCode::Enter => {
                    let numbers: Vec<u32> = text.split_whitespace().filter_map(|w| w.parse().ok()).collect();
                    if let [cpus, memory] = numbers[..] {
                        let new = NewNodes { count: 1, control_plane: *control_plane, cpus, memory_mb: memory.into() };
                        self.new_node = None;
                        self.request(Action::NodeAdd(new));
                    }
                }
                _ => {}
            }
            return;
        }
        let last = self.cluster_nodes().len().saturating_sub(1);
        let row = self.nodes.unwrap_or(0).min(last);
        self.nodes = Some(row);
        match key {
            KeyCode::Tab | KeyCode::Esc | KeyCode::Char('q') => self.nodes = None,
            KeyCode::Down | KeyCode::Char('j') => self.nodes = Some((row + 1).min(last)),
            KeyCode::Up | KeyCode::Char('k') => self.nodes = Some(row.saturating_sub(1)),
            _ if self.session.running.is_some() || self.cluster_nodes().is_empty() => {}
            KeyCode::Char('a') => self.new_node = Some((false, default_size())),
            KeyCode::Char('c') if can_add_control_plane(self.cluster_nodes()) => {
                self.new_node = Some((true, default_size()));
            }
            KeyCode::Char('d') if !self.cluster_nodes()[row].primary => {
                self.request(Action::NodeRemove(self.cluster_nodes()[row].name.clone()));
            }
            _ => {}
        }
    }

    fn draw_nodes(&self, f: &mut Frame) {
        let [body, footer] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(f.area());
        let items = self.cluster_nodes().iter().map(|n| {
            let color = if n.ready { crate::settings::BLUE } else { crate::settings::RED };
            let primary = if n.primary { ", primary" } else { "" };
            let mut lines = vec![Line::from(vec![
                format!("▌ {}", n.name).bold().fg(rgb(color)),
                format!("  {}, {}{primary}, {}", n.state(), n.role(), n.ip).into(),
            ])];
            if !n.problems.is_empty() {
                lines.push(Line::from(format!("  {}", n.problems.join(", "))).yellow());
            }
            for (label, value, share) in n.meters() {
                let mut line = vec![format!("  {label:<10}").dim(), format!("{value:<26}").into()];
                line.extend(bar(share, color));
                lines.push(line.into());
            }
            let facts = std::iter::once(("Requests", n.requests())).chain(n.facts.iter().cloned());
            lines.extend(facts.map(|(label, value)| Line::from(vec![format!("  {label:<10}").dim(), value.into()])));
            lines.push(Line::default());
            ListItem::new(lines)
        });
        let title = if self.cluster_nodes().is_empty() { " Nodes: shown while the cluster is running " } else { " Nodes " };
        let list = List::new(items).block(block(title)).highlight_style(Style::new().bg(Color::Rgb(45, 52, 68)));
        f.render_stateful_widget(list, body, &mut ListState::default().with_selected(self.nodes));
        if let Some((_, text)) = &self.new_node {
            let line = format!(" New node, CPUs and memory in MB: {text}█   Enter add  Esc cancel");
            return f.render_widget(Line::from(line).bold(), footer);
        }
        let hint = if can_add_control_plane(self.cluster_nodes()) {
            " Up/Down select  a add worker  c add control plane  d delete node  Tab back"
        } else {
            " Up/Down select  a add worker  d delete node  Tab back"
        };
        f.render_widget(Line::from(hint).dim(), footer);
    }

    fn tool_info(&self) -> Option<&ToolInfo> {
        self.session.tools.as_ref()?.as_ref().ok()?.get(self.tools.as_ref()?.tool)
    }

    fn on_tool_key(&mut self, key: KeyCode) {
        let info = self.tool_info();
        let typed = self.tools.as_ref().map_or("", |p| &p.typed);
        let versions: Vec<String> = info.map_or(vec![], |i| i.matching(typed).into_iter().map(String::from).collect());
        let tool = info.map(|i| i.tool);
        let idle = self.session.running.is_none();
        let Some(page) = &mut self.tools else { return };
        let last = versions.len().saturating_sub(1);
        match key {
            KeyCode::Esc | KeyCode::Char('q') => self.tools = None,
            KeyCode::Tab | KeyCode::Left | KeyCode::Right => {
                let step = if key == KeyCode::Left { TOOLS.len() - 1 } else { 1 };
                *page = ToolPage { tool: (page.tool + step) % TOOLS.len(), ..Default::default() };
            }
            KeyCode::Down => page.row = (page.row + 1).min(last),
            KeyCode::Up => page.row = page.row.saturating_sub(1),
            KeyCode::PageDown => page.row = (page.row + 10).min(last),
            KeyCode::PageUp => page.row = page.row.saturating_sub(10),
            KeyCode::Char(c) if c.is_ascii_alphanumeric() || ".-".contains(c) => {
                page.typed.push(c);
                page.row = 0;
            }
            KeyCode::Backspace => {
                page.typed.pop();
                page.row = 0;
            }
            KeyCode::Enter if idle => {
                // A version that is not in the list, such as a beta, is installed as typed.
                let version = versions.get(page.row).cloned().unwrap_or(page.typed.clone());
                if let Some(tool) = tool.filter(|_| !version.is_empty()) {
                    self.request(Action::InstallTools(vec![(tool, version)]));
                }
            }
            _ => {}
        }
    }

    fn on_assistant_key(&mut self, key: KeyCode) {
        let Some(page) = &mut self.assistant else { return };
        let asking = self.session.assistant.asking().is_some();
        let busy = self.session.assistant.busy();
        if let Some(talks) = &mut page.talks {
            if talks.on_key(key, &mut self.session) {
                page.talks = None;
                page.scroll = 0;
            }
            return;
        }
        if let Some(path) = &mut page.picture {
            match key {
                KeyCode::Char(c) => path.push(c),
                KeyCode::Backspace => _ = path.pop(),
                KeyCode::Esc => page.picture = None,
                KeyCode::Enter => {
                    // A file dropped on a terminal comes in quotes or with escaped spaces.
                    let path = page.picture.take().unwrap_or_default().trim().trim_matches(['\'', '"']).replace("\\ ", " ");
                    if path.is_empty() {
                        self.session.assistant.attached.pop();
                    } else {
                        self.session.assistant.attach(move || Picture::load(&tools::expand(&path)));
                    }
                }
                _ => {}
            }
            return;
        }
        match key {
            // The conversation goes on and is there when the page is opened again.
            KeyCode::Esc => self.assistant = None,
            KeyCode::PageUp => page.scroll += 10,
            KeyCode::PageDown => page.scroll = page.scroll.saturating_sub(10),
            KeyCode::Char('y') if asking => {
                page.scroll = 0;
                self.session.approve();
            }
            KeyCode::Char('n') if asking => self.session.assistant.refuse(),
            KeyCode::Char('s') if busy => self.session.assistant.stop(),
            KeyCode::F(2) if !self.session.assistant.changing() => self.session.assistant.clear(),
            KeyCode::F(3) => {
                self.session.assistant.list();
                page.talks = Some(TalkList { list: ListState::default().with_selected(Some(0)), ..Default::default() });
            }
            _ if busy => {}
            KeyCode::F(4) => page.picture = Some(String::new()),
            // The text stays while a picture is still being read.
            KeyCode::Enter if self.session.assistant.attaching > 0 => {}
            KeyCode::Enter => {
                page.scroll = 0;
                self.session.assistant.send(&page.typed.take());
            }
            _ => page.typed.on_key(key),
        }
    }

    fn assistant_lines(&self, width: usize, height: usize) -> Vec<Line<'static>> {
        let mut lines: Vec<Line> = vec![];
        let mut add = |text: &str, indent: &str, style: Style| {
            lines.extend(wrap(text, width.saturating_sub(indent.len())).into_iter().map(|l| Line::styled(format!("{indent}{l}"), style)));
        };
        let assistant = &self.session.assistant;
        let plain = Style::new();
        for item in &assistant.items {
            match item {
                Item::User(text) => add(text, "> ", plain.bold().fg(rgb(BLUE))),
                Item::Model(text) => add(text, "", plain),
                Item::Picture(n) => add(&format!("[{}]", assistant.pictures.get(*n).map_or("picture", |(_, p)| &p.name)), "> ", plain.fg(rgb(BLUE))),
                Item::Error(text) => add(text, "", plain.red()),
                Item::Command { call, state, output } => {
                    let (word, style) = match state {
                        State::Waiting => ("waiting", plain.dim()),
                        State::Asking if call.is_dangerous() => ("deletes or replaces something: run it? y/n", plain.red().bold()),
                        State::Asking => ("run it? y/n", plain.yellow().bold()),
                        State::Running => ("running, s stops it", plain.cyan()),
                        State::Done => ("done", plain.green()),
                        State::Failed => ("failed", plain.red()),
                        State::Refused => ("not run", plain.dim()),
                    };
                    add(&format!("$ {}", call.line()), "  ", plain.cyan());
                    if *state == State::Asking {
                        add(&call.input, "  | ", plain);
                        if call.program == "settings" {
                            add(&self.session.setting_changes(call).join("\n"), "  | ", plain);
                        }
                    }
                    // The rest is what the model reads.
                    let rows: Vec<_> = output.lines().collect();
                    let shown = match state {
                        // Room for the command itself and what follows it.
                        State::Running => height.saturating_sub(8).max(6),
                        State::Failed => (height / 2).max(6),
                        _ => 0,
                    };
                    add(&rows[rows.len().saturating_sub(shown)..].join("\n"), "    ", plain.dim());
                    add(&if call.why.is_empty() { word.to_string() } else { format!("{word}: {}", call.why) }, "  ", style);
                }
            }
            add(" ", "", plain);
        }
        if !assistant.draft.trim().is_empty() {
            add(assistant.draft.trim(), "", plain);
            add(" ", "", plain);
        }
        if assistant.thinking() {
            add("Thinking...", "", plain.dim());
        }
        if assistant.items.is_empty() {
            add("Describe in your own words what you need, for example: install PostgreSQL with a 5 GB volume into the namespace shop.\n \n\
It looks at the cluster by itself. Before any change it shows the command, and you decide.\n\
What you write, your pictures and what the commands print are sent to the model named above.", "", plain.dim());
        }
        lines
    }

    fn draw_assistant(&mut self, f: &mut Frame) {
        let area = f.area();
        let mut typed = vec![Line::from("")];
        let mut cursor = 0;
        if let Some(editor) = self.editor() {
            // One column is left for the cursor at the end of a full row.
            editor.width = area.width.saturating_sub(3) as usize;
            typed = editor.lines();
            cursor = editor.row(&editor.rows());
        }
        // The field grows with the text, and then it scrolls with the cursor.
        let size = typed.len().min((area.height / 3).max(1) as usize);
        let from = (cursor + 1).saturating_sub(size);
        let field = Constraint::Length(size as u16 + 2);
        let [body, input, footer] = Layout::vertical([Constraint::Fill(1), field, Constraint::Length(1)]).areas(area);
        let lines = self.assistant_lines(body.width.saturating_sub(2) as usize, body.height as usize);
        let name = self.session.assistant.title();
        let title = format!(" Assistant: {}{}{name} ", self.session.assistant_name(), if name.is_empty() { "" } else { "  ·  " });
        let used = self.session.assistant.usage.text();
        let used = if used.is_empty() { used } else { format!(" {used} ") };
        let busy = self.session.assistant.busy();
        let asking = self.session.assistant.asking().is_some();
        let Some(page) = &mut self.assistant else { return };
        let height = body.height.saturating_sub(2) as usize;
        page.scroll = page.scroll.min(lines.len().saturating_sub(height));
        let end = lines.len() - page.scroll;
        f.render_widget(Paragraph::new(lines[end.saturating_sub(height)..end].to_vec()).block(block("").title(title.bold()).title_bottom(Line::from(used).dim().right_aligned())), body);
        let assistant = &self.session.assistant;
        let mut label = vec![" Your request ".bold()];
        label.extend(assistant.attached.iter().map(|p| format!("[{}] ", p.name).fg(rgb(BLUE))));
        if assistant.attaching > 0 {
            label.push("reading a picture... ".dim());
        }
        if !assistant.notice.is_empty() {
            label.push(format!("{} ", assistant.notice).red());
        }
        f.render_widget(Paragraph::new(typed[from..from + size].to_vec()).block(block("").title(Line::from(label))), input);
        if let Some(path) = &page.picture {
            // The end of a long path is what is being typed.
            let skip = path.chars().count().saturating_sub(input.width.saturating_sub(3) as usize);
            let shown: String = path.chars().skip(skip).chain(['█']).collect();
            f.render_widget(Clear, input);
            f.render_widget(Paragraph::new(shown).block(block(" Picture: path of a PNG, JPEG, WebP or GIF file ")), input);
        }
        if let Some(talks) = &mut page.talks {
            talks.draw(f, body, assistant);
        }
        let hint = match (asking, busy) {
            _ if page.picture.is_some() => " Enter add  empty: remove the last one  Esc cancel",
            _ if page.talks.is_some() => " Enter open  r rename  d delete  Esc back",
            (true, _) => " y run  n do not run  PgUp/PgDn scroll  Esc back",
            (_, true) => " s stop  PgUp/PgDn scroll  Esc back, the work goes on",
            _ => " Enter send  Alt+Enter new line  F2 new  F3 conversations  F4 picture  PgUp/PgDn  Esc back",
        };
        f.render_widget(Line::from(hint).dim(), footer);
    }

    fn draw_about(&self, f: &mut Frame) {
        let [body, footer] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(f.area());
        let stars = self.session.stars.map_or("?".to_string(), |n| n.to_string());
        let text = vec![
            Line::from(vec!["mkctl ".bold(), format!("{}, license {}", update::CURRENT, about::LICENSE).into()]),
            Line::default(),
            about::TEXT.into(),
            Line::default(),
            Line::from(vec!["Documentation  ".dim(), about::docs().fg(rgb(BLUE))]),
            Line::from(vec!["Source code    ".dim(), about::SOURCE.fg(rgb(BLUE))]),
            Line::from(vec!["Stars          ".dim(), format!("★ {stars}").fg(rgb(YELLOW)), "  Press s and add yours on the page".into()]),
        ];
        f.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block(" About ")), body);
        f.render_widget(Line::from(" d documentation  s source code and star  Esc back").dim(), footer);
    }

    fn draw_tools(&self, f: &mut Frame) {
        let Some(page) = &self.tools else { return };
        let mut top = vec![];
        let mut items = vec![];
        match (&self.session.tools, self.tool_info()) {
            (Some(Err(e)), _) => top.push(Line::from(e.clone()).red()),
            (_, None) => top.push("Loading...".into()),
            (_, Some(info)) => {
                top.push(Line::from(info.tool.about()).dim());
                for (path, version) in &info.copies {
                    top.push(Line::from(vec![format!("{version:<12}").bold(), tools::short(path).dim()]));
                }
                if info.copies.is_empty() {
                    top.push(note("Not installed".into()));
                }
                if let Err(e) = &info.available {
                    top.push(note(format!("Cannot list versions, type one instead: {e}")));
                }
                let versions = info.matching(&page.typed);
                let chosen = versions.get(page.row).copied().unwrap_or(&page.typed);
                top.extend(info.warning(chosen).map(note));
                items = versions
                    .iter()
                    .map(|v| format!(" {v}{}", if info.version() == Some(v) { "  installed" } else { "" }))
                    .collect();
            }
        }
        let [head, body, footer] =
            Layout::vertical([Constraint::Length(top.len() as u16 + 2), Constraint::Fill(1), Constraint::Length(1)])
                .areas(f.area());
        let names = TOOLS.iter().enumerate().map(|(i, t)| if i == page.tool { format!("[{}]", t.name()) } else { t.name().into() });
        let title = format!(" {} ", names.collect::<Vec<_>>().join("  "));
        f.render_widget(Paragraph::new(top).block(block("").title(title.bold())), head);
        let list = List::new(items).block(block(" Versions ")).highlight_style(Style::new().reversed());
        f.render_stateful_widget(list, body, &mut ListState::default().with_selected(Some(page.row)));
        let hint = format!(" Version: {}█   Up/Down select  Enter install  Tab next tool  Esc back", page.typed);
        f.render_widget(Line::from(hint).dim(), footer);
    }

    fn draw_confirm(&self, f: &mut Frame) {
        if let Some((_, question)) = &self.confirm {
            let [area] = Layout::horizontal([Constraint::Max(84)]).flex(Flex::Center).areas(f.area());
            let [area] = Layout::vertical([Constraint::Length(question.lines().count() as u16 + 5)]).flex(Flex::Center).areas(area);
            f.render_widget(Clear, area);
            let mut text: Vec<Line> = question.lines().map(Line::from).collect();
            text.extend([Line::from(""), Line::from("y = yes, any other key = no").bold()]);
            let block = block(" Confirm ").border_style(Color::Red);
            f.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }).block(block), area);
        }
    }

    fn status_lines(&self) -> Vec<Line<'static>> {
        match &self.session.status {
            None => vec!["Loading...".into()],
            Some(Err(e)) => vec![Line::from(e.clone()).red()],
            Some(Ok(s)) => s
                .rows
                .iter()
                .map(|(name, value)| Line::from(vec![format!("{name:<12}").dim(), value.clone().into()]))
                .chain(s.warnings.iter().map(|w| Line::from(format!("! {w}")).yellow()))
                .collect(),
        }
    }

    fn detail_lines(&self) -> Vec<Line<'static>> {
        let Some(Ok(status)) = &self.session.status else { return vec![] };
        let mut out = vec![];
        for section in &status.sections {
            out.push(Line::from(format!("▌ {}", section.title)).bold().fg(rgb(section.color)));
            let width = section.rows.iter().map(|r| r.name.chars().count()).max().unwrap_or(0) + 2;
            for r in &section.rows {
                let mut line = vec![format!("  {:<width$}", r.name).dim(), r.value.clone().into()];
                if let Some(usage) = r.usage {
                    line.extend(bar(usage, section.color));
                }
                out.push(line.into());
            }
        }
        out
    }

    fn draw_log(&self, f: &mut Frame, area: Rect) {
        let height = area.height.saturating_sub(2) as usize;
        let end = self.session.log.len().saturating_sub(self.scroll);
        let lines: Vec<Line> = self.session.log[end.saturating_sub(height)..end]
            .iter()
            .map(|l| {
                let line = Line::from(l.as_str());
                match line_kind(l) {
                    LineKind::Heading => line.bold(),
                    LineKind::Command => line.cyan(),
                    LineKind::Ok => line.green(),
                    LineKind::Error => line.red(),
                    LineKind::Plain => line,
                }
            })
            .collect();
        f.render_widget(Paragraph::new(lines).block(block(" Output ")), area);
    }
}

/// Something that can be ticked on the images page.
struct Entry {
    key: String,
    name: String,
    note: String,
    host: bool,
    locked: bool,
}

impl ImagePage {
    fn entries(session: &Session) -> Vec<Entry> {
        let Some(Ok(images)) = &session.images else { return vec![] };
        let cluster = images.cluster.iter().flatten().map(|i| Entry {
            key: i.id.clone(),
            name: i.name().to_string(),
            note: format!("{:>10}  {}", human_size(i.size), if i.used { "used" } else { "unused" }),
            host: false,
            locked: i.used,
        });
        let host = images.host.iter().flatten().map(|i| Entry {
            key: i.name.clone(),
            name: i.name.clone(),
            note: format!("{:>10}", i.size),
            host: true,
            locked: false,
        });
        cluster.chain(host).collect()
    }

    /// Returns an action to run.
    fn on_key(&mut self, key: KeyCode, session: &mut Session) -> Option<Action> {
        if let Some((archive, text)) = &mut self.typing {
            match key {
                KeyCode::Char(c) => text.push(c),
                KeyCode::Backspace => _ = text.pop(),
                KeyCode::Esc => self.typing = None,
                KeyCode::Enter => {
                    let (archive, text) = (*archive, text.trim().to_string());
                    self.typing = None;
                    return match (text.is_empty(), archive) {
                        (true, _) => None,
                        (_, true) => Some(Action::ImageLoadArchive(text.into())),
                        (_, false) => Some(Action::ImagePull(text)),
                    };
                }
                _ => {}
            }
            return None;
        }
        let entries = Self::entries(session);
        let last = entries.len().saturating_sub(1);
        self.cursor = self.cursor.min(last);
        // Everything else here changes the cluster.
        let idle = session.running.is_none() && matches!(&session.images, Some(Ok(i)) if i.cluster.is_ok());
        match key {
            KeyCode::Tab | KeyCode::Esc | KeyCode::Char('q') => self.open = false,
            KeyCode::Down | KeyCode::Char('j') => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(e) = entries.get(self.cursor).filter(|e| !e.locked)
                    && !self.picked.remove(&e.key)
                {
                    self.picked.insert(e.key.clone());
                }
            }
            KeyCode::Char('u') => {
                self.picked.extend(entries.into_iter().filter(|e| !e.host && !e.locked).map(|e| e.key));
            }
            KeyCode::Char('r') => session.load_images(),
            KeyCode::Char('p') if idle => self.typing = Some((false, String::new())),
            KeyCode::Char('a') if idle => self.typing = Some((true, String::new())),
            KeyCode::Char('l') if idle => {
                let names: Vec<_> =
                    entries.into_iter().filter(|e| e.host && self.picked.contains(&e.key)).map(|e| e.key).collect();
                return (!names.is_empty()).then_some(Action::ImageLoad(names));
            }
            KeyCode::Char('d') if idle => {
                let Some(Ok(images)) = &session.images else { return None };
                let list: Vec<_> =
                    images.cluster.iter().flatten().filter(|i| !i.used && self.picked.contains(&i.id)).cloned().collect();
                return (!list.is_empty()).then_some(Action::ImageRemove(list));
            }
            _ => {}
        }
        None
    }

    fn draw(&mut self, f: &mut Frame, session: &Session) {
        let [body, message, footer] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1), Constraint::Length(1)]).areas(f.area());
        let entries = Self::entries(session);
        self.cursor = self.cursor.min(entries.len().saturating_sub(1));
        let width = (body.width as usize).saturating_sub(32);
        let (mut items, mut row) = (vec![], 0);
        for (i, e) in entries.iter().enumerate() {
            if i == 0 || entries[i - 1].host != e.host {
                let (title, color) =
                    if e.host { ("Docker images on this host", crate::settings::ORANGE) } else { ("In the cluster", crate::settings::BLUE) };
                items.push(heading(title, color));
            }
            if i == self.cursor {
                row = items.len();
            }
            let mark = if e.locked { "   " } else if self.picked.contains(&e.key) { "[x]" } else { "[ ]" };
            let name: String = e.name.chars().take(width).collect();
            items.push(ListItem::new(Line::from(vec![format!(" {mark} {name:<width$}").into(), e.note.clone().dim()])));
        }
        let title = if session.images_loading { " Images (loading) " } else { " Images " };
        let list = List::new(items).block(block(title)).highlight_style(Style::new().bg(Color::Rgb(45, 52, 68)));
        f.render_stateful_widget(list, body, &mut ListState::default().with_selected(Some(row)));
        let text = match (&self.typing, &session.images) {
            (Some((true, text)), _) => Line::from(format!(" Archive path: {text}█")).bold(),
            (Some((false, text)), _) => Line::from(format!(" Image to pull: {text}█")).bold(),
            (_, Some(Err(e))) => Line::from(format!(" {e}")).red(),
            (_, Some(Ok(Images { cluster: Err(NoImages::Down(why)), .. }))) => note(format!(" {why}")),
            (_, Some(Ok(Images { cluster: Err(NoImages::Failed(e)), .. }))) => Line::from(format!(" {e}")).red(),
            (_, Some(Ok(i))) if i.host.is_err() => Line::from(" Docker images on this host are not available").yellow(),
            _ => Line::default(),
        };
        f.render_widget(text, message);
        let hint = " Space select  u select unused  d delete  l load from host  p pull  a archive  r refresh  Tab back";
        f.render_widget(Line::from(hint).dim(), footer);
    }
}

/// Lists are edited on one line; `;` never separates items inside minikube values.
const LIST_SEPARATOR: &str = "; ";

impl Settings {
    fn new(form: Result<Form, String>, rows: Vec<Row<&'static Field>>) -> Self {
        let list = ListState::default().with_selected(Some(1));
        Self { open: false, form, list, rows, editing: None, addons: None, versions: None, models: None, models_wanted: false, classes: None, message: String::new() }
    }

    fn typing(&self) -> bool {
        self.editing.is_some() || self.classes.as_ref().is_some_and(|c| c.text.is_some())
    }

    /// Keys go to a text or a list that is open inside the page.
    fn is_editing(&self) -> bool {
        self.editing.is_some() || self.addons.is_some() || self.versions.is_some() || self.models.is_some() || self.classes.is_some()
    }

    fn on_key(&mut self, key: KeyCode, session: &mut Session) {
        let Ok(form) = &mut self.form else {
            self.open = false;
            return;
        };
        let Some(field) = self.list.selected().and_then(|i| self.rows[i].2) else { return };
        let value = form.values.get_mut(field.key).expect("every field has a value");
        if let Some(page) = &mut self.classes {
            if page.on_key(key, value) {
                self.classes = None;
            }
            return;
        }
        if let Some((names, list)) = &mut self.addons {
            let i = list.selected().unwrap_or(0);
            match key {
                KeyCode::Down | KeyCode::Char('j') => list.select(Some((i + 1) % names.len())),
                KeyCode::Up | KeyCode::Char('k') => list.select(Some((i + names.len() - 1) % names.len())),
                KeyCode::Char(' ') => toggle_item(value, &names[i]),
                KeyCode::Enter | KeyCode::Esc | KeyCode::Tab | KeyCode::Char('q') => self.addons = None,
                _ => {}
            }
            return;
        }
        if let Some((versions, list)) = &mut self.versions {
            let (i, last) = (list.selected().unwrap_or(0), versions.len() - 1);
            match key {
                KeyCode::Down | KeyCode::Char('j') => list.select(Some((i + 1).min(last))),
                KeyCode::Up | KeyCode::Char('k') => list.select(Some(i.saturating_sub(1))),
                KeyCode::PageDown => list.select(Some((i + 10).min(last))),
                KeyCode::PageUp => list.select(Some(i.saturating_sub(10))),
                KeyCode::Enter => {
                    *value = versions[i].clone();
                    self.versions = None;
                }
                KeyCode::Esc | KeyCode::Tab | KeyCode::Char('q') => self.versions = None,
                _ => {}
            }
            return;
        }
        if let Some((models, list)) = &mut self.models {
            let (i, last) = (list.selected().unwrap_or(0), models.len() - 1);
            match key {
                KeyCode::Down | KeyCode::Char('j') => list.select(Some((i + 1).min(last))),
                KeyCode::Up | KeyCode::Char('k') => list.select(Some(i.saturating_sub(1))),
                KeyCode::PageDown => list.select(Some((i + 10).min(last))),
                KeyCode::PageUp => list.select(Some(i.saturating_sub(10))),
                KeyCode::Enter => {
                    *value = models[i].id.clone();
                    self.models = None;
                }
                KeyCode::Char('e') => {
                    self.editing = Some(value.clone());
                    self.models = None;
                }
                KeyCode::Esc | KeyCode::Tab | KeyCode::Char('q') => self.models = None,
                _ => {}
            }
            return;
        }
        if let Some(text) = &mut self.editing {
            match key {
                KeyCode::Char(c) => text.push(c),
                KeyCode::Backspace => _ = text.pop(),
                KeyCode::Enter => {
                    *value = match field.kind {
                        Kind::List => text.split(';').map(str::trim).collect::<Vec<_>>().join("\n"),
                        _ => text.trim().to_string(),
                    };
                    if field.kind == Kind::Iso {
                        let url = value.clone();
                        form.set_iso(url);
                    }
                    self.editing = None;
                }
                KeyCode::Esc => self.editing = None,
                _ => {}
            }
            return;
        }
        self.message.clear();
        self.models_wanted = false;
        match key {
            KeyCode::Tab | KeyCode::Esc | KeyCode::Char('q') => self.open = false,
            KeyCode::Down | KeyCode::Char('j') => select(&mut self.list, &self.rows, 1),
            KeyCode::Up | KeyCode::Char('k') => select(&mut self.list, &self.rows, self.rows.len() - 1),
            KeyCode::PageDown | KeyCode::PageUp => {
                let tabs: Vec<usize> = (0..self.rows.len()).filter(|i| self.rows[*i].2.is_none()).collect();
                let step = if key == KeyCode::PageDown { 1 } else { tabs.len() - 1 };
                self.list.select(Some(tabs[(self.tab() + step) % tabs.len()] + 1));
            }
            KeyCode::Char('s') => {
                self.message = session.save(form).unwrap_or_else(|e| format!("ERROR: {e}"));
            }
            KeyCode::Char('r') => form.revert(),
            KeyCode::Char('d') => form.load_defaults(),
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right => match field.kind {
                Kind::Addons => match &session.status {
                    Some(Ok(Status { addons: Some(Ok(known)), .. })) if !known.is_empty() => {
                        let mut names: Vec<_> = known.keys().cloned().collect();
                        names.extend(value.lines().filter(|l| !known.contains_key(*l)).map(String::from));
                        self.addons = Some((names, ListState::default().with_selected(Some(0))));
                    }
                    Some(Ok(Status { addons: Some(Err(e)), .. })) => self.message = format!("ERROR: {e}"),
                    _ => self.message = "Still reading the addon list, try again".into(),
                },
                Kind::KubernetesVersion => match session.offers.as_ref().map(|o| &o.kubernetes) {
                    Some(Ok(versions)) => {
                        let now = versions.iter().position(|v| v == value).unwrap_or(0);
                        self.versions = Some((versions.clone(), ListState::default().with_selected(Some(now))));
                    }
                    Some(Err(e)) => self.message = format!("ERROR: cannot list the versions: {e}"),
                    None => self.message = "Still reading the versions, try again".into(),
                },
                Kind::Model if !matches!(key, KeyCode::Left | KeyCode::Right) => {
                    self.models_wanted = true;
                    // After an error it is asked again.
                    if !matches!(session.models(form), Some(Ok(_))) {
                        session.load_models(form);
                        self.message = "Asking which models there are...".into();
                    }
                }
                Kind::StorageClasses => self.classes = Some(ClassPage::default()),
                Kind::Switch(_) => *value = (value != "true").to_string(),
                Kind::InstallDir if key != KeyCode::Enter => {
                    let dirs: Vec<_> = tools::search_dirs().iter().map(|d| tools::short(&d.path)).collect();
                    let dirs: Vec<_> = dirs.iter().map(String::as_str).collect();
                    if !dirs.is_empty() {
                        cycle(value, &dirs, key == KeyCode::Left);
                    }
                }
                Kind::Choice(options) => {
                    cycle(value, options, key == KeyCode::Left);
                    // A model of one provider means nothing to another.
                    if field.key == "ai_provider" {
                        form.values.insert("ai_model", String::new());
                    }
                }
                Kind::Suggest(options) if key != KeyCode::Enter => cycle(value, options, key == KeyCode::Left),
                _ if matches!(key, KeyCode::Left | KeyCode::Right) => {}
                Kind::Secret => self.editing = Some(String::new()),
                _ => self.editing = Some(value.replace('\n', LIST_SEPARATOR)),
            },
            _ => {}
        }
    }

    /// Opens the list of models that was asked for, or the field to type a name if there is no list.
    fn show_models(&mut self, session: &Session) {
        let Ok(form) = &self.form else { return };
        let Some(models) = session.models(form).filter(|_| self.models_wanted) else { return };
        self.models_wanted = false;
        let value = &form.values["ai_model"];
        match models {
            Ok(models) => {
                let now = models.iter().position(|m| m.id == *value).unwrap_or(0);
                self.models = Some((models.clone(), ListState::default().with_selected(Some(now))));
                self.message.clear();
            }
            Err(e) => {
                self.message = format!("ERROR: cannot list the models, type a name: {}", e.replace('\n', " "));
                self.editing = Some(value.clone());
            }
        }
    }

    /// Index of the settings group the selected row belongs to; only that group is shown.
    fn tab(&self) -> usize {
        let selected = self.list.selected().unwrap_or(0);
        self.rows[..=selected].iter().filter(|r| r.2.is_none()).count() - 1
    }

    fn draw(&mut self, f: &mut Frame, offers: Option<&Offers>) {
        let [body, message, footer] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1), Constraint::Length(1)]).areas(f.area());
        let hint = " Up/Down select  PgUp/PgDn tab  Enter edit  Left/Right/Space change  s save  r revert  d defaults  Tab back";
        self.draw_in(f, body, message, footer, hint, offers);
    }

    fn draw_in(&mut self, f: &mut Frame, body: Rect, message: Rect, footer: Rect, keys: &str, offers: Option<&Offers>) {
        let tab = self.tab();
        let form = match &self.form {
            Ok(form) => form,
            Err(e) => {
                let text = Paragraph::new(e.as_str()).red().wrap(Wrap { trim: true });
                f.render_widget(text.block(block(" Settings: cannot read the config ")), body);
                f.render_widget(Line::from(" Any key goes back").dim(), footer);
                return;
            }
        };
        let selected = self.list.selected();
        let tabs: Vec<usize> = (0..self.rows.len()).filter(|i| self.rows[*i].2.is_none()).collect();
        let (start, end) = (tabs[tab], tabs.get(tab + 1).copied().unwrap_or(self.rows.len()));
        let shown = self.rows.iter().enumerate().take(end).skip(start);
        let items = shown.map(|(i, (label, color, field))| {
            let Some(field) = field else { return heading(label, *color) };
            let mark = if form.is_changed(field.key) { "•" } else { " " };
            let value = &form.values[field.key];
            let shown = match (&self.editing, field.kind) {
                (Some(text), Kind::Secret) if selected == Some(i) => Span::from(format!("{}█", "•".repeat(text.chars().count()))).bold(),
                (_, Kind::Secret) if !value.is_empty() => "set, hidden".into(),
                (Some(text), _) if selected == Some(i) => Span::from(format!("{text}█")).bold(),
                (_, Kind::Switch(_)) if value == "true" => "on".fg(rgb(*color)),
                (_, Kind::Switch(_)) => "off".dim(),
                (_, Kind::StorageClasses) => {
                    let classes = storage::from_form(value);
                    let names: Vec<_> = classes.iter().filter(|c| c.enabled).map(|c| c.name.as_str()).collect();
                    if names.is_empty() { "(none)".dim() } else { names.join(LIST_SEPARATOR).into() }
                }
                _ if value.is_empty() => format!("({})", if field.hint.is_empty() { "not set" } else { field.hint }).dim(),
                _ => value.replace('\n', LIST_SEPARATOR).into(),
            };
            ListItem::new(Line::from(vec![mark.fg(rgb(*color)), format!(" {label:<36}").into(), shown]))
        });
        let all = tabs.len() > 1;
        let mut frame = block(if all { " Settings " } else { "" });
        if all {
            frame = frame.title(format!(" {} of {} ", tab + 1, tabs.len()).dim());
        }
        let list = List::new(items).block(frame).highlight_style(Style::new().bg(Color::Rgb(45, 52, 68)));
        let mut state = ListState::default().with_selected(selected.map(|s| s - start));
        f.render_stateful_widget(list, body, &mut state);
        if let Some(field) = self.rows[start..end].iter().filter_map(|r| r.2).find(|f| f.kind == Kind::InstallDir) {
            let [_, area] = Layout::vertical([Constraint::Length(4), Constraint::Fill(1)]).areas(body);
            draw_dirs(f, area.inner(Margin::new(2, 1)), &form.values[field.key]);
        }
        let note = match (self.message.as_str(), form.dirty()) {
            ("", true) if !all => Line::from(" The changed settings are saved when you apply").yellow(),
            ("", false) if !all => Line::default(),
            ("", true) => Line::from(" Unsaved changes").yellow(),
            ("", false) => Line::from(" Cluster parameters are used when a new cluster is deployed").dim(),
            (m, _) if m.starts_with("ERROR") => Line::from(format!(" {m}")).red(),
            (m, _) => Line::from(format!(" {m}")).green(),
        };
        let addon = self.addons.as_ref().and_then(|(names, list)| names.get(list.selected()?));
        let about = addon.and_then(|name| addon_hint(name)).map(|hint| Line::from(format!(" {hint}")).cyan());
        let field = selected.and_then(|i| self.rows[i].2).filter(|_| self.message.is_empty());
        let chosen = field.and_then(|field| offers?.note(field.key, &form.values));
        let chosen = chosen.map(|n| if n.warning { Line::from(format!(" {}", n.text)).yellow() } else { Line::from(format!(" {}", n.text)).green() });
        let token = field.filter(|f| f.kind == Kind::Secret).and_then(|_| github::limit_note());
        let token = token.map(|(text, used_up)| if used_up { Line::from(format!(" {text}")).yellow() } else { Line::from(format!(" {text}")).dim() });
        f.render_widget(about.or(chosen).or(token).unwrap_or(note), message);
        let hint = match &self.editing {
            _ if self.addons.is_some() => " Up/Down select  Space tick  Enter done",
            _ if self.versions.is_some() => " Up/Down PgUp/PgDn select  Enter choose  Esc cancel",
            _ if self.models.is_some() => " Up/Down PgUp/PgDn select  Enter choose  e type another name  Esc cancel",
            Some(_) => " Type the value (separate list items with ;)  Enter accept  Esc cancel",
            None => keys,
        };
        f.render_widget(Line::from(hint).dim(), footer);
        if let Some(page) = &self.classes {
            return page.draw(f, body, message, footer, &form.values["storage_classes"], &form.values["addons"]);
        }
        if let Some((names, list)) = &mut self.addons {
            let value = &form.values["addons"];
            let items = names.iter().map(|n| {
                ListItem::new(format!(" [{}] {n}", if value.lines().any(|l| l == n) { "x" } else { " " }))
            });
            let [area] = Layout::horizontal([Constraint::Max(50)]).flex(Flex::Center).areas(body);
            let [area] = Layout::vertical([Constraint::Max(names.len() as u16 + 2)]).flex(Flex::Center).areas(area);
            f.render_widget(Clear, area);
            let list_widget = List::new(items).block(block(" Addons ")).highlight_style(Style::new().reversed());
            f.render_stateful_widget(list_widget, area, list);
        }
        if let Some((versions, list)) = &mut self.versions {
            let [area] = Layout::horizontal([Constraint::Max(34)]).flex(Flex::Center).areas(body);
            let [area] = Layout::vertical([Constraint::Max(versions.len() as u16 + 2)]).flex(Flex::Center).areas(area);
            f.render_widget(Clear, area);
            let items = List::new(versions.iter().map(|v| format!(" {v}")));
            let items = items.block(block(" Kubernetes versions ")).highlight_style(Style::new().reversed());
            f.render_stateful_widget(items, area, list);
        }
        if let Some((models, list)) = &mut self.models {
            let lines: Vec<_> = models.iter().map(|m| format!(" {} ", m.line())).collect();
            let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16 + 2;
            let [area] = Layout::horizontal([Constraint::Max(width)]).flex(Flex::Center).areas(body);
            let [area] = Layout::vertical([Constraint::Max(models.len() as u16 + 2)]).flex(Flex::Center).areas(area);
            f.render_widget(Clear, area);
            let items = List::new(lines).block(block(" Models ")).highlight_style(Style::new().reversed());
            f.render_stateful_widget(items, area, list);
        }
    }
}

impl ClassPage {
    /// Returns true to close the editor.
    fn on_key(&mut self, key: KeyCode, value: &mut String) -> bool {
        let mut classes = storage::from_form(value);
        let (back, down) = match key {
            KeyCode::Up | KeyCode::Char('k') => (true, false),
            KeyCode::Down | KeyCode::Char('j') => (false, true),
            _ => (false, false),
        };
        let step = |i: usize, n: usize| if back { i.saturating_sub(1) } else { (i + usize::from(down)).min(n.saturating_sub(1)) };
        if let Some(text) = &mut self.text {
            let field = &FIELDS[self.field.unwrap_or(0)];
            match key {
                KeyCode::Char(c) => text.push(c),
                KeyCode::Backspace => _ = text.pop(),
                KeyCode::Esc => self.text = None,
                KeyCode::Enter => {
                    let text = match field.kind {
                        Kind::List => text.split(';').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"),
                        _ => text.trim().to_string(),
                    };
                    classes[self.class].set(field.key, &text);
                    self.text = None;
                }
                _ => {}
            }
        } else if let Some(i) = self.template {
            self.template = Some(step(i, TEMPLATES.len()));
            match key {
                KeyCode::Enter => {
                    storage::add(&mut classes, i);
                    *self = Self { class: classes.len() - 1, field: Some(0), ..Self::default() };
                }
                KeyCode::Esc | KeyCode::Char('q') => self.template = None,
                _ => {}
            }
        } else if let Some(i) = self.field {
            self.field = Some(step(i, FIELDS.len()));
            let field = &FIELDS[i];
            let mut now = classes[self.class].get(field.key);
            match key {
                KeyCode::Esc | KeyCode::Char('q') => self.field = None,
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right => {
                    match field.kind {
                        Kind::Switch(_) => now = (now != "true").to_string(),
                        Kind::Choice(options) => cycle(&mut now, options, key == KeyCode::Left),
                        _ => self.text = Some(now.replace('\n', LIST_SEPARATOR)),
                    }
                    classes[self.class].set(field.key, &now);
                }
                _ => {}
            }
        } else {
            self.class = step(self.class, classes.len());
            match key {
                KeyCode::Esc | KeyCode::Tab | KeyCode::Char('q') => return true,
                KeyCode::Char('a') => self.template = Some(0),
                _ if classes.is_empty() => {}
                KeyCode::Enter => self.field = Some(0),
                KeyCode::Char(' ') => classes[self.class].enabled ^= true,
                KeyCode::Char('d') => {
                    classes.remove(self.class);
                    self.class = self.class.min(classes.len().saturating_sub(1));
                }
                _ => {}
            }
        }
        if classes != storage::from_form(value) {
            *value = storage::to_form(&classes);
        }
        false
    }

    fn draw(&self, f: &mut Frame, body: Rect, message: Rect, footer: Rect, value: &str, addons: &str) {
        let classes = storage::from_form(value);
        let addons: Vec<&str> = addons.lines().collect();
        let (title, items, row, hint): (_, Vec<Line>, _, _) = if let Some(i) = self.template {
            let items = TEMPLATES.iter().map(|t| format!(" {t}").into()).collect();
            (" Template for the new class ".to_string(), items, i, " Up/Down select  Enter add  Esc cancel")
        } else if let Some(i) = self.field {
            let class = &classes[self.class];
            let show = |(at, field): (usize, &Field)| {
                let now = class.get(field.key);
                let shown = match &self.text {
                    Some(text) if at == i => format!("{text}█").bold(),
                    _ if now.is_empty() => format!("({})", field.hint).dim(),
                    _ if now == "true" => "on".green(),
                    _ if now == "false" => "off".dim(),
                    _ => now.replace('\n', LIST_SEPARATOR).into(),
                };
                Line::from(vec![format!(" {:<36}", field.label).into(), shown])
            };
            let hint = match self.text {
                Some(_) => " Type the value (separate list items with ;)  Enter accept  Esc cancel",
                None => " Up/Down select  Enter edit  Left/Right/Space change  Esc back",
            };
            (format!(" Storage class {} ", class.name), FIELDS.iter().enumerate().map(show).collect(), i, hint)
        } else {
            let show = |c: &storage::StorageClass| {
                let mark = if c.enabled { "x" } else { " " };
                let default = if c.default { "  default" } else { "" };
                Line::from(vec![format!(" [{mark}] {:<26}", c.name).into(), c.provisioner.clone().dim(), default.green()])
            };
            let hint = " Up/Down select  Space tick  Enter edit  a add from a template  d remove  Esc done";
            (" Storage classes ".to_string(), classes.iter().map(show).collect(), self.class, hint)
        };
        f.render_widget(Clear, body);
        let list = List::new(items).block(block("").title(title.bold())).highlight_style(Style::new().bg(Color::Rgb(45, 52, 68)));
        f.render_stateful_widget(list, body, &mut ListState::default().with_selected(Some(row)));
        let warning = classes.get(self.class).and_then(|c| c.warning(&addons)).map(|w| note(format!(" {w}")));
        f.render_widget(Clear, message);
        f.render_widget(warning.unwrap_or_default(), message);
        f.render_widget(Clear, footer);
        f.render_widget(Line::from(hint).dim(), footer);
    }
}

/// Folders searched for commands, in order, with the chosen one marked.
fn draw_dirs(f: &mut Frame, area: Rect, chosen: &str) {
    let dirs = tools::search_dirs();
    let mut lines: Vec<Line> = tools::dir_warnings(&dirs, chosen).into_iter().map(note).collect();
    lines.push("Folders searched for commands, the first match is used (Left/Right picks one):".into());
    let chosen = tools::expand(chosen);
    lines.extend(dirs.iter().enumerate().map(|(i, d)| {
        let mark = if d.path == chosen { ">" } else { " " };
        let path = format!("{mark}{:>3}. {}  ", i + 1, tools::short(&d.path));
        let path = if d.path == chosen { path.bold() } else { path.into() };
        Line::from(vec![path, if d.tools.is_empty() { d.note().dim() } else { d.note().green() }])
    }));
    f.render_widget(Paragraph::new(lines), area);
}

fn cycle(value: &mut String, options: &[&str], back: bool) {
    let n = options.len();
    *value = match options.iter().position(|o| o == value) {
        Some(i) => options[(i + if back { n - 1 } else { 1 }) % n].to_string(),
        None => options[0].to_string(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::Call;
    use crate::images::{HostImage, Image, Images};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn screen(app: &mut Tui) -> String {
        let mut terminal = Terminal::new(TestBackend::new(110, 34)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn destroy_asks_first_and_other_keys_cancel() {
        let mut app = Tui::new(Session::new(None));
        app.session.status = Some(Ok(Status {
            running: true,
            rows: vec![("Host", "Running".into())],
            warnings: vec!["DNS is stale".into()],
            ..Status::default()
        }));
        let destroy = app.rows.iter().position(|r| r.2 == Some(Action::Destroy)).unwrap();
        app.list.select(Some(destroy));
        assert!(!app.on_key(KeyCode::Enter));
        assert!(app.confirm.is_some() && app.session.running.is_none());
        let screen = screen(&mut app);
        for text in ["Delete cluster", "Running", "DNS is stale", "Host DNS"] {
            assert!(screen.contains(text), "missing {text}");
        }
        app.on_key(KeyCode::Enter);
        assert!(app.confirm.is_none() && app.session.running.is_none());
    }

    #[test]
    fn an_action_shows_its_plan_and_settings_first() {
        let mut app = Tui::new(Session::new(None));
        let open = |app: &mut Tui, action: Action| {
            app.request(action);
            app.review.as_mut().unwrap().settings.form = Ok(Form::new(crate::config::Config::default()));
            app.session.facts_ready();
        };
        open(&mut app, Action::ServiceAccount);
        let text = screen(&mut app);
        assert!(text.contains("1. Create service account mkctl-admin") && text.contains("Token lifetime"), "{text}");
        // The plan follows the settings.
        app.on_key(KeyCode::Enter);
        "-y".chars().for_each(|c| _ = app.on_key(KeyCode::Char(c)));
        app.on_key(KeyCode::Enter);
        assert!(screen(&mut app).contains("1. Create service account mkctl-admin-y"));
        app.on_key(KeyCode::Esc);
        assert!(app.review.is_none() && app.session.running.is_none());

        open(&mut app, Action::DiskExtend { size_gb: None, backup: true });
        app.on_key(KeyCode::Char('b'));
        assert!(screen(&mut app).contains("NO backup"));
        app.on_key(KeyCode::Esc);

        // Has no settings.
        open(&mut app, Action::DnsRestore);
        app.on_key(KeyCode::Down);
        app.on_key(KeyCode::Enter);
        assert!(screen(&mut app).contains("Switch on systemd-resolved") && app.session.running.is_none());
    }

    #[test]
    fn the_assistant_is_asked_and_left() {
        let mut app = Tui::new(Session::new(Some("/nonexistent/mkctl.toml".into())));
        app.on_key(KeyCode::Char('a'));
        assert!(screen(&mut app).contains("you decide"));
        "why q".chars().for_each(|c| _ = app.on_key(KeyCode::Char(c)));
        assert!(screen(&mut app).contains("why q█"));
        let call = Call { program: "helm".into(), args: vec!["uninstall".into(), "db".into()], why: "asked".into(), ..Default::default() };
        app.session.assistant.items.push(Item::Command { call, state: State::Asking, output: String::new() });
        assert!(screen(&mut app).contains("deletes or replaces something: run it? y/n: asked"));
        app.on_key(KeyCode::Esc);
        assert!(app.assistant.is_none());
    }

    #[test]
    fn a_request_can_have_several_lines() {
        let mut app = Tui::new(Session::new(Some("/nonexistent/mkctl.toml".into())));
        app.on_key(KeyCode::Char('a'));
        let key = |code, modifiers| Event::Key(event::KeyEvent::new(code, modifiers));
        app.on_event(Event::Paste("one\r\ntwo\rthree".into()));
        app.on_event(key(KeyCode::Enter, KeyModifiers::ALT));
        app.on_event(key(KeyCode::Char('j'), KeyModifiers::CONTROL));
        app.on_event(key(KeyCode::Char('x'), KeyModifiers::NONE));
        let text = screen(&mut app);
        assert!(["one", "two", "three", "x█"].iter().all(|t| text.contains(t)) && app.session.assistant.items.is_empty(), "{text}");
        for code in [KeyCode::Up, KeyCode::Up, KeyCode::End, KeyCode::Char('!'), KeyCode::Up, KeyCode::Home, KeyCode::Delete] {
            app.on_key(code);
        }
        assert_eq!(app.assistant.as_mut().unwrap().typed.take(), "one\nwo\nthree!\n\nx");
        // A long text does not push the conversation off the screen, and the cursor stays in sight.
        app.on_event(Event::Paste((0..50).map(|i| format!("row{i}\n")).collect()));
        let text = screen(&mut app);
        assert!(text.contains("row49") && !text.contains("row20") && text.contains("you decide"), "{text}");
        // Pasted text is never an answer to a question.
        let call = Call { program: "helm".into(), args: vec!["uninstall".into(), "db".into()], ..Default::default() };
        app.session.assistant.ask_for(call);
        app.on_event(Event::Paste("yes".into()));
        assert!(app.session.assistant.asking().is_some());
        app.on_key(KeyCode::Char('n'));
        app.on_key(KeyCode::Esc);
        assert!(!app.on_event(Event::Paste("q".into())) && app.assistant.is_none());
        app.settings.open = true;
        app.settings.form = Ok(Form::new(crate::config::Config::default()));
        app.settings.editing = Some(String::new());
        app.on_event(Event::Paste("a\nb".into()));
        assert_eq!(app.settings.editing.as_deref(), Some("ab"));
    }

    #[test]
    fn conversations_are_chosen_renamed_and_deleted() {
        let dir = std::env::temp_dir().join(format!("mkctl-tui-talks-{}", std::process::id()));
        let mut app = Tui::new(Session::new(Some("/nonexistent/mkctl.toml".into())));
        for title in ["First one", "Second one"] {
            app.session.assistant.keep_in(&dir, title);
        }
        app.on_key(KeyCode::Char('a'));
        app.on_key(KeyCode::F(3));
        let text = screen(&mut app);
        assert!(text.contains("● Second one") && text.contains("First one") && text.contains("r rename"), "{text}");
        app.on_key(KeyCode::Down);
        app.on_key(KeyCode::Char('r'));
        app.on_event(Event::Paste("!\n".into()));
        app.on_key(KeyCode::Enter);
        let text = screen(&mut app);
        assert!(text.contains("First one!"), "{text}");
        app.on_key(KeyCode::Enter);
        assert_eq!(app.session.assistant.title(), "First one!");
        assert!(screen(&mut app).contains("> First one"));
        // Only `y` deletes.
        app.on_key(KeyCode::F(3));
        for (key, left) in [('x', 2), ('y', 1)] {
            app.on_key(KeyCode::Char('d'));
            assert!(screen(&mut app).contains("with its pictures? y/n"));
            app.on_event(Event::Paste("y".into()));
            app.on_key(KeyCode::Char(key));
            assert_eq!(app.session.assistant.talks.len(), left);
        }
        app.on_key(KeyCode::Esc);

        app.on_key(KeyCode::F(4));
        app.on_event(Event::Paste("'/nonexistent/a b.png'".into()));
        assert!(screen(&mut app).contains("a b.png"));
        app.on_key(KeyCode::Enter);
        while app.session.assistant.attaching > 0 {
            std::thread::sleep(Duration::from_millis(5));
            app.session.poll();
        }
        assert!(screen(&mut app).contains("cannot read /nonexistent/a b.png"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_cursor_moves_by_the_rows_of_the_screen() {
        let mut e = Editor { width: 10, ..Default::default() };
        e.insert("aaaa bbb cccc dddddddddddddd");
        assert_eq!(e.rows(), [(0, 9), (9, 19), (19, 28)]);
        assert_eq!(e.row(&e.rows()), 2);
        e.on_key(KeyCode::Up);
        e.on_key(KeyCode::End);
        assert_eq!((e.at, e.row(&e.rows())), (18, 1));
        e.on_key(KeyCode::Up);
        assert_eq!((e.at, e.row(&e.rows())), (8, 0));
        e.on_key(KeyCode::Down);
        assert_eq!(e.at, 17);
        e.on_key(KeyCode::Home);
        e.on_key(KeyCode::Backspace);
        assert_eq!(e.take(), "aaaa bbbcccc dddddddddddddd");
        assert_eq!(e.rows(), [(0, 0)]);
        for key in [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right, KeyCode::Home, KeyCode::End, KeyCode::Backspace, KeyCode::Delete] {
            e.on_key(key);
        }
        assert_eq!(e.at, 0);
    }

    #[test]
    fn output_of_a_running_command_fills_the_screen() {
        let mut app = Tui::new(Session::new(Some("/nonexistent/mkctl.toml".into())));
        app.on_key(KeyCode::Char('a'));
        let call = Call { program: "mkctl".into(), args: vec!["deploy".into()], ..Default::default() };
        let output = (1..=60).map(|i| format!("row {i}\n")).collect();
        app.session.assistant.items.push(Item::Command { call, state: State::Running, output });
        let text = screen(&mut app);
        assert!(text.contains("$ mkctl deploy") && text.contains("row 60") && text.contains("row 40") && text.contains("running"));
    }

    #[test]
    fn a_model_is_chosen_from_the_list_or_typed() {
        let mut app = Tui::new(Session::new(None));
        let mut form = Form::new(crate::config::Config::default());
        form.values.insert("ai_model", "small".into());
        app.settings.form = Ok(form);
        app.settings.open = true;
        let row = |key: &str, app: &Tui| app.settings.rows.iter().position(|r| r.2.is_some_and(|f| f.key == key));
        let model = |id: &str, about: &str| Model { id: id.into(), about: about.into() };
        let value = |app: &Tui| app.settings.form.as_ref().unwrap().values["ai_model"].clone();
        app.session.set_models(app.settings.form.as_ref().unwrap(), Ok(vec![model("", "Large"), model("small", "Fast"), model("large", "Best")]));
        app.settings.list.select(row("ai_model", &app));
        app.on_key(KeyCode::Enter);
        let text = screen(&mut app);
        assert!(text.contains("default: Large") && text.contains("small: Fast") && text.contains("e type another name"));
        app.on_key(KeyCode::Down);
        app.on_key(KeyCode::Enter);
        assert_eq!(value(&app), "large");
        app.on_key(KeyCode::Enter);
        screen(&mut app);
        for key in [KeyCode::Char('e'), KeyCode::Char('2'), KeyCode::Enter] {
            app.on_key(key);
        }
        assert_eq!(value(&app), "large2");
        // Without a list the name can be typed at once.
        app.session.set_models(app.settings.form.as_ref().unwrap(), Err("no network".into()));
        app.settings.models_wanted = true;
        assert!(screen(&mut app).contains("cannot list the models, type a name: no network") && app.settings.editing.is_some());
        app.on_key(KeyCode::Esc);
        app.settings.list.select(row("ai_provider", &app));
        app.on_key(KeyCode::Right);
        assert_eq!(value(&app), "");
    }

    #[test]
    fn text_is_wrapped_at_spaces() {
        assert_eq!(wrap("one two three\nабвгдежз", 8), ["one two ", "three", "абвгдежз"]);
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
    }

    #[test]
    fn a_version_is_found_by_typing() {
        use crate::tools::tests::sample;
        let mut app = Tui::new(Session::new(None));
        app.tools = Some(ToolPage::default());
        app.session.tools = Some(Ok(TOOLS.map(sample).into()));
        app.on_key(KeyCode::Tab);
        "1.35".chars().for_each(|c| _ = app.on_key(KeyCode::Char(c)));
        let text = screen(&mut app);
        assert!(text.contains("[minikube]") && text.contains("1.35.1") && !text.contains("1.38.0"));
        app.on_key(KeyCode::Left);
        assert!(screen(&mut app).contains("1.37.3  installed"));
        app.on_key(KeyCode::Left);
        assert!(screen(&mut app).contains("[virtctl]"));
        app.on_key(KeyCode::Esc);
        assert!(app.tools.is_none());
    }

    #[test]
    fn install_folder_is_picked_from_the_search_order() {
        let mut app = Tui::new(Session::new(None));
        app.on_key(KeyCode::Tab);
        app.on_key(KeyCode::PageUp);
        assert!(screen(&mut app).contains("Folders searched for commands"));
        app.on_key(KeyCode::Right);
        let picked = app.settings.form.as_ref().unwrap().values["install_dir"].clone();
        assert!(tools::search_dirs().iter().any(|d| d.path == tools::expand(&picked)));
    }

    #[test]
    fn storage_classes_are_added_and_edited() {
        let mut app = Tui::new(Session::new(None));
        app.settings.form = Ok(Form::new(crate::config::Config::default()));
        app.on_key(KeyCode::Tab);
        let row = app.settings.rows.iter().position(|r| r.2.is_some_and(|f| f.key == "storage_classes")).unwrap();
        app.settings.list.select(Some(row));
        assert!(screen(&mut app).contains("efs-sc; gp3"));
        let mut press = |keys: &[KeyCode]| keys.iter().for_each(|k| _ = app.on_key(*k));
        // Untick efs-sc, then add a local-path class, rename it and make it keep volumes.
        press(&[KeyCode::Enter, KeyCode::Char(' '), KeyCode::Char('a'), KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
        press(&[KeyCode::Enter, KeyCode::Char('j'), KeyCode::Enter, KeyCode::Down, KeyCode::Down, KeyCode::Right]);
        let text = screen(&mut app);
        assert!(text.contains("my-local-pathj") && text.contains("Retain") && text.contains("storage-provisioner-rancher addon"));
        app.on_key(KeyCode::Esc);
        assert!(screen(&mut app).contains("[ ] efs-sc"));
        app.on_key(KeyCode::Esc);
        assert!(screen(&mut app).contains("gp3; my-local-pathj"));
        let cfg = app.settings.form.as_ref().unwrap().to_config().unwrap();
        assert_eq!((cfg.storage_classes.len(), cfg.storage_classes[2].reclaim_policy.as_str()), (3, "Retain"));
    }

    #[test]
    fn selection_skips_headings_and_wraps() {
        let mut app = Tui::new(Session::new(None));
        for _ in 0..app.rows.len() {
            app.on_key(KeyCode::Up);
            assert!(app.rows[app.list.selected().unwrap()].2.is_some());
        }
    }

    #[test]
    fn settings_are_edited_and_saved() {
        let dir = std::env::temp_dir().join(format!("mkctl-tui-{}", std::process::id()));
        let path = dir.join("config.toml");
        crate::config::Config::default().save(&path).unwrap();
        let mut app = Tui::new(Session::new(Some(path.clone())));
        app.on_key(KeyCode::Tab);
        let mut edit = |key: &str, keys: &[KeyCode]| {
            let row = app.settings.rows.iter().position(|r| r.2.is_some_and(|f| f.key == key)).unwrap();
            app.settings.list.select(Some(row));
            keys.iter().for_each(|k| _ = app.on_key(*k));
        };
        edit("cpus", &[KeyCode::Enter, KeyCode::Backspace, KeyCode::Char('6'), KeyCode::Enter]);
        edit("memory", &[KeyCode::Enter, KeyCode::Char('x'), KeyCode::Esc]);
        edit("ha", &[KeyCode::Char(' ')]);
        edit("driver", &[KeyCode::Right]);
        edit("iso_url", &[KeyCode::Enter, KeyCode::Char('x'), KeyCode::Enter]);
        let mut list = vec![KeyCode::Enter];
        list.extend("a=1; b=2,3".chars().map(KeyCode::Char));
        list.push(KeyCode::Enter);
        edit("extra-config", &list);
        assert!(screen(&mut app).contains("Unsaved changes"));
        app.on_key(KeyCode::Char('s'));
        println!("{}", screen(&mut app));
        let cfg = crate::config::Config::load(Some(&path)).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(app.settings.message.starts_with("Saved"), "{}", app.settings.message);
        assert_eq!((cfg.cpus, cfg.memory.as_str(), cfg.driver.as_str()), (6, "16G", "qemu2"));
        assert_eq!((cfg.vm_image.as_str(), cfg.iso_url.as_str()), ("own", "x"));
        assert_eq!(cfg.flags["ha"], true);
        assert_eq!(cfg.flags["extra-config"], serde_json::json!(["a=1", "b=2,3"]));
        app.on_key(KeyCode::Tab);
        assert!(!app.settings.open);
    }

    #[test]
    fn settings_show_one_tab_at_a_time() {
        let mut app = Tui::new(Session::new(None));
        app.settings.form = Ok(Form::new(crate::config::Config::default()));
        app.on_key(KeyCode::Tab);
        for group in GROUPS {
            let s = screen(&mut app);
            assert!(s.contains(&format!("▌ {}", group.title)) && s.matches('▌').count() == 1, "{s}");
            app.on_key(KeyCode::PageDown);
        }
        assert_eq!(app.settings.tab(), 0);
        app.on_key(KeyCode::PageUp);
        assert_eq!(app.settings.tab(), GROUPS.len() - 1);
    }

    #[test]
    fn any_added_node_can_be_deleted_but_not_the_primary() {
        let mut app = Tui::new(Session::new(None));
        let node = |name: &str, primary| Node { name: name.into(), primary, ready: true, vm: "Running".into(), ..Node::default() };
        let nodes = vec![node("mk", true), node("mk-m02", false), node("mk-m03", false)];
        app.session.status = Some(Ok(Status { nodes, ..Status::default() }));
        app.on_key(KeyCode::Char('n'));
        app.on_key(KeyCode::Char('d'));
        assert!(app.confirm.is_none());
        app.on_key(KeyCode::Char('c'));
        assert!(app.session.running.is_none());
        app.on_key(KeyCode::Char('a'));
        assert!(screen(&mut app).contains("memory in MB: 4 4096"));
        app.on_key(KeyCode::Esc);
        app.on_key(KeyCode::Down);
        app.on_key(KeyCode::Char('d'));
        assert_eq!(app.confirm.as_ref().unwrap().0, Action::NodeRemove("mk-m02".into()));
        let s = screen(&mut app);
        assert!(s.contains("mk-m03") && s.contains("Delete node"), "{s}");
        app.on_key(KeyCode::Esc);
        assert!(app.confirm.is_none() && app.session.running.is_none());
    }

    #[test]
    fn images_are_picked_and_only_unused_deleted() {
        let mut app = Tui::new(Session::new(None));
        let image = |id: &str, used| Image {
            id: id.into(),
            tags: vec![format!("test/{id}:1")],
            digests: vec![],
            size: 5_000_000,
            used,
        };
        app.session.images = Some(Ok(Images {
            cluster: Ok(vec![image("old", false), image("busy", true)]),
            host: Ok(vec![HostImage { name: "local/app:dev".into(), size: "9MB".into() }]),
        }));
        app.images.open = true;
        for key in [KeyCode::Char(' '), KeyCode::Down, KeyCode::Char(' '), KeyCode::Down, KeyCode::Char(' ')] {
            app.on_key(key);
        }
        let s = screen(&mut app);
        assert!(s.contains("[x] test/old:1") && s.contains("[x] local/app:dev") && s.contains("5.0 MB"), "{s}");
        let load = app.images.on_key(KeyCode::Char('l'), &mut app.session);
        assert_eq!(load, Some(Action::ImageLoad(vec!["local/app:dev".into()])));
        app.on_key(KeyCode::Char('d'));
        let Some((Action::ImageRemove(list), _)) = &app.confirm else { panic!("no confirmation") };
        assert_eq!(list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["old"]);
        assert!(screen(&mut app).contains("Delete 1 images"));
        app.on_key(KeyCode::Char('n'));
        assert!(app.confirm.is_none() && app.session.running.is_none());
    }

    #[test]
    fn a_stopped_cluster_leaves_the_host_images() {
        let mut app = Tui::new(Session::new(None));
        app.session.images = Some(Ok(Images {
            cluster: Err(NoImages::Down("not running: start it first".into())),
            host: Ok(vec![HostImage { name: "local/app:dev".into(), size: "9MB".into() }]),
        }));
        app.images.open = true;
        app.on_key(KeyCode::Char(' '));
        let s = screen(&mut app);
        assert!(s.contains("start it first") && s.contains("[x] local/app:dev"), "{s}");
        for key in ['l', 'd', 'p', 'a'] {
            app.on_key(KeyCode::Char(key));
            assert!(app.confirm.is_none() && app.images.typing.is_none() && app.session.running.is_none());
        }
    }

    #[test]
    fn addons_are_ticked_from_the_minikube_list() {
        let mut app = Tui::new(Session::new(None));
        app.settings.form = Ok(Form::new(crate::config::Config::default()));
        let known = [("dashboard".to_string(), false), ("registry".to_string(), true)].into();
        app.session.status = Some(Ok(Status { addons: Some(Ok(known)), ..Status::default() }));
        app.on_key(KeyCode::Tab);
        let row = app.settings.rows.iter().position(|r| r.2.is_some_and(|f| f.key == "addons")).unwrap();
        app.settings.list.select(Some(row));
        app.on_key(KeyCode::Enter);
        app.on_key(KeyCode::Char(' '));
        assert!(screen(&mut app).contains("[x] dashboard"));
        assert!(screen(&mut app).contains("Official Kubernetes web dashboard"));
        app.on_key(KeyCode::Enter);
        let cfg = app.settings.form.as_ref().unwrap().to_config().unwrap();
        assert!(cfg.addons.contains(&"dashboard".to_string()) && !cfg.addons.contains(&"registry".to_string()));
    }

    #[test]
    fn the_page_about_mkctl_shows_the_stars() {
        let mut app = Tui::new(Session::new(None));
        assert!(!screen(&mut app).contains("on GitHub"));
        app.session.stars = Some(42);
        assert!(screen(&mut app).contains("★ 42 on GitHub"));
        app.about = true;
        let page = screen(&mut app);
        assert!(page.contains("★ 42") && page.contains(about::SOURCE) && page.contains(&about::docs()) && page.contains(update::CURRENT));
        assert!(!app.on_key(KeyCode::Char('q')) && !app.about);
    }

    #[test]
    fn a_new_version_is_offered_and_then_the_restart() {
        let mut app = Tui::new(Session::new(None));
        app.session.update = Some(Ok(Some(update::tests::release("9.9.9"))));
        assert!(screen(&mut app).contains("mkctl 9.9.9 is available: press u"));
        assert!(!app.on_key(KeyCode::Char('u')));
        assert!(app.review.is_some());
        app.on_key(KeyCode::Esc);
        app.session.updated = true;
        assert!(screen(&mut app).contains("press u to restart"));
        assert!(app.on_key(KeyCode::Char('u')) && app.restart);
    }

    #[test]
    fn kubernetes_is_chosen_from_published_versions() {
        let mut app = Tui::new(Session::new(None));
        app.session.offers = Some(crate::offers::tests::offers());
        app.settings.form = Ok(Form::new(crate::config::Config::default()));
        app.settings.open = true;
        let row = |key: &str, app: &Tui| app.settings.rows.iter().position(|r| r.2.is_some_and(|f| f.key == key));
        app.settings.list.select(row("kubernetes_version", &app));
        assert!(screen(&mut app).contains("newer than 1.35.1"));
        for key in [KeyCode::Enter, KeyCode::PageDown] {
            app.on_key(key);
        }
        assert!(screen(&mut app).contains("1.37.2"));
        app.on_key(KeyCode::Enter);
        assert_eq!(app.settings.form.as_ref().unwrap().values["kubernetes_version"], "1.35.1");
        app.settings.list.select(row("vm_image", &app));
        assert!(screen(&mut app).contains("Will be used: minikube-v1.38.0-amd64.iso"));
        app.on_key(KeyCode::Right);
        assert!(screen(&mut app).contains("minikube-v1.38.1-mkctl.1-amd64.iso"));
    }
}
