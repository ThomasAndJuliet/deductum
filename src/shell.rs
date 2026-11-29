// SPDX-License-Identifier: GPL-3.0-only

//! The app's shell around the document: the header bar, the status bar at the window's foot, the
//! settings and what changing them does, and project actions (design: provers §5.2, §6.4).
//!
//! The document area and the right sidebar's panels are `view`'s; the left sidebar is
//! `sidebar`'s, the settings page `settings_page`'s and the new-session flow `new_session`'s.
//! What the shell keeps between frames is [`Shell`], one field of the app, and what it is asked
//! to do arrives as [`Msg`] inside `Message::Shell`, so that the main update loop only hands it on.

use std::collections::HashMap;

use cosmic::iced::{Alignment, Border, Color, Length, Padding};
use cosmic::Application;
use cosmic::app::Task;
use cosmic::prelude::*;
use cosmic::widget::{self, button};
use cosmic::{iced, theme};
use serde_json::{Value, json};

use super::editor::Mode;
use super::settings::{Change, DisplayChange, Loogle, Settings, ThemeChoice};
use super::theory::Status;
use super::{App, Message, Pending, Workspace, file_name, link};

/// What the shell keeps between frames
#[derive(Default)]
pub struct Shell {
    pub settings: Settings,
    pub file_picker: super::file_picker::Picker,
    pub documents: super::sidebar::DocumentListCache,
    /// The settings page is shown instead of the document
    pub settings_open: bool,
    /// Project actions' runs, by session and action name: running, or how the last one ended
    pub runs: HashMap<(String, String), Run>,
    /// Sessions whose document list is collapsed in the sidebar (only the open document shows),
    /// by machine and session
    pub collapsed: std::collections::HashSet<(String, String)>,
    /// Folders collapsed in a session's document list, by machine, session and folder
    pub collapsed_dirs: std::collections::HashSet<(String, String, String)>,
    /// The Settings page's own state: search, Show changed only, the section being read
    pub page: super::settings_page::PageState,
    /// What passed, said for a few seconds at the window's foot
    pub toasts: super::toast::Toaster,
    /// The agent-session popover (not on Windows)
    #[cfg(not(windows))]
    pub agent: super::agent_session::Popover,
    /// The right-click menu that is open, if one is
    pub context: Option<super::context_menu::Open>,
}

/// A project action's run (`lake build`, building a heap)
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub running: bool,
    pub ok: Option<bool>,
    /// The last lines it printed
    pub output: String,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Show the settings page (true) or the document again
    Settings(bool),
    ToggleSettings,
    Theme(ThemeChoice),
    Display(DisplayChange),
    /// The text size, in percent
    TextSize(i32),
    GoalBeside(bool),
    Vim(bool),
    IndentWidth(u8),
    CompleteWhileTyping(bool),
    CompletionArrows(bool),
    Keywords(bool),
    /// The pause before a keyword line asks, in milliseconds
    KeywordPause(u32),
    /// Forget a session on the start page: discard it on its host
    ForgetSession(String, String),
    ShowTypes(bool),
    ShowChanges(bool),
    /// One of the settings the Settings page added (see `settings::Change`)
    Setting(Change),
    /// The Settings page's own doings (search, jump to a section, reset a row, Back)
    Page(super::settings_page::PageMsg),
    /// Where this session's keyword lines go: the route's index among those offered
    Route(usize),
    ClaudeModel(String),
    CodexModel(String),
    Loogle(Loogle),
    LiterateComments(bool),
    /// Run one of the session's project actions, by name
    ProjectAction(String),
    /// The new-session flow: the backend card picked, the toolchain picked (index among the
    /// backend's), a document clicked in the folder browser
    NewBackend(String),
    NewToolchain(usize),
    OpenDocument(String),
    /// Browse (the folder dialog), the folder it returned or why it could not, Change (the other
    /// provers), and the remote folder dialog: into a folder, Choose, Cancel
    NewBrowseOpen,
    NewBrowseTo(String),
    NewBrowseFailed(String),
    NewChange,
    PickerGo(String),
    PickerChoose,
    PickerClose,
    /// Collapse or expand the open session's whole document list
    ToggleDocuments,
    /// Collapse or expand one folder of the open session's document list
    ToggleDocFolder(String),
    /// Go to the next cell that failed or is unfinished
    NextProblem(super::attention::Problem),
    /// The next problem cell, of this kind or of either, or the one before it (vim's `] d`, `[ d`)
    StepProblem(Option<super::attention::Problem>, bool),
    /// Quit, once the edits have reached the host
    Quit,
    /// The settings page, on one of its pages (Keyboard shortcuts, About)
    SettingsAt(super::settings_page::Sub),
    /// The agent-session popover: open or close it, choose the rights and the tool, start the session
    #[cfg(not(windows))]
    AgentOpen(bool),
    #[cfg(not(windows))]
    AgentRights(super::settings::Rights),
    #[cfg(not(windows))]
    AgentTool(super::agent_session::Tool),
    #[cfg(not(windows))]
    AgentStart,
    /// The window's activation token (none if the desktop gave none) for the command to start
    #[cfg(not(windows))]
    AgentToken(Vec<String>, Option<String>),
    /// Terminal Agents was asked for the thread's page: how that went
    #[cfg(not(windows))]
    AgentLaunched(Result<(), String>),
    /// A right-click menu opens on a thing (where the pointer was in it), closes, has a submenu
    /// out (by its row) or none, or has an item chosen: the menu closes and the messages go
    ContextOpen(super::context_menu::Target, cosmic::iced::Point),
    ContextClose,
    ContextSub(Option<usize>),
    ContextDo(Vec<Message>),
    /// A toast's time ran out, or it was closed
    ToastGone(cosmic::widget::ToastId),
    /// A toast's Undo was pressed: the toast goes and the last step is undone
    ToastUndo(cosmic::widget::ToastId),
}

impl App {
    /// Settings as they are now, with what lives elsewhere while the app runs gathered in
    pub fn gather_settings(&mut self) {
        let s = &mut self.shell.settings;
        s.editing.vim = self.vim_enabled;
        s.appearance.zoom = super::view::zoom();
        s.appearance.goal_beside = super::view::goal_beside_on();
        s.layout.left_width = self.left_width;
        s.layout.right_width = self.right_width;
        s.layout.show_left = self.show_sidebar;
        s.layout.show_right = self.show_right;
    }

    /// Keep the settings: gathered, published to the code that reads them, and written
    pub fn save_settings(&mut self) {
        self.gather_settings();
        super::settings::publish(&self.shell.settings);
        self.shell.settings.save();
    }

    /// The settings read at start, applied: the window's fields, the view's, and the theme
    pub fn apply_loaded_settings(&mut self, settings: Settings) -> Task<Message> {
        self.vim_enabled = settings.editing.vim;
        super::view::set_zoom(settings.appearance.zoom);
        super::view::set_goal_beside(settings.appearance.goal_beside);
        self.left_width = settings.layout.left_width;
        self.right_width = settings.layout.right_width;
        // (the sidebar starts closed: the start page is the way in; F9 opens it)
        self.show_sidebar = false;
        self.show_right = settings.layout.show_right;
        let theme = settings.appearance.theme;
        super::settings::publish(&settings);
        self.shell.settings = settings;
        // The desktop's theme is libcosmic's own default, but it too takes the household's tones
        cosmic::command::set_theme(theme.theme())
    }

    /// Say what passed, in a toast that goes by itself; with an Undo where an undo exists
    pub fn toast(&mut self, text: impl Into<String>, undo: bool) -> Task<Message> {
        self.shell.toasts.push(text, undo, super::toast::STAY)
    }

    /// Tell a machine's host what this app wants of keyword lines and searches (the models to
    /// ask, whether keyword lines ask at all, Loogle)
    pub fn tell_host(&mut self, machine: &str) {
        if self.link(machine).is_some_and(|l| l.sender.is_some()) {
            let params = self.shell.settings.host_json();
            self.send(machine, "client_settings", params, Pending::Plain);
        }
    }

    fn tell_hosts(&mut self) {
        let keys: Vec<String> = self.links.iter().filter(|l| l.sender.is_some()).map(|l| l.target.key.clone()).collect();
        for k in keys {
            self.tell_host(&k);
        }
    }

    pub fn shell_update(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Settings(open) => {
                let closing = self.shell.settings_open && !open;
                self.shell.settings_open = open;
                if open {
                    self.dismiss_file_picker();
                    self.shell.page.sub = super::settings_page::Sub::Settings;
                    self.shell.page.fields_from(&self.shell.settings);
                    self.new_session = None;
                } else if closing && let Some(t) = self.workspace.as_ref().and_then(|w| w.theory.as_ref()) {
                    if t.mode == Mode::Source {
                        return Task::batch([
                            widget::text_input::focus(super::view::source_editor_id()),
                            super::view::keep_source_caret(t.source.cursor().position.line),
                        ]);
                    }
                    if t.block_editor.is_some() && self.popout.is_none() {
                        return widget::text_input::focus(super::view::block_editor_id());
                    }
                }
            }
            Msg::ToggleSettings => return self.shell_update(Msg::Settings(!self.shell.settings_open)),
            Msg::Theme(choice) => {
                self.shell.settings.appearance.theme = choice;
                self.save_settings();
                return cosmic::command::set_theme(choice.theme());
            }
            Msg::Display(display) => {
                self.shell.settings.display.update(display);
                self.save_settings();
            }
            Msg::TextSize(percent) => {
                super::view::set_zoom(percent as f32 / 100.0);
                self.save_settings();
            }
            Msg::GoalBeside(on) => {
                super::view::set_goal_beside(on);
                self.save_settings();
            }
            Msg::Vim(on) => {
                if on != self.vim_enabled {
                    return self.update(Message::ToggleVim);
                }
            }
            Msg::IndentWidth(n) => {
                self.shell.settings.editing.indent_width = n.clamp(1, 8);
                self.save_settings();
            }
            Msg::CompleteWhileTyping(on) => {
                self.shell.settings.editing.complete_while_typing = on;
                self.save_settings();
            }
            Msg::CompletionArrows(on) => {
                self.shell.settings.editing.completion_arrows = on;
                self.save_settings();
            }
            Msg::Keywords(on) => {
                self.shell.settings.editing.keywords = on;
                self.save_settings();
                self.tell_hosts();
            }
            Msg::ForgetSession(machine, sid) => {
                self.send(&machine, "discard", json!({"session": sid}), Pending::Plain);
                super::recent::forget(&machine, &sid);
                self.shell.file_picker.forget(&machine, &sid);
                self.sessions.remove(&(machine, sid));
            }
            Msg::KeywordPause(ms) => {
                self.shell.settings.editing.keyword_pause_ms = ms.clamp(500, 10_000);
                self.save_settings();
            }
            Msg::ShowTypes(on) => {
                self.shell.settings.proof_state.show_types = on;
                self.save_settings();
            }
            Msg::ShowChanges(on) => {
                self.shell.settings.proof_state.show_changes = on;
                self.save_settings();
                return self.schedule_state();
            }
            Msg::Setting(change) => {
                self.shell.settings.change(change);
                self.save_settings();
            }
            Msg::Page(m) => return super::settings_page::update(self, m),
            Msg::Route(i) => {
                let routes = self.workspace.as_ref().map(routes).unwrap_or_default();
                if let Some((value, _)) = routes.get(i) {
                    return self.update(Message::QueryRoute(value.clone()));
                }
            }
            Msg::ClaudeModel(m) => {
                self.model_field_follows(super::fields::Field::ClaudeModel, &m);
                self.shell.settings.llm.claude_model = m;
                self.save_settings();
                self.tell_hosts();
            }
            Msg::CodexModel(m) => {
                self.model_field_follows(super::fields::Field::CodexModel, &m);
                self.shell.settings.llm.codex_model = m;
                self.save_settings();
                self.tell_hosts();
            }
            Msg::Loogle(l) => {
                self.shell.settings.lean.loogle = l;
                self.save_settings();
                self.tell_hosts();
            }
            Msg::LiterateComments(on) => {
                self.shell.settings.lean.literate_comments = on;
                self.save_settings();
                if let Some(machine) = self.workspace.as_ref().map(|w| w.machine.clone()) {
                    let table = self.table(&machine);
                    if let Some(t) = self.workspace.as_mut().and_then(|w| w.theory.as_mut()) {
                        t.refresh(&*table);
                    }
                }
            }
            Msg::ToggleDocuments => {
                if let Some(key) = self.workspace_ids() {
                    if !self.shell.collapsed.remove(&key) {
                        self.shell.collapsed.insert(key);
                    }
                }
            }
            Msg::ToggleDocFolder(dir) => {
                self.shell.documents.invalidate();
                if let Some((machine, sid)) = self.workspace_ids() {
                    let key = (machine, sid, dir);
                    if !self.shell.collapsed_dirs.remove(&key) {
                        self.shell.collapsed_dirs.insert(key);
                    }
                }
            }
            Msg::ProjectAction(name) => {
                let Some((machine, sid)) = self.workspace_ids() else { return Task::none() };
                let file = self.workspace.as_ref().and_then(|w| w.theory.as_ref()).map(|t| t.path.clone());
                let mut args = json!({});
                if let Some(f) = file {
                    args["file"] = json!(f);
                }
                self.shell.runs.insert((sid.clone(), name.clone()), Run { running: true, ..Default::default() });
                self.send(&machine, "project_action", json!({"session": sid, "name": name, "args": args}), Pending::ProjectAction(sid.clone(), name));
            }
            Msg::NewBackend(b) => return self.new_session_backend(b),
            Msg::NewToolchain(i) => {
                let toolchains = self.new_session.as_ref().map(|ns| self.toolchains(ns.machine, ns.backend.as_deref().unwrap_or("isabelle"))).unwrap_or_default();
                if let (Some(ns), Some(t)) = (&mut self.new_session, toolchains.get(i)) {
                    ns.toolchain = t["id"].as_str().map(str::to_string);
                }
            }
            Msg::OpenDocument(path) => return self.open_document(path),
            Msg::NewBrowseOpen => return self.new_session_browse(),
            Msg::NewBrowseTo(path) => return self.update(Message::NewBrowse(path)),
            Msg::NewBrowseFailed(why) => {
                if let Some(ns) = &mut self.new_session {
                    ns.error = Some(format!("The folder dialog could not open: {why}"));
                }
            }
            Msg::NewChange => {
                if let Some(ns) = &mut self.new_session {
                    ns.changing = !ns.changing;
                }
            }
            Msg::PickerGo(path) => return self.picker_go(Some(path)),
            Msg::PickerChoose => return self.picker_choose(),
            Msg::PickerClose => {
                if let Some(ns) = &mut self.new_session {
                    ns.picker = None;
                }
            }
            Msg::ContextOpen(target, at) => self.shell.context = Some(super::context_menu::Open { target, at, sub: None }),
            Msg::ContextClose => self.shell.context = None,
            Msg::ContextSub(sub) => {
                if let Some(open) = &mut self.shell.context {
                    open.sub = sub;
                }
            }
            Msg::ContextDo(messages) => {
                self.shell.context = None;
                let tasks: Vec<Task<Message>> = messages.into_iter().map(|m| self.update(m)).collect();
                return Task::batch(tasks);
            }
            #[cfg(not(windows))]
            m @ (Msg::AgentOpen(_) | Msg::AgentRights(_) | Msg::AgentTool(_) | Msg::AgentStart | Msg::AgentToken(..) | Msg::AgentLaunched(_)) => return self.agent_update(m),
            Msg::Quit => {
                if self.defer_leave(super::DeferredLeave::Quit) {
                    return self.flush_edits();
                }
                return cosmic::iced::exit();
            }
            Msg::SettingsAt(sub) => {
                let task = self.shell_update(Msg::Settings(true));
                self.shell.page.sub = sub;
                return task;
            }
            Msg::ToastGone(id) => self.shell.toasts.gone(id),
            Msg::ToastUndo(id) => {
                self.shell.toasts.gone(id);
                return self.update(Message::Undo);
            }
            Msg::StepProblem(kind, forward) => {
                let Some(at) = self.workspace.as_ref().and_then(|w| w.theory.as_ref()).and_then(|t| super::attention::step(t, kind, forward)) else { return Task::none() };
                return self.update(Message::Goto(at));
            }
            Msg::NextProblem(kind) => {
                let Some(at) = self.workspace.as_ref().and_then(|w| w.theory.as_ref()).and_then(|t| super::attention::next(t, kind)) else { return Task::none() };
                return self.update(Message::Goto(at));
            }
        }
        Task::none()
    }

    /// A project action's reply
    pub fn project_action_done(&mut self, sid: String, name: String, v: &Value) {
        let result = &v["result"];
        let run = self.shell.runs.entry((sid, name)).or_default();
        run.running = false;
        run.ok = Some(v["ok"] == json!(true) && result["ok"] != json!(false));
        run.output = result["output_tail"].as_str().or(v["error"].as_str()).unwrap_or("").to_string();
    }
}

/// The routes this session's keyword lines can take, with their labels: the persistent helper, a
/// fresh request each time, or a listening agent
pub fn routes(ws: &Workspace) -> Vec<(String, String)> {
    let mut out = vec![
        ("helper".to_string(), "The session's helper conversation".to_string()),
        ("fresh".to_string(), "A fresh request each time".to_string()),
    ];
    for l in ws.activity.as_ref().and_then(|a| a["listeners"].as_array()).into_iter().flatten() {
        if let (Some(key), Some(label)) = (l["key"].as_str(), l["label"].as_str()) {
            out.push((format!("agent:{key}"), format!("@{label}, listening")));
        }
    }
    out
}

/// The route the session's keyword lines take now
pub fn current_route(ws: &Workspace) -> String {
    ws.activity.as_ref().and_then(|a| a["route"].as_str()).unwrap_or("helper").to_string()
}

// ----- small pieces shared by the shell's views

pub fn sp() -> cosmic::cosmic_theme::Spacing {
    theme::active().cosmic().spacing
}

/// An icon button with a tooltip under it
pub fn icon_button<'a>(name: &'static str, tip: impl Into<String>, message: Option<Message>) -> Element<'a, Message> {
    let b = button::icon(icon_handle(name)).on_press_maybe(message);
    household_widgets::tooltip_with(b, widget::text(tip.into()), widget::tooltip::Position::Bottom).into()
}

/// The sidebars' toggles have no icon in COSMIC's theme (nor in what it inherits, as installed):
/// these are drawn here, a window with its left or right side filled
const SIDEBAR_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path fill="#000" fill-rule="evenodd" d="M3 1.5h10A2.5 2.5 0 0 1 15.5 4v8a2.5 2.5 0 0 1-2.5 2.5H3A2.5 2.5 0 0 1 .5 12V4A2.5 2.5 0 0 1 3 1.5zM2 4v8a1 1 0 0 0 1 1h3V3H3a1 1 0 0 0-1 1zm5.5-1v10H13a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1z"/><path fill="#000" fill-opacity=".4" d="M3 3h3v10H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/></svg>"##;
const SIDEBAR_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path fill="#000" fill-rule="evenodd" d="M3 1.5h10A2.5 2.5 0 0 1 15.5 4v8a2.5 2.5 0 0 1-2.5 2.5H3A2.5 2.5 0 0 1 .5 12V4A2.5 2.5 0 0 1 3 1.5zM2 4v8a1 1 0 0 0 1 1h5.5V3H3a1 1 0 0 0-1 1zm8-1v10h3a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1z"/><path fill="#000" fill-opacity=".4" d="M10 3h3a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-3z"/></svg>"##;

/// An icon by its freedesktop name, or one of the app's own (`sidebar-left`, `sidebar-right`)
pub fn icon_handle(name: &'static str) -> widget::icon::Handle {
    match name {
        "sidebar-left" => widget::icon::from_svg_bytes(SIDEBAR_LEFT).symbolic(true),
        "sidebar-right" => widget::icon::from_svg_bytes(SIDEBAR_RIGHT).symbolic(true),
        // Cerea's views icons (res/icons, from its origin/main) and the terminal's agent session
        "paper-mode-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/paper-mode-symbolic.svg").as_slice()).symbolic(true),
        "source-view-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/source-view-symbolic.svg").as_slice()).symbolic(true),
        // The prover logos (Tom approved them 8 Nov; drafts until Juliet approves them for household-ui)
        "isabelle-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/isabelle-symbolic.svg").as_slice()).symbolic(true),
        "lean-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/lean-symbolic.svg").as_slice()).symbolic(true),
        "ai-session-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/ai-session-symbolic.svg").as_slice()).symbolic(true),
        #[cfg(windows)]
        "view-dual-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/view-dual-symbolic.svg").as_slice()).symbolic(true),
        #[cfg(windows)]
        "view-paged-symbolic" => widget::icon::from_svg_bytes(include_bytes!("../res/icons/view-paged-symbolic.svg").as_slice()).symbolic(true),
        _ => widget::icon::from_name(name).handle(),
    }
}

/// A thin vertical line between groups of a bar
pub fn divider<'a>(height: f32) -> Element<'a, Message> {
    widget::container(widget::Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(height))
        .class(theme::Container::custom(|theme| iced::widget::container::Style {
            background: Some(Color { a: 0.2, ..Color::from(theme.cosmic().on_bg_color()) }.into()),
            ..Default::default()
        }))
        .into()
}

/// A small spinner, for work in progress. Its faint ring shows that it is one even in a still frame
pub fn spinner<'a>(size: f32) -> Element<'a, Message> {
    let text: Color = theme::active().cosmic().on_bg_color().into();
    widget::progress_bar::circular::Circular::new().size(size).bar_height(2.0).track_color(Color { a: 0.18, ..text }).into()
}

/// A short label on a rounded tinted background: a count, a state
pub fn badge<'a>(text: String, tint: fn(&cosmic::Theme) -> Color) -> Element<'a, Message> {
    widget::container(widget::text::caption(text).font(cosmic::font::semibold()))
        .padding([0, 6])
        .class(theme::Container::custom(move |theme| {
            let c = tint(theme);
            iced::widget::container::Style {
                background: Some(Color { a: 0.22, ..c }.into()),
                text_color: Some(readable_on(theme, c)),
                border: Border { radius: 8.0.into(), ..Default::default() },
                ..Default::default()
            }
        }))
        .into()
}

/// A colour's own hue, deep enough to read on the theme's page (lighter in a dark theme, darker
/// in a light one)
pub fn readable_on(theme: &cosmic::Theme, c: Color) -> Color {
    let text: Color = theme.cosmic().on_bg_color().into();
    if theme.cosmic().is_dark { blend(c, Color { a: c.a, ..text }, 0.35) } else { blend(c, Color { a: c.a, ..Color::BLACK }, 0.3) }
}

pub fn blend(a: Color, b: Color, t: f32) -> Color {
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

pub fn destructive(theme: &cosmic::Theme) -> Color {
    theme.cosmic().destructive_color().into()
}

pub fn warning(theme: &cosmic::Theme) -> Color {
    theme.cosmic().warning_color().into()
}

pub fn success(theme: &cosmic::Theme) -> Color {
    theme.cosmic().success_color().into()
}

pub fn accent(theme: &cosmic::Theme) -> Color {
    theme.cosmic().accent_color().into()
}

/// An icon drawn in a colour of the theme. An icon's tint has no transparency of its own (only
/// its colour is taken), so a faint colour is mixed with the page here
pub fn tinted_icon<'a>(name: &'static str, size: u16, tint: fn(&cosmic::Theme) -> Color) -> Element<'a, Message> {
    widget::icon::from_name(name)
        .size(size)
        .icon()
        .class(theme::Svg::custom(move |theme| {
            let c = readable_on(theme, tint(theme));
            let page: Color = theme.cosmic().bg_color().into();
            iced::widget::svg::Style { color: Some(Color { a: 1.0, ..blend(page, Color { a: 1.0, ..c }, c.a) }) }
        }))
        .into()
}

/// Icons that go with secondary text: `tones::secondary_text`, the darkest tone on a light theme,
/// the text's colour faded towards the page on a dark one
pub fn muted(theme: &cosmic::Theme) -> Color {
    super::tones::secondary_text(theme, 0.7)
}

/// The text's colour, faded further (for what cannot be used yet)
pub fn dimmed(theme: &cosmic::Theme) -> Color {
    Color { a: 0.35, ..Color::from(theme.cosmic().on_bg_color()) }
}

/// A backend's mark: a small rounded square with its initial, in its colour
pub fn backend_mark<'a>(backend: &str) -> Element<'a, Message> {
    household_widgets::tooltip_with(backend_glyph(backend), widget::text(backend_label(backend)), widget::tooltip::Position::Bottom).into()
}

/// A backend's mark without its tooltip
pub fn backend_glyph<'a>(backend: &str) -> Element<'a, Message> {
    let (letter, rgb): (&str, [u8; 3]) = match backend {
        "lean" => ("L", [0x3a, 0x8f, 0xe8]),
        "rocq" | "coq" => ("R", [0xe8, 0x7a, 0x2c]),
        _ => ("I", [0xd9, 0x9a, 0x1e]),
    };
    let base = Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
    widget::container(widget::text(letter).size(11.0).font(cosmic::font::bold()))
            .width(Length::Fixed(18.0))
            .height(Length::Fixed(18.0))
            .center_x(Length::Fixed(18.0))
            .center_y(Length::Fixed(18.0))
            .class(theme::Container::custom(move |theme| iced::widget::container::Style {
                background: Some(Color { a: 0.24, ..base }.into()),
                text_color: Some(readable_on(theme, base)),
                border: Border { radius: 4.0.into(), width: 1.0, color: Color { a: 0.55, ..base } },
                ..Default::default()
            }))
        .into()
}

pub fn backend_label(backend: &str) -> &'static str {
    match backend {
        "lean" => "Lean",
        "rocq" | "coq" => "Rocq",
        _ => "Isabelle",
    }
}

// ----- the header bar

/// The header's start: the sidebar's toggle, then the menu bar
pub fn header_start(app: &App) -> Vec<Element<'_, Message>> {
    vec![
        icon_button("sidebar-left", "Show or hide the sidebar (F9)", Some(Message::ToggleSidebar)),
        super::menubar::bar(app),
    ]
}

/// Cerea's views bar for Literate and Source: two icon parts joined, rounded at the ends only, the
/// chosen one in the muted accent; the same two parts with no document open, dimmed, saying why
pub fn views_bar(app: &App) -> Element<'_, Message> {
    let t = app.workspace.as_ref().and_then(|w| w.theory.as_ref()).filter(|_| !app.shell.settings_open);
    let [tl, tr, br, bl] = theme::active().cosmic().corner_radii.radius_xl;
    let parts = [
        (Mode::Literate, "paper-mode-symbolic", "Literate: the document as a page of text and proofs"),
        (Mode::Source, "source-view-symbolic", "Source: the document's own text"),
    ];
    let last = parts.len() - 1;
    let space = sp();
    let row: Vec<Element<'_, Message>> = parts
        .into_iter()
        .enumerate()
        .map(|(n, (mode, icon, tip))| {
            let radius = [if n == 0 { tl } else { 0.0 }, if n == last { tr } else { 0.0 }, if n == last { br } else { 0.0 }, if n == 0 { bl } else { 0.0 }];
            let b = button::custom(widget::icon(icon_handle(icon)).size(16))
                .class(super::tones::toggled_rounded(t.is_some_and(|t| t.mode == mode), radius))
                .padding([space.space_xxs, space.space_xs])
                .on_press_maybe(t.map(|_| Message::SetMode(mode)));
            let tip = if t.is_some() { tip.to_string() } else { "Open a document to choose how it is shown".to_string() };
            household_widgets::tooltip_with(b, widget::text(tip), widget::tooltip::Position::Bottom).into()
        })
        .collect();
    widget::container(widget::Row::with_children(row).align_y(Alignment::Center))
        .class(theme::Container::custom(|t| {
            let c = t.cosmic();
            iced::widget::container::Style {
                background: Some(Color::from(c.background(t.transparent).component.base).into()),
                border: Border { radius: c.corner_radii.radius_xl.into(), width: 1.0, color: c.bg_divider().into() },
                ..Default::default()
            }
        }))
        .into()
}

/// The Open in button (Windows': there is no agent session there): a menu of the session's folder in Files, in Zed, or in a terminal
#[cfg_attr(not(windows), allow(dead_code))]
pub fn open_in(app: &App) -> Element<'static, Message> {
    let folder = app.workspace.as_ref().and_then(|w| w.info.as_ref()).is_some_and(|i| i["folder"].as_str().is_some());
    let row = |label: &str, opener: link::Opener| {
        if folder {
            super::menubar::Row::Item { label: label.into(), keys: "", message: Message::OpenFolder(opener), bold: false }
        } else {
            super::menubar::Row::Off { label: label.into(), keys: "", why: "Open a session first".into() }
        }
    };
    let rows = vec![row("Open in Files", link::Opener::Files), row("Open in Zed", link::Opener::Zed), row("Open a terminal here", link::Opener::Terminal)];
    let root = household_widgets::tooltip_with(
        button::custom(
            widget::row::with_capacity(2)
                .spacing(2)
                .align_y(Alignment::Center)
                .push(widget::icon(icon_handle("folder-open-symbolic")).size(16))
                .push(widget::icon(icon_handle("pan-down-symbolic")).size(12)),
        )
        .class(theme::Button::MenuRoot)
        .padding([4, 8]),
        widget::text("Open the session's folder in Files, Zed or a terminal"),
        widget::tooltip::Position::Bottom,
    );
    super::menubar::dropdown(root.into(), rows)
}

/// The goal beside the text when there is room (off: under the construct, the page centred)
pub fn goal_beside_button<'a>() -> Element<'a, Message> {
    let beside = super::view::goal_beside_on();
    household_widgets::tooltip_with(
        // (a toggle: on, filled with the muted accent, household rule 6)
        widget::button::icon(icon_handle(if beside { "view-dual-symbolic" } else { "view-paged-symbolic" }))
            .class(if beside { super::tones::muted_button(theme::Button::Icon) } else { theme::Button::Icon })
            .on_press(Message::ToggleGoalBeside),
        widget::text(if beside {
            "The goal beside the text when there is room: click to keep it under the proof, the page centred"
        } else {
            "The goal under the proof, the page centred: click to put it beside the text when there is room"
        }),
        widget::tooltip::Position::Bottom,
    )
    .into()
}

/// The header's end: Open in, the views bar, the goal's place and the right sidebar. All of them
/// are there with no session or the settings page open (the views dimmed), so that nothing moves
pub fn header_end(app: &App) -> Vec<Element<'_, Message>> {
    #[cfg(not(windows))]
    let open = super::agent_session::split(app);
    // (on Windows the button holds only the folder in Files, Zed or a terminal, as far as each works there)
    #[cfg(windows)]
    let open = open_in(app);
    let mut items: Vec<Element<'_, Message>> = vec![open, views_bar(app)];
    items.push(goal_beside_button());
    items.push(icon_button("sidebar-right", "Show or hide proof output and tools", Some(Message::ToggleRight)));
    items
}

/// The prover's state in the header: the status chip, then pause and stop (see `chip`)
pub fn header_center(app: &App) -> Vec<Element<'_, Message>> {
    // (no session: no chip and no pause or stop, rather than a disabled set)
    if app.workspace.is_none() {
        return Vec::new();
    }
    let mut items = vec![super::file_picker::header(app).unwrap_or_else(|| super::chip::chip(app))];
    items.extend(super::chip::controls(app));
    items
}

/// Import state already reported by the prover. Building this summary does not consult Lake.
#[derive(Default)]
pub struct ImportProgress {
    pub checked: usize,
    pub waiting: usize,
    pub blocked: usize,
    pub next: Vec<(String, u64)>,
    pub errors: Vec<String>,
}

#[derive(Default)]
pub struct ImportProgressCache(std::cell::RefCell<Option<(usize, usize, String, std::sync::Arc<ImportProgress>)>>);

impl ImportProgressCache {
    pub fn invalidate(&self) {
        self.0.borrow_mut().take();
    }
}

pub fn import_progress(ws: &Workspace, path: &str) -> std::sync::Arc<ImportProgress> {
    let entries = ws.activity.as_ref().and_then(|a| a["theories"].as_array());
    let Some(entries) = entries.filter(|_| ws.opening.as_deref().is_none_or(|opening| opening == path)) else {
        return std::sync::Arc::default();
    };
    let address = entries.as_ptr() as usize;
    let mut cache = ws.import_progress.0.borrow_mut();
    if let Some((previous, len, file, progress)) = cache.as_ref()
        && *previous == address && *len == entries.len() && file == path
    {
        return progress.clone();
    }

    let mut progress = ImportProgress::default();
    let by_path: HashMap<_, _> = entries.iter().filter_map(|entry| Some((entry["path"].as_str()?, entry))).collect();
    fn imports(entry: &serde_json::Value) -> impl Iterator<Item = &str> {
        entry["imports"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str)
    }
    let mut stack: Vec<_> = by_path.get(path).into_iter().flat_map(|entry| imports(entry)).collect();
    let mut seen = std::collections::HashSet::from([path]);
    while let Some(import) = stack.pop() {
        if !seen.insert(import) { continue; }
        let Some(entry) = by_path.get(import) else { continue };
        if entry["consolidated"].as_bool() == Some(true) {
            progress.checked += 1;
        } else {
            progress.waiting += 1;
            let failed = entry["failed"].as_u64().unwrap_or(0) > 0
                || entry["header_errors"].as_array().is_some_and(|errors| !errors.is_empty());
            if failed {
                progress.blocked += 1;
                if progress.errors.len() < 3 {
                    progress.errors.push(file_name(import).into());
                }
            }
            if progress.next.len() < 3 {
                progress.next.push((file_name(import).into(), entry["percentage"].as_u64().unwrap_or(0)));
            }
        }
        stack.extend(imports(entry));
    }
    let progress = std::sync::Arc::new(progress);
    *cache = Some((address, entries.len(), path.into(), progress.clone()));
    progress
}

// ----- a machine's connection, as every part of the window says it

/// Whether a machine's host is reached: connected, being connected (with what is being tried), or
/// not (with why)
#[derive(Clone, Debug, PartialEq)]
pub enum Conn {
    Connected,
    Connecting(String),
    Offline(String),
}

/// A link's connection. The app sets its sender and its status together (`connected`,
/// `disconnected: why`, or what it is trying); the status alone decides, so that a link read
/// from either says the same everywhere
pub fn connection(link: &super::Link) -> Conn {
    if link.sender.is_some() || link.status == "connected" {
        Conn::Connected
    } else if let Some(why) = link.status.strip_prefix("disconnected") {
        Conn::Offline(why.trim_start_matches(':').trim().to_string())
    } else {
        Conn::Connecting(link.status.clone())
    }
}

impl Conn {
    pub fn word(&self) -> &'static str {
        match self {
            Conn::Connected => "connected",
            Conn::Connecting(_) => "connecting…",
            Conn::Offline(_) => "not connected",
        }
    }

    /// What is tried, or why it failed, when there is something to say
    pub fn detail(&self) -> Option<&str> {
        match self {
            Conn::Connected => None,
            Conn::Connecting(what) | Conn::Offline(what) => Some(what.as_str()).filter(|w| !w.is_empty() && *w != "starting"),
        }
    }

    pub fn tint(&self) -> fn(&cosmic::Theme) -> Color {
        match self {
            Conn::Connected => success,
            Conn::Connecting(_) => warning,
            Conn::Offline(_) => destructive,
        }
    }

    /// A small dot in the connection's colour
    pub fn dot<'a>(&self, size: f32) -> Element<'a, Message> {
        let tint = self.tint();
        widget::container(widget::Space::new())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .class(theme::Container::custom(move |theme| iced::widget::container::Style {
                background: Some(tint(theme).into()),
                border: Border { radius: (size / 2.0).into(), ..Default::default() },
                ..Default::default()
            }))
            .into()
    }
}

// ----- the status bar

/// The status bar's height: fixed, so that the page above never moves for it
pub const STATUS_BAR_HEIGHT: f32 = 28.0;

/// The name a cell is known by (`lemma add_zero: …` is "add_zero"), when it is a statement
pub fn block_name(t: &super::editor::Theory, block: &super::theory::Block) -> Option<String> {
    if block.kind != super::theory::Kind::Formal {
        return None;
    }
    let first: String = t.local.chars().skip(block.start).take(block.end.saturating_sub(block.start).min(200)).collect();
    first
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .map(|w| w.trim_matches(|c| c == ':' || c == '"' || c == '[').to_string())
        .filter(|n| !n.is_empty())
}

/// The name of the place Back goes to: the cell's name (`lemma add_zero` is "add_zero"), else the
/// file's
pub fn back_name(app: &App) -> Option<String> {
    let (path, at) = app.back.last()?;
    let t = app.workspace.as_ref()?.theory.as_ref()?;
    if *path == t.path {
        let local = App::local_offset_pub(t, *at);
        if let Some(n) = t.blocks.iter().find(|b| b.start <= local && local < b.end.max(b.start + 1)).and_then(|b| block_name(t, b)) {
            return Some(n);
        }
    }
    Some(file_name(path).to_string())
}

/// A link in the status bar: a caption pressed like a link, in a colour of its own
fn bar_link<'a>(label: String, tip: String, red: bool, message: Message) -> Element<'a, Message> {
    let tone: fn(&cosmic::Theme) -> iced::widget::text::Style = if red {
        |t| iced::widget::text::Style { color: Some(super::sidebar::muted_red(t)), ..Default::default() }
    } else {
        |t| iced::widget::text::Style { color: Some(super::sidebar::muted_amber(t)), ..Default::default() }
    };
    household_widgets::tooltip_with(
        button::custom(widget::text::caption(label).wrapping(iced::widget::text::Wrapping::None).class(theme::Text::Custom(tone)))
            .padding(0)
            .class(theme::Button::Link)
            .on_press(message),
        widget::text(tip),
        widget::tooltip::Position::Top,
    )
    .into()
}

/// What the status bar's left says: Back after a jump, then the cells that fail and those left
/// unfinished, each a link to the next of its kind
pub fn status_links(app: &App) -> Vec<Element<'_, Message>> {
    let mut out: Vec<Element<'_, Message>> = Vec::new();
    let Some(t) = app.workspace.as_ref().and_then(|w| w.theory.as_ref()).filter(|_| !app.shell.settings_open) else { return out };
    if let Some(name) = back_name(app) {
        out.push(
            household_widgets::tooltip_with(
                button::custom(
                    widget::row::with_capacity(2)
                        .spacing(4)
                        .align_y(Alignment::Center)
                        .push(widget::icon::from_name("go-previous-symbolic").size(12).icon())
                        .push(widget::text::caption(format!("Back to {name}")).wrapping(iced::widget::text::Wrapping::None)),
                )
                .padding(0)
                .class(theme::Button::Link)
                .on_press(Message::Back),
                widget::text("Back to where Ctrl+click came from (Alt+Left)"),
                widget::tooltip::Position::Top,
            )
            .into(),
        );
    }
    let (failed, unfinished) = super::attention::counts(t);
    let mut problems: Vec<Element<'_, Message>> = Vec::new();
    if failed > 0 {
        problems.push(bar_link(format!("{failed} failed"), "Go to the next failed cell (F8)".into(), true, Message::Shell(Msg::NextProblem(super::attention::Problem::Failed))));
    }
    if unfinished > 0 {
        problems.push(bar_link(format!("{unfinished} unfinished"), "Go to the next unfinished cell (Shift+F8)".into(), false, Message::Shell(Msg::NextProblem(super::attention::Problem::Unfinished))));
    }
    let n = problems.len();
    if n > 0 && !out.is_empty() {
        out.push(divider(14.0));
    }
    for (i, p) in problems.into_iter().enumerate() {
        if i > 0 && i < n {
            out.push(widget::text::caption("\u{b7}").into());
        }
        out.push(p);
    }
    out
}

/// The bar at the window's foot, always there with a document open: vim's mode as a badge (with
/// vim keys on), at the left Back and the links to what fails, at the right the app's last word
/// (what went wrong), the connection and the key hint for what has the focus. What passed is a
/// toast, and the prover's state is the header's chip
pub fn status_bar(app: &App) -> Option<Element<'_, Message>> {
    let theory = app.workspace.as_ref().and_then(|w| w.theory.as_ref()).filter(|_| !app.shell.settings_open);
    // (the open session's machine, when it is not connected; connected, it goes unsaid)
    let disconnected = app.workspace.as_ref().and_then(|w| app.link(&w.machine)).map(|l| (l, connection(l))).filter(|(_, c)| *c != Conn::Connected);
    if theory.is_none() && app.status.is_none() && disconnected.is_none() {
        return None;
    }
    let s = sp();
    let mut left = widget::row::with_capacity(8).spacing(s.space_s).align_y(Alignment::Center);
    if app.vim_enabled && theory.is_some() {
        left = left.push(vim_badge(app.vim.mode));
    }
    for item in status_links(app) {
        left = left.push(item);
    }
    // The key hint of what has the focus
    let mut hints: Vec<Element<'_, Message>> = Vec::new();
    if let Some(t) = theory
        && let Some(be) = t.block_editor.as_ref().filter(|_| t.mode == Mode::Literate)
    {
        if be.preview.is_some() {
            hints.push(widget::text::caption("The preview follows your typing").into());
        }
        let hint = app.workspace.as_ref().and_then(super::flow::key_hint).unwrap_or_else(|| "Esc or a click outside finishes editing".into());
        hints.push(widget::text::caption(hint).into());
    } else if let Some(hint) = theory.and(app.workspace.as_ref()).and_then(super::flow::key_hint) {
        hints.push(widget::text::caption(hint).into());
    }
    let mut row = widget::row::with_capacity(6).spacing(s.space_s).align_y(Alignment::Center).push(left).push(widget::Space::new().width(Length::Fill));
    let mut first = true;
    if let Some(status) = &app.status {
        row = row.push(widget::text::caption(status.clone()).wrapping(iced::widget::text::Wrapping::None));
        first = false;
    }
    if let Some((l, conn)) = disconnected {
        if !first {
            row = row.push(divider(14.0));
        }
        first = false;
        let text = format!("{} {}", l.name, conn.word());
        let mut field = widget::row::with_capacity(2).spacing(6).align_y(Alignment::Center).push(conn.dot(8.0)).push(widget::text::caption(text).wrapping(iced::widget::text::Wrapping::None));
        if let Some(why) = conn.detail() {
            field = field.push(widget::text::caption(format!("({why})")).wrapping(iced::widget::text::Wrapping::None));
        }
        row = row.push(field);
    }
    for h in hints {
        if !first {
            row = row.push(divider(14.0));
        }
        first = false;
        row = row.push(h);
    }
    Some(
        widget::container(row)
            .padding(Padding { left: s.space_s as f32, right: s.space_s as f32, top: 0.0, bottom: 0.0 })
            .width(Length::Fill)
            .height(Length::Fixed(STATUS_BAR_HEIGHT))
            .center_y(Length::Fixed(STATUS_BAR_HEIGHT))
            // (no background of its own: the window's page shows through, in either theme, so the
            // bar is set apart by its fixed place and height and the page's pixels stay the page's)
            .class(theme::Container::custom(|theme| iced::widget::container::Style {
                text_color: Some(theme.cosmic().on_bg_color().into()),
                ..Default::default()
            }))
            .into(),
    )
}

/// Fields of a status bar, a thin line between each two (never before the first)
fn fields_row<'a>(fields: Vec<Element<'a, Message>>) -> iced::widget::Row<'a, Message, cosmic::Theme, cosmic::Renderer> {
    let mut row = widget::row::with_capacity(2 * fields.len() + 4).spacing(sp().space_s).align_y(Alignment::Center);
    for (i, f) in fields.into_iter().enumerate() {
        if i > 0 {
            row = row.push(divider(14.0));
        }
        row = row.push(f);
    }
    row
}

/// Vim's mode, as a badge: a status, so the full accent (not a chosen part of a row), its text
/// through the fill rule on it (household rule 6)
fn vim_badge<'a>(mode: super::vim::Mode) -> Element<'a, Message> {
    widget::container(widget::text::caption(mode.label()).font(cosmic::font::semibold()))
        .padding([1, 8])
        .class(theme::Container::custom(|theme| {
            let c = theme.cosmic();
            iced::widget::container::Style {
                background: Some(Color::from(c.accent_color()).into()),
                text_color: Some(super::tones::on_accent(theme, c.on_bg_color().into())),
                border: Border { radius: 4.0.into(), ..Default::default() },
                ..Default::default()
            }
        }))
        .into()
}

/// The status bar of a window of its own (the proof window, a reference window): the same fields
/// as the main window's, under a line
pub fn window_status_bar<'a>(vim: Option<super::vim::Mode>, status: Option<Status>, hints: &[&str]) -> Element<'a, Message> {
    let mut fields: Vec<Element<'a, Message>> = Vec::new();
    fields.extend(vim.map(vim_badge));
    fields.extend(status.map(block_status));
    fields.extend(hints.iter().map(|h| widget::text::caption(h.to_string()).into()));
    let s = sp();
    widget::column::with_capacity(2)
        .push(widget::divider::horizontal::light())
        .push(
            widget::container(fields_row(fields))
                .padding(Padding { left: s.space_s as f32, right: s.space_s as f32, top: 0.0, bottom: 0.0 })
                .width(Length::Fill)
                .height(Length::Fixed(STATUS_BAR_HEIGHT))
                .center_y(Length::Fixed(STATUS_BAR_HEIGHT)),
        )
        .into()
}

/// The open block's checking, with an icon (a spinner while it is being checked)
fn block_status<'a>(status: Status) -> Element<'a, Message> {
    let (icon, text): (Element<'a, Message>, &str) = match status {
        Status::Failed => (tinted_icon("dialog-error-symbolic", 14, destructive), "Failing"),
        Status::Running => (spinner(12.0), "Checking"),
        Status::Unprocessed => (spinner(12.0), "Waiting to be checked"),
        Status::Warned => (tinted_icon("dialog-warning-symbolic", 14, warning), "Checked, with warnings"),
        Status::Finished => (tinted_icon("emblem-ok-symbolic", 14, success), "Checked"),
    };
    widget::row::with_capacity(2).spacing(6).align_y(Alignment::Center).push(icon).push(widget::text::caption(text)).into()
}
