//! The switch for AI access, and the window that explains it. Requests are answered from
//! a copy of what the app shows, so they never wait for the window or change anything.
//! Suggested changes are only kept for the user to decide on.
use super::{kit::*, save::counted_changes, suggestions::Suggestions};
use crate::language::tr;
use crate::*;
use sesp_ipc::{OpenPlugin, PluginList, Reply, Request, Server, ShownRecord};
use sesp_service::{
    Inclusion, SessionState, logs,
    query::{Reader, RecordQuery, View},
};
use std::{
    ffi::OsString,
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

const HELPER: &str = if cfg!(windows) {
    "sespstudio-mcp.exe"
} else {
    "sespstudio-mcp"
};

/// What the listening thread shares with the window.
#[derive(Default)]
struct Shared {
    plugins: PluginList,
    /// What the questions about records are answered from.
    view: Arc<View>,
    /// Why the unsaved changes cannot be read, if they cannot.
    problem: Option<String>,
    /// The draft revision that `view` was made from.
    revision: Option<u64>,
    asked: usize,
    last: Option<SystemTime>,
}

/// Listens while it exists.
pub(crate) struct AiAccess {
    shared: Arc<Mutex<Shared>>,
    /// Ends searches that are still running.
    stop: Arc<AtomicBool>,
    _server: Server,
}

impl Drop for AiAccess {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct AiDialog {
    pub(crate) error: Option<String>,
    copied: bool,
    /// Show only the entry, for settings that have other servers.
    pub(crate) entry_only: bool,
    /// Where the helper is expected, and whether it is there.
    helper: PathBuf,
    helper_found: bool,
    focus: gpui::FocusHandle,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A question for the log: the tool, and what it is about. Texts are left out.
fn described(request: &Request) -> (&'static str, String) {
    let record = |plugin: &str, id: &str| format!("{plugin} {id}");
    match request {
        Request::ListPlugins => ("AI: list plugins", String::new()),
        Request::PluginContents { plugin } => ("AI: plugin contents", plugin.clone()),
        Request::SearchRecords { plugin, .. } => (
            "AI: search records",
            plugin.clone().unwrap_or_else(|| "all plugins".into()),
        ),
        Request::ReadRecord { plugin, form_id } => ("AI: read record", record(plugin, form_id)),
        Request::FindReferences { plugin, form_id } => {
            ("AI: find references", record(plugin, form_id))
        }
        Request::SuggestChanges { changes, .. } => {
            ("AI: suggest changes", counted_changes(changes.len()))
        }
        Request::SuggestCopy { .. } => ("AI: suggest copy", String::new()),
        Request::ListSuggestions => ("AI: list suggestions", String::new()),
    }
}

/// Runs on a thread of its own and works on a copy, so the window never waits for it.
fn answer(
    shared: &Mutex<Shared>,
    suggestions: &Suggestions,
    reader: &Reader,
    stop: &AtomicBool,
    request: Request,
) -> Reply {
    let view = {
        let mut shared = lock(shared);
        shared.asked += 1;
        shared.last = Some(SystemTime::now());
        if request == Request::ListPlugins {
            return Reply::Plugins(shared.plugins.clone());
        }
        if let Some(problem) = &shared.problem {
            return Reply::Error(format!("The unsaved changes cannot be read: {problem}"));
        }
        Arc::clone(&shared.view)
    };
    let found = match request {
        Request::ListPlugins => return Reply::Error("already answered".into()),
        Request::PluginContents { plugin } => reader.plugin_contents(&view, &plugin, stop),
        Request::SearchRecords {
            text,
            plugin,
            record_type,
            limit,
            offset,
        } => {
            let query = RecordQuery {
                text,
                plugin,
                record_type,
                limit,
                offset,
            };
            let found = reader.search(&view, &query, stop);
            found.and_then(|found| Ok(serde_json::to_value(found)?))
        }
        Request::SuggestChanges { reason, changes } => {
            suggestions.suggest(&view, &reason, changes, stop)
        }
        Request::SuggestCopy { reason, copy } => {
            suggestions.suggest_copy(&view, &reason, copy, stop)
        }
        Request::ListSuggestions => Ok(suggestions.lock().list()),
        Request::ReadRecord { plugin, form_id } => {
            reader.read_record(&view, &plugin, &form_id, stop)
        }
        Request::FindReferences { plugin, form_id } => {
            reader.find_references(&view, &plugin, &form_id, stop)
        }
    };
    match found {
        Ok(found) => Reply::Data(found),
        Err(error) => Reply::Error(error.to_string()),
    }
}

/// The helper is built next to the app.
fn helper_path() -> PathBuf {
    let app = env::current_exe().unwrap_or_default();
    app.with_file_name(HELPER)
}

impl ProofOfConcept {
    pub(crate) fn ai_is_on(&self) -> bool {
        self.view.ai.is_some()
    }

    /// The loaded plugins as the record list shows them.
    pub(crate) fn open_plugins(&self) -> PluginList {
        let states =
            sesp_service::selection_states(&self.plugins, &self.targets).unwrap_or_default();
        let loaded = |state: &Inclusion| matches!(state, Inclusion::Explicit | Inclusion::Required);
        let plugins: Vec<_> = self
            .plugins
            .iter()
            .zip(&states)
            .filter(|(_, state)| loaded(state))
            .map(|(plugin, state)| OpenPlugin {
                name: plugin.name.clone(),
                selected: *state == Inclusion::Explicit,
                masters: plugin.masters.clone(),
                is_new: self.unsaved_state(&plugin.name) == Some(SessionState::New),
                unsaved_changes: self.changes_of(&plugin.name),
            })
            .collect();
        PluginList {
            shown: self
                .inspected_name
                .clone()
                .filter(|_| self.inspected.is_some()),
            shown_record: self.shown_record(),
            not_loaded: self.plugins.len() - plugins.len(),
            plugins,
        }
    }

    fn shown_record(&self) -> Option<ShownRecord> {
        let details = self.details.as_ref()?;
        let source = self.active_draft_source()?;
        let id = details.editor_id.as_deref();
        (source.signature != *b"TES4").then(|| ShownRecord {
            form_id: format!("{:08X}", source.location.raw_form_id),
            r#type: signature_label(source.signature),
            editor_id: id.map(|id| String::from_utf8_lossy(id).into_owned()),
        })
    }

    /// Give the listening thread what the window shows now.
    pub(crate) fn sync_ai_access(&mut self) {
        if let Some(ai) = &self.view.ai {
            let plugins = self.open_plugins();
            let mut shared = lock(&ai.shared);
            let revision = Some(self.draft_workspace.revision());
            let root = self.data_root.clone().unwrap_or_default();
            let names = plugins.plugins.iter().map(|plugin| plugin.name.clone());
            let names: Vec<_> = names.collect();
            if shared.revision != revision
                || shared.view.root != root
                || shared.view.plugins != names
            {
                let (edits, problem) = match self.draft_workspace.session_edits() {
                    Ok(edits) => (edits, None),
                    Err(error) => (Default::default(), Some(error.to_string())),
                };
                shared.problem = problem;
                shared.view = Arc::new(View {
                    root,
                    plugins: names,
                    edits,
                });
                shared.revision = revision;
            }
            if shared.plugins != plugins {
                shared.plugins = plugins;
            }
        }
    }

    pub(crate) fn open_ai_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        focus.focus(window);
        let helper = helper_path();
        self.view.ai_dialog = Some(AiDialog {
            error: None,
            copied: false,
            entry_only: false,
            helper_found: helper.is_file(),
            helper,
            focus,
        });
    }

    pub(crate) fn close_ai_access(&mut self, window: &mut Window) {
        if self.view.ai_dialog.take().is_some() {
            self.focus_fields(window);
        }
    }

    /// Turn access on with a new key, or off. It is always off when the app starts.
    pub(crate) fn toggle_ai_access(
        &mut self,
        local_app_data: Option<OsString>,
        cx: &mut Context<Self>,
    ) {
        if self.view.ai.take().is_some() {
            logs::info("AI access off");
            return;
        }
        let shared = Arc::<Mutex<Shared>>::default();
        let stop = Arc::<AtomicBool>::default();
        let suggestions = self.view.suggestions.clone();
        let (asked, stopped, reader) = (Arc::clone(&shared), Arc::clone(&stop), Reader::default());
        let started = match local_app_data {
            Some(base) => Server::start_noting(
                Path::new(&base),
                move |request| {
                    let (what, of) = described(&request);
                    let reply = {
                        let _timer = logs::timer(what, &of);
                        answer(&asked, &suggestions, &reader, &stopped, request)
                    };
                    let error = match &reply {
                        Reply::Error(error) => format!(", which failed: {error}"),
                        _ => String::new(),
                    };
                    let of = match of.is_empty() {
                        true => of,
                        false => format!(" ({of})"),
                    };
                    logs::info(&format!("{what}{of}{error}"));
                    reply
                },
                |note| logs::warning(&tr!("AI access: {note}", note = note)),
            )
            .map_err(|error| {
                tr!(
                    "AI access could not be turned on: {error}",
                    error = crate::language::reason(&error)
                )
            }),
            None => {
                Err(tr!("LOCALAPPDATA is unavailable, so AI access cannot be turned on.").into())
            }
        };
        let error = match started {
            Ok(server) => {
                logs::info("AI access on");
                self.view.ai = Some(AiAccess {
                    shared: Arc::clone(&shared),
                    stop,
                    _server: server,
                });
                self.sync_ai_access();
                show_requests(shared, self.view.suggestions.clone(), cx);
                None
            }
            Err(error) => Some(error),
        };
        if let Some(dialog) = &mut self.view.ai_dialog {
            dialog.error = error;
        }
    }

    /// The state in the top bar, which opens the window.
    pub(crate) fn ai_badge(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (text, color) = match self.ai_is_on() {
            true => (tr!("● AI access: on"), 0x8fe3a8),
            false => (tr!("AI access: off"), 0xffffff),
        };
        named("ai-access")
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(HEADER_BADGE))
            .text_size(px(12.))
            .text_color(rgb(color))
            .cursor_pointer()
            .child(text)
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_ai_access(window, cx);
                cx.notify();
            }))
    }

    fn ai_status(&self) -> String {
        let Some(ai) = &self.view.ai else {
            return tr!("Off: AI apps cannot connect. It turns off each time SESPstudio starts.")
                .into();
        };
        let shared = lock(&ai.shared);
        match shared.last {
            Some(last) => tr!(
                "On. Asked {a} so far, last at {b}.",
                a = counted_changes(shared.asked).replace("change", "time"),
                b = super::restore::local_time(last)
            ),
            None => tr!("On. No AI app has asked anything yet.").into(),
        }
    }

    pub(crate) fn ai_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.ai_dialog.as_ref()?;
        let on = self.ai_is_on();
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_ai_access(window);
                    cx.notify();
                }))
        };
        let settings = if dialog.entry_only {
            sesp_ipc::claude_desktop_entry(&dialog.helper)
        } else {
            sesp_ipc::claude_desktop_settings(&dialog.helper)
        };
        let step_2 = if dialog.entry_only {
            tr!(
                "2. In claude_desktop_config.json, put the text below inside \"mcpServers\", after the last server there. Add a comma after that server."
            )
        } else {
            tr!(
                "2. Put the text below into claude_desktop_config.json. Tick the box when the file has other servers already."
            )
        };
        let copied = settings.clone();
        let steps = [
            tr!("1. In Claude Desktop, open Settings, then Developer, and choose Edit Config."),
            step_2,
            tr!(
                "3. Quit Claude Desktop completely, also in the notification area, and start it again."
            ),
            tr!(
                "4. Ask Claude: which plugins are open in SESPstudio? If it does not know SESPstudio, see docs/AI_ACCESS.md."
            ),
        ];
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .px_5()
            .py_4()
            .child(tr!("An AI app on this PC can search and read the plugins that are loaded here, with your unsaved changes. It can also suggest changes, and you approve or reject each one. It cannot save. What it reads can be sent to its AI service."))
            .child(
                bar()
                    .child(
                        btn("ai-toggle")
                            .child(tr!("{a} Allow AI access", a = if on { "☑" } else { "☐" }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_ai_access(this.view.local_app_data.clone(), cx);
                                cx.notify();
                            })),
                    )
                    .child({
                        let status = note(self.ai_status()).flex_1().min_w_0();
                        if on { status } else { status.text_color(rgb(WARN)) }
                    }),
            )
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(tr!("Set up Claude Desktop once")),
            )
            .children(steps.map(note))
            .child(
                bar().child(
                    btn("ai-entry-only")
                        .child(tr!("{a} The file has other servers already", a = if dialog.entry_only { "☑" } else { "☐" }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(dialog) = &mut this.view.ai_dialog {
                                dialog.entry_only = !dialog.entry_only;
                                dialog.copied = false;
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(HINT))
                    .text_size(px(12.))
                    .children(settings.lines().map(|line| {
                        // Leading spaces are not drawn, so they become a margin.
                        let text = line.trim_start().to_owned();
                        let indent = (line.len() - text.len()) as f32;
                        div().pl(px(indent * 6.)).child(text)
                    })),
            )
            .children((!dialog.helper_found).then(|| {
                note(tr!("{HELPER} is not in the folder of SESPstudio yet. Build the whole project with \"cargo build\".", HELPER = HELPER))
                .text_color(rgb(WARN))
            }));
        let message = match (&dialog.error, dialog.copied) {
            (Some(error), _) => Some((error.clone(), true)),
            (None, true) => Some((tr!("Copied.").to_owned(), false)),
            (None, false) => None,
        };
        let buttons = bar()
            .justify_end()
            .child(
                btn("ai-copy")
                    .child(tr!("Copy the text"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()));
                        if let Some(dialog) = &mut this.view.ai_dialog {
                            dialog.copied = true;
                        }
                        cx.notify();
                    })),
            )
            .child(close("ai-done", tr!("Close"), cx));
        Some(
            small_modal(
                tr!("AI access"),
                close("ai-close", "✕", cx),
                body,
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_ai_access(window);
                        cx.notify();
                    }
                },
            )),
        )
    }
}

/// Requests come in on another thread, so the window looks for new ones.
fn show_requests(
    shared: Arc<Mutex<Shared>>,
    suggestions: Suggestions,
    cx: &mut Context<ProofOfConcept>,
) {
    cx.spawn(async move |view, cx| {
        let mut seen = (0, suggestions.lock().version());
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let now = (lock(&shared).asked, suggestions.lock().version());
            let still_on = view.update(cx, |this, cx| {
                if now != seen {
                    cx.notify();
                }
                let ai = this.view.ai.as_ref();
                ai.is_some_and(|ai| Arc::ptr_eq(&ai.shared, &shared))
            });
            if !still_on.unwrap_or(false) {
                return;
            }
            seen = now;
        }
    })
    .detach();
}
