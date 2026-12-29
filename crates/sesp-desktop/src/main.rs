use gpui::{
    App, Application, Bounds, Context, Entity, PathPromptOptions, Subscription, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, rgb, size, uniform_list,
};
use gpui_component::{
    Root,
    input::{Input, InputEvent, InputState},
};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod language;
mod views;

use language::tr;

fn sort_by_profile(entries: &mut [String], profile: &str, plugins_txt: bool) {
    let order = sesp_service::ProfileOrder::parse(profile, plugins_txt);
    entries.sort_by_cached_key(|entry| {
        let name = entry
            .split_once(": ")
            .map_or(entry.as_str(), |(name, _)| name);
        let key = name.to_lowercase();
        (order.position(name).unwrap_or(usize::MAX), key)
    });
}

fn default_plugins_path(local_app_data: Option<std::ffi::OsString>) -> Option<PathBuf> {
    local_app_data.map(|path| {
        PathBuf::from(path)
            .join("Skyrim Special Edition")
            .join("plugins.txt")
    })
}

#[cfg(windows)]
fn registry_game_candidate() -> std::io::Result<Option<PathBuf>> {
    use winreg::{
        RegKey,
        enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY},
    };
    let registry = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut roots = Vec::new();
    for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
        match registry.open_subkey_with_flags(
            r"SOFTWARE\Bethesda Softworks\Skyrim Special Edition",
            KEY_READ | view,
        ) {
            Ok(key) => match key.get_value::<String, _>("Installed Path") {
                Ok(value) if !value.trim().is_empty() => roots.push(PathBuf::from(value)),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    sesp_service::game_data_candidate(&roots)
}

#[cfg(not(windows))]
fn registry_game_candidate() -> std::io::Result<Option<PathBuf>> {
    Ok(None)
}

fn annotate_plugin_list(entries: &mut [String], profile: &str) {
    let order = sesp_service::ProfileOrder::parse(profile, true);
    for entry in entries {
        let name = entry
            .split_once(": ")
            .map_or(entry.as_str(), |(name, _)| name);
        let marker = match order.marker(name) {
            sesp_service::ProfileMarker::Active => "marked active in plugins.txt",
            sesp_service::ProfileMarker::Unmarked => "unmarked in plugins.txt",
            sesp_service::ProfileMarker::Unlisted => "not listed in plugins.txt",
        };
        entry.push_str(&format!(" [{marker}]"));
    }
}

fn probe(
    path: &Path,
    cancelled: &AtomicBool,
) -> std::io::Result<(Vec<String>, Vec<sesp_service::Plugin>)> {
    let mut names = Vec::new();
    let mut plugins = Vec::new();
    for entry in sesp_service::scan_plugins(path, cancelled)? {
        let name = entry.name;
        let status = match entry.metadata {
            Ok((header, plugin)) => {
                let description = format!(
                    "{name}: TES4 header, flags {:#x}, {} masters",
                    header.flags,
                    plugin.masters.len()
                );
                plugins.push(plugin);
                description
            }
            Err(error) => format!("{name}: {error}"),
        };
        names.push(status);
    }
    names.sort();
    Ok((names, plugins))
}

struct ProofOfConcept {
    lines: Vec<String>,
    plugins: Vec<sesp_service::Plugin>,
    targets: Vec<String>,
    error: Option<String>,
    unavailable: usize,
    filter: ListFilter,
    query: String,
    search: Option<Entity<InputState>>,
    _search_subscription: Option<Subscription>,
    record_query: String,
    record_search: Option<Entity<InputState>>,
    _record_search_subscription: Option<Subscription>,
    editor_query: String,
    editor_input: Option<Entity<InputState>>,
    _editor_subscription: Option<Subscription>,
    editor_results: Option<(usize, sesp_service::EditorSearch)>,
    plugin_editor_results: Option<sesp_service::PluginEditorSearch>,
    plugin_form_results: Option<sesp_service::PluginFormSearch>,
    selection_editor_results: Option<sesp_service::SelectedEditorSearch>,
    selection_next_cursor: Option<sesp_service::SelectedSearchCursor>,
    selection_status: Option<String>,
    override_request: Option<sesp_service::OverrideRequest>,
    override_results: Option<sesp_service::OverrideSearch>,
    override_status: Option<String>,
    override_comparison: Option<sesp_service::RecordComparison>,
    override_target: Option<sesp_service::ReferenceTarget>,
    override_compare_hit: Option<sesp_service::OverrideMatch>,
    comparison_uses_drafts: bool,
    selected_comparison_field: Option<usize>,
    show_session_values: bool,
    draft_workspace: sesp_service::draft::DraftWorkspace,
    draft_input: Option<Entity<InputState>>,
    _draft_subscription: Option<Subscription>,
    draft_text: String,
    draft_proposal: Option<sesp_service::draft::DraftProposal>,
    numeric_proposal: Option<sesp_service::draft::NumericProposal>,
    alternate_proposal: Option<sesp_service::draft::AlternateProposal>,
    list_proposal: Option<sesp_service::draft::ListProposal>,
    alternate_picker_entry: Option<usize>,
    creation_proposal: Option<sesp_service::draft::CreationProposal>,
    text_draft_input: Option<Entity<InputState>>,
    _text_draft_subscription: Option<Subscription>,
    text_draft_value: String,
    text_proposal: Option<sesp_service::draft::TextProposal>,
    export_plan: Option<Arc<sesp_service::draft_export::ExportPlan>>,
    export_destination: Option<PathBuf>,
    loading: bool,
    saving: bool,
    cancelled: Arc<AtomicBool>,
    candidate: Option<PathBuf>,
    data_root: Option<PathBuf>,
    inspection: Option<String>,
    inspected: Option<Arc<sesp_service::InspectionSummary>>,
    inspected_name: Option<String>,
    details: Option<sesp_service::RecordDetails>,
    record_context: Option<sesp_service::Plugin>,
    current_location: Option<sesp_service::RecordLocation>,
    reference_history: Option<ReferenceHistory>,
    selected_subrecord: Option<usize>,
    byte_offset: usize,
    browser: BrowserView,
    view: views::ViewState,
}

// One previous record only. Large payloads and indexes are moved, not cloned.
struct ReferenceHistory {
    inspected: Arc<sesp_service::InspectionSummary>,
    name: String,
    details: sesp_service::RecordDetails,
    context: sesp_service::Plugin,
    location: sesp_service::RecordLocation,
    type_index: usize,
    subrecord: Option<usize>,
    byte_offset: usize,
    record_query: String,
    editor_query: String,
    editor_results: Option<(usize, sesp_service::EditorSearch)>,
    plugin_editor_results: Option<sesp_service::PluginEditorSearch>,
    plugin_form_results: Option<sesp_service::PluginFormSearch>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BrowserView {
    Plugins,
    Types,
    SearchResults,
    FormResults,
    SelectionResults,
    Overrides,
    Comparison,
    Drafts,
    History,
    Referrers,
    Records(usize),
    Subrecords(usize),
}

/// Text for one line of a list: only what would break or reorder the line is escaped.
fn escaped_draft_text(value: &str) -> String {
    let mut shown = String::with_capacity(value.len());
    for letter in value.chars() {
        let reorders = matches!(letter, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
        if letter.is_control() || reorders {
            shown.extend(letter.escape_default());
        } else {
            shown.push(letter);
        }
    }
    shown
}

fn byte_summary_label(summary: Option<&sesp_service::ByteSummary>) -> String {
    match summary {
        None => "absent".into(),
        Some(summary) => {
            let preview = summary
                .preview
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect::<Vec<_>>()
                .join(" ");
            tr!(
                "{a} bytes [{preview}{b}]",
                a = summary.len,
                preview = preview,
                b = if summary.len > summary.preview.len() {
                    " …"
                } else {
                    ""
                }
            )
        }
    }
}

use sesp_service::labels::signature_label;

const BYTE_PAGE_SIZE: usize = 128;

fn byte_page(len: usize, offset: usize) -> std::ops::Range<usize> {
    let last = len.saturating_sub(1) / BYTE_PAGE_SIZE * BYTE_PAGE_SIZE;
    let start = offset.min(last) / BYTE_PAGE_SIZE * BYTE_PAGE_SIZE;
    start..start.saturating_add(BYTE_PAGE_SIZE).min(len)
}

/// A stored string as text, if it is NUL-terminated UTF-8 without control characters.
fn readable_text(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes.strip_suffix(&[0])?).ok()?;
    let odd = |c: char| c.is_control() && !matches!(c, '\r' | '\n' | '\t');
    (text.len() <= 4096 && !text.chars().any(odd)).then_some(text)
}

fn schema_value_label(value: &sesp_service::SchemaValue) -> String {
    match value {
        sesp_service::SchemaValue::Signed(value) => value.to_string(),
        sesp_service::SchemaValue::Unsigned(value) => value.to_string(),
        sesp_service::SchemaValue::Float(value) => value.to_string(),
        sesp_service::SchemaValue::Hex(value) => format!("{value:08X}"),
        sesp_service::SchemaValue::FormId(value) => {
            tr!(
                "{value} (raw file-relative)",
                value = format!("{:08X}", value)
            )
        }
        sesp_service::SchemaValue::Scaled(value) => value.to_string(),
        sesp_service::SchemaValue::Flags {
            raw,
            names,
            unknown,
        } => {
            let active = if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            };
            if *unknown == 0 {
                format!("0x{raw:X} ({active})")
            } else {
                tr!(
                    "0x{raw} ({active}; unknown bits 0x{unknown})",
                    raw = format!("{:X}", raw),
                    active = active,
                    unknown = format!("{:X}", unknown)
                )
            }
        }
        sesp_service::SchemaValue::Enum { raw, name } => match name {
            Some(name) => format!("{name} ({raw})"),
            None => tr!("Unknown ({raw})", raw = raw),
        },
        sesp_service::SchemaValue::Text(value) => {
            let prefix = &value[..value.len().min(256)];
            let display = prefix
                .replace('\r', "\\r")
                .replace('\n', "\\n")
                .replace('\t', "\\t");
            format!(
                "{}{}",
                display,
                if value.len() > 256 {
                    tr!(" (truncated)")
                } else {
                    ""
                }
            )
        }
    }
}

fn field_comparison_lines(comparison: &sesp_service::FieldComparison) -> Vec<String> {
    use sesp_service::FieldSide;
    fn status(side: &FieldSide) -> &'static str {
        match side {
            FieldSide::Missing => tr!("subrecord absent"),
            FieldSide::Unsupported => tr!("no supported schema"),
            FieldSide::Invalid => tr!("invalid or unsupported field encoding"),
            FieldSide::Decoded(decoded) if decoded.partial => {
                tr!("partial schema; remaining data is not decoded")
            }
            FieldSide::Decoded(_) => tr!("decoded supported fields"),
        }
    }
    let mut lines = vec![tr!(
        "{a} #{occurrence} · source: {b} · target: {c}",
        a = signature_label(comparison.signature),
        occurrence = comparison.occurrence,
        b = status(&comparison.source),
        c = status(&comparison.target)
    )];
    if !comparison.signatures_match {
        lines.push(
            tr!("Record signatures differ; fields are listed separately, not compared.").into(),
        );
    }
    let source = match &comparison.source {
        FieldSide::Decoded(decoded) => &decoded.fields[..],
        _ => &[],
    };
    let target = match &comparison.target {
        FieldSide::Decoded(decoded) => &decoded.fields[..],
        _ => &[],
    };
    for field in source {
        let other = comparison
            .signatures_match
            .then(|| target.iter().find(|candidate| candidate.name == field.name))
            .flatten();
        let target_value =
            other.map_or_else(|| "—".to_string(), |item| schema_value_label(&item.value));
        let result = other.map_or("", |item| {
            if matches!(field.value, sesp_service::SchemaValue::FormId(_)) {
                tr!(" (raw file-relative IDs; not resolved)")
            } else if field.value == item.value {
                tr!(" (same decoded value)")
            } else {
                tr!(" (different decoded values)")
            }
        });
        lines.push(tr!(
            "{name} · source: {a} · target: {target_value}{result}",
            name = field.name,
            a = schema_value_label(&field.value),
            target_value = target_value,
            result = result
        ));
    }
    for field in target {
        if !comparison.signatures_match
            || !source.iter().any(|candidate| candidate.name == field.name)
        {
            lines.push(tr!(
                "{name} · source: — · target: {a}",
                name = field.name,
                a = schema_value_label(&field.value)
            ));
        }
    }
    lines
}

fn schema_subrecord_label(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Option<String> {
    match sesp_service::decode_schema_fields(record, subrecord, bytes) {
        Ok(Some(decoded)) => {
            let fields = decoded
                .fields
                .iter()
                .map(|field| {
                    let value = schema_value_label(&field.value);
                    format!("{}: {value}", field.name)
                })
                .collect::<Vec<_>>()
                .join(" · ");
            Some(format!(
                "{fields}{}",
                if decoded.partial {
                    tr!(" (remaining fields not decoded)")
                } else {
                    ""
                }
            ))
        }
        Ok(None) => None,
        Err(error) => Some(tr!(
            "Cannot decode fields: {error}; see raw bytes",
            error = crate::language::reason(&error)
        )),
    }
}

/// Bounded field summary for a visible inspector row. Unknown layouts remain raw.
fn inspector_field_summary(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
    localized: Option<bool>,
) -> String {
    if matches!(
        (&record, &subrecord),
        (b"ARMO", b"MO2S" | b"MO4S") | (b"ARMA", b"MO2S" | b"MO3S" | b"MO4S" | b"MO5S")
    ) {
        return match sesp_service::alternate_textures(bytes) {
            Ok(entries) => {
                let preview = entries
                    .iter()
                    .take(2)
                    .map(|entry| {
                        let name = &entry.name[..entry.name.len().min(48)];
                        format!(
                            "{}{}: {:08X} [{}]",
                            String::from_utf8_lossy(name),
                            if entry.name.len() > name.len() {
                                "…"
                            } else {
                                ""
                            },
                            entry.texture,
                            entry.index
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                tr!(
                    "Alternate textures: {entries}{a}{preview}",
                    entries = entries.len(),
                    a = if entries.is_empty() { "" } else { " · " },
                    preview = preview
                )
            }
            Err(_) => tr!("Invalid alternate textures · see raw bytes").into(),
        };
    }
    if sesp_service::draft::has_keywords(record) && subrecord == *b"KSIZ" && bytes.len() == 4 {
        let count = u32::from_le_bytes(bytes.try_into().expect("checked size"));
        return tr!("Keyword count: {count}", count = count);
    }
    if sesp_service::draft::has_keywords(record) && subrecord == *b"KWDA" {
        return match sesp_service::draft::list_entries(bytes) {
            Ok(list) => tr!("Keywords: {list}", list = list.len()),
            Err(_) => tr!("Unsupported keyword list · see raw bytes").into(),
        };
    }
    if (matches!(&record, b"ARMO" | b"WEAP") && matches!(&subrecord, b"FULL" | b"DESC"))
        || (record == *b"HDPT" && subrecord == *b"FULL")
        || (record == *b"NPC_" && matches!(&subrecord, b"FULL" | b"SHRT"))
    {
        let label = if subrecord == *b"FULL" {
            tr!("Name")
        } else if subrecord == *b"SHRT" {
            tr!("Short Name")
        } else {
            tr!("Description")
        };
        return match localized {
            Some(true) => tr!(
                "Localized {a} · string table not supported",
                a = label.to_lowercase()
            ),
            None => tr!(
                "{label} unavailable · plugin localization unknown",
                label = label
            ),
            // Shown in any language. Typing is still limited to what is known to save right.
            Some(false) => match readable_text(bytes) {
                Some(text) => format!("{label}: {text}"),
                None => tr!("{label} unavailable; see raw bytes", label = label),
            },
        };
    }
    if subrecord == *b"EDID" {
        return match bytes.strip_suffix(&[0]) {
            Some(value)
                if value.len() <= 4096 && value.iter().all(|byte| matches!(byte, b' '..=b'~')) =>
            {
                let preview = &value[..value.len().min(128)];
                tr!(
                    "EditorID: {a}{b}",
                    a = String::from_utf8_lossy(preview),
                    b = if value.len() > preview.len() {
                        " (truncated)"
                    } else {
                        ""
                    }
                )
            }
            _ => tr!("EditorID unavailable; see raw bytes").into(),
        };
    }
    schema_subrecord_label(record, subrecord, bytes)
        .unwrap_or_else(|| tr!("Unknown fields · select to inspect raw bytes").into())
}

fn reference_context_label(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
    plugin: &sesp_service::Plugin,
) -> Option<String> {
    let decoded = sesp_service::decode_schema_fields(record, subrecord, bytes).ok()??;
    let references: Vec<_> = decoded
        .fields
        .iter()
        .filter_map(|field| {
            let sesp_service::SchemaValue::FormId(raw) = field.value else {
                return None;
            };
            let text = match sesp_service::resolve_relative_reference(plugin, raw) {
                sesp_service::RelativeReference::Null => tr!("null reference").to_owned(),
                sesp_service::RelativeReference::Slot { plugin, object_id } => tr!(
                    "master slot: {plugin} · object ID: {object_id} (target not checked)",
                    plugin = plugin,
                    object_id = format!("{:06X}", object_id)
                ),
                sesp_service::RelativeReference::InvalidIndex(index) => {
                    tr!(
                        "invalid master slot: {index}",
                        index = format!("{:02X}", index)
                    )
                }
                sesp_service::RelativeReference::InvalidMasters => {
                    tr!("invalid master list; cannot map slot").to_owned()
                }
            };
            Some(format!("{} — {text}", field.name))
        })
        .collect();
    if references.is_empty() {
        None
    } else {
        Some(references.join(" · "))
    }
}

fn format_hex_row(offset: usize, bytes: &[u8]) -> String {
    let hex = bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("{offset:04X}: {hex}")
}

impl Drop for ProofOfConcept {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListFilter {
    All,
    MarkedActive,
    Selected,
    Unreadable,
}

enum InitialDirectory {
    Saved(PathBuf),
    Suggested(PathBuf),
}

fn initial_directory(
    local_app_data: Option<&std::ffi::OsStr>,
) -> std::io::Result<Option<InitialDirectory>> {
    if let Some(base) = local_app_data
        && let Some(saved) = sesp_service::settings::load_data_directory(Path::new(base))?
    {
        if !saved.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                tr!("saved Data directory is unavailable; choose it again"),
            ));
        }
        return Ok(Some(InitialDirectory::Saved(saved)));
    }
    Ok(registry_game_candidate()?.map(InitialDirectory::Suggested))
}

fn save_preference(base: Option<&std::ffi::OsStr>, data: &Path) -> std::io::Result<()> {
    let base = base.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            tr!("LOCALAPPDATA is unavailable"),
        )
    })?;
    sesp_service::settings::save_data_directory(Path::new(base), data)
}

impl ProofOfConcept {
    fn remember_directory(
        &mut self,
        root: PathBuf,
        base: Option<std::ffi::OsString>,
        cx: &mut Context<Self>,
    ) {
        self.loading = true;
        self.saving = true;
        let task = cx
            .background_executor()
            .spawn(async move { save_preference(base.as_deref(), &root) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.saving = false;
                if let Err(error) = result {
                    this.error = Some(tr!(
                        "Could not remember Data directory: {error}",
                        error = crate::language::reason(&error)
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }
    #[cfg(test)]
    fn inspect_selected(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if self.targets.len() != 1 {
            self.error =
                Some(tr!("Select one plugin, or use Inspect beside a selected plugin.").into());
            return;
        }
        self.inspect_named(self.targets[0].clone(), cx);
    }
    fn inspect_named(&mut self, name: String, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let allowed = sesp_service::selection_states(&self.plugins, &self.targets)
            .ok()
            .is_some_and(|states| {
                self.plugins
                    .iter()
                    .position(|plugin| plugin.name.eq_ignore_ascii_case(&name))
                    .and_then(|index| states.get(index))
                    .is_some_and(|state| {
                        matches!(
                            state,
                            sesp_service::Inclusion::Explicit | sesp_service::Inclusion::Required
                        )
                    })
            });
        if !allowed {
            self.error =
                Some(tr!("Choose a selected plugin or required master to inspect.").into());
            return;
        }
        let Some(root) = self.data_root.clone() else {
            self.error = Some(tr!("Choose a Data directory first.").into());
            return;
        };
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.close_record();
        self.shelve_tree();
        self.view.opened = Some(name.clone());
        // Opened from the record screen, it is read there; the list stays beside it.
        if self.browser != BrowserView::Plugins {
            self.browser = BrowserView::Types;
        }
        self.inspection = Some(tr!("Inspecting {name}…", name = name));
        let task = cx.background_executor().spawn(async move {
            let result = sesp_service::inspect_plugin(&root, &name, &cancelled);
            (name, result)
        });
        cx.spawn(async move |view, cx| {
            let (name, result) = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(match result {
                    Ok(summary) if !this.cancelled.load(Ordering::Relaxed) => {
                        let text = tr!("{name}: {records} records (including TES4), {groups} groups; fields not decoded", name = name, records = summary.records, groups = summary.groups);
                        this.inspected = Some(Arc::new(summary));
                        this.inspected_name = Some(name.clone());
                        this.browser = BrowserView::Types;
                        text
                    }
                    Ok(_) => tr!("Inspection cancelled.").into(),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                        tr!("Inspection cancelled.").into()
                    }
                    Err(error) => {
                        this.drop_tree(&name);
                        tr!("Could not inspect {name}: {error}", name = name, error = crate::language::reason(&error))
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    /// Leave the open record and plugin before another plugin is shown.
    fn close_record(&mut self) {
        self.error = None;
        self.inspected = None;
        self.reference_history = None;
        self.inspected_name = None;
        self.editor_results = None;
        self.plugin_editor_results = None;
        self.plugin_form_results = None;
        self.details = None;
    }
    fn inspect_record(&mut self, type_index: usize, row: usize, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let Some(name) = self.inspected_name.clone() else {
            return;
        };
        let Some(kind) = self
            .inspected
            .as_ref()
            .and_then(|index| index.types.get(type_index))
        else {
            return;
        };
        let Some(location) = kind.records.get(row).cloned() else {
            return;
        };
        let signature = kind.signature;
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.loading = true;
        self.inspection = Some(tr!("Reading record…").into());
        let task = cx.background_executor().spawn(async move {
            let result =
                sesp_service::inspect_record_with_context(&root, &name, signature, &location);
            (location, result)
        });
        cx.spawn(async move |view, cx| {
            let (location, result) = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(if this.cancelled.load(Ordering::Relaxed) {
                    tr!("Record inspection cancelled.").into()
                } else {
                    match result {
                        Ok((details, context)) => {
                            this.record_context = Some(context);
                            this.current_location = Some(location.clone());
                            let id = match &details.editor_id {
                                Some(value) => {
                                    let truncated = value.len() > 256;
                                    let shown = &value[..value.len().min(256)];
                                    let text = match std::str::from_utf8(shown) {
                                        Ok(text) if !text.chars().any(char::is_control) => {
                                            text.to_owned()
                                        }
                                        _ => shown
                                            .iter()
                                            .map(|b| format!("{b:02X}"))
                                            .collect::<Vec<_>>()
                                            .join(" "),
                                    };
                                    tr!("EditorID: {text}{a}", text = text, a = if truncated { tr!(" (truncated)") } else { "" })
                                }
                                None => tr!("no EditorID subrecord").into(),
                            };
                            let source = sesp_service::draft::DraftSource {
                                plugin: this
                                    .record_context
                                    .as_ref()
                                    .expect(tr!("record context set"))
                                    .clone(),
                                signature,
                                location: location.clone(),
                            };
                            let id = if let Some(edit) = this.draft_workspace.get(&source) {
                                match sesp_service::draft::editor_id_snapshot(source, &details) {
                                    Ok(snapshot) if snapshot == edit.snapshot => {
                                        tr!("File {id} · Session EditorID: {value}", id = id, value = edit.value)
                                    }
                                    _ => tr!("File {id} · EditorID draft is stale; discard or refresh it", id = id),
                                }
                            } else {
                                id
                            };
                            let message = tr!("{a} {raw_form_id} — {id} — {subrecords} subrecords", a = signature_label(signature), raw_form_id = format!("{:08X}", location.raw_form_id), id = id, subrecords = details.subrecords.len());
                            this.details = Some(details);
                            this.selected_subrecord = None;
                            this.byte_offset = 0;
                            this.browser = BrowserView::Subrecords(type_index);
                            message
                        }
                        Err(error) => tr!("Could not read record: {error}", error = crate::language::reason(&error)),
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    #[cfg(test)]
    fn follow_selected_reference(&mut self, type_index: usize, cx: &mut Context<Self>) {
        self.follow_listed_reference(type_index, None, cx);
    }
    /// Open the selected field's reference, or the given one of its list entries.
    fn follow_listed_reference(
        &mut self,
        type_index: usize,
        wanted: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let Some(source) = self.record_context.clone() else {
            return;
        };
        let Some(source_location) = self.current_location.clone() else {
            return;
        };
        let Some(kind) = self
            .inspected
            .as_ref()
            .and_then(|index| index.types.get(type_index))
        else {
            return;
        };
        let source_signature = kind.signature;
        let Some(details) = self.details.as_ref() else {
            return;
        };
        let Some(subrecord_index) = self.selected_subrecord else {
            return;
        };
        if self.show_session_values
            && let Some(draft_source) = self.active_draft_source()
            && self
                .draft_workspace
                .view_subrecord(&draft_source, subrecord_index, details)
                .is_ok_and(|view| view.drafted)
        {
            self.inspection = Some(tr!("Reference navigation uses original values. Switch to original values before opening this reference.").into());
            return;
        }
        // A list's row stands on the subrecord before it; follow the entry with the link.
        let part = self.selected_entry_list().filter(|list| {
            details
                .subrecords
                .get(subrecord_index)
                .is_some_and(|sub| sub.signature == list.after)
        });
        let subrecord_index = if let Some(list) = part {
            let stored = (0..details.subrecords.len()).find(|&at| {
                details.subrecords[at].signature == list.entry
                    && details.subrecord_bytes(at)
                        == wanted
                            .map(u32::to_le_bytes)
                            .as_ref()
                            .map(<[u8; 4]>::as_slice)
            });
            let Some(at) = stored else {
                // Added in this session, so the file has no link to follow yet.
                self.inspection = Some(tr!("Reference navigation uses original values. Switch to original values before opening this reference.").into());
                return;
            };
            at
        } else {
            subrecord_index
        };
        let Some(sub) = details.subrecords.get(subrecord_index) else {
            return;
        };
        let Some(bytes) = details.subrecord_bytes(subrecord_index) else {
            return;
        };
        let refs = sesp_service::known_references(source_signature, sub.signature, bytes);
        let raw = match (wanted, refs.as_slice()) {
            (Some(raw), refs) if refs.contains(&raw) => raw,
            (None, [raw]) => *raw,
            _ => return,
        };
        let allowed = match sesp_service::selection_closure(&self.plugins, &self.targets) {
            Ok(indices) => indices
                .into_iter()
                .map(|i| self.plugins[i].name.clone())
                .collect(),
            Err(error) => {
                self.inspection = Some(tr!(
                    "Cannot follow reference: {error}",
                    error = format!("{:?}", error)
                ));
                return;
            }
        };
        let request = sesp_service::ReferenceRequest {
            source,
            source_signature,
            source_location,
            subrecord_index,
            subrecord_signature: sub.signature,
            raw,
            allowed_plugins: allowed,
        };
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Finding reference in originating plugin…").into());
        let task = cx
            .background_executor()
            .spawn(async move { sesp_service::follow_reference(&root, &request, &cancelled) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(if this.cancelled.load(Ordering::Relaxed) {
                    tr!("Reference navigation cancelled.").into()
                } else {
                    match result {
                        Ok(target) => this.enter_record(target, Some(type_index)),
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                            tr!("Reference navigation cancelled.").into()
                        }
                        Err(error) => tr!(
                            "Cannot follow reference: {error}",
                            error = crate::language::reason(&error)
                        ),
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    /// Show a record reached from the open one, remembering where to go back to.
    fn enter_record(
        &mut self,
        target: sesp_service::ReferenceTarget,
        source_type: Option<usize>,
    ) -> String {
        self.reference_history = match (
            source_type,
            self.inspected.clone(),
            self.inspected_name.clone(),
            self.record_context.clone(),
            self.current_location.clone(),
            self.details.take(),
        ) {
            (
                Some(type_index),
                Some(inspected),
                Some(name),
                Some(context),
                Some(location),
                Some(details),
            ) => Some(ReferenceHistory {
                inspected,
                name,
                details,
                context,
                location,
                type_index,
                subrecord: self.selected_subrecord,
                byte_offset: self.byte_offset,
                record_query: self.record_query.clone(),
                editor_query: self.editor_query.clone(),
                editor_results: self.editor_results.take(),
                plugin_editor_results: self.plugin_editor_results.take(),
                plugin_form_results: self.plugin_form_results.take(),
            }),
            _ => None,
        };
        let kind = &target.summary.types[target.type_index];
        let location = kind.records[target.record_index].clone();
        let text = tr!(
            "{name} — {a} {raw_form_id} · {subrecords} subrecords (originating plugin; overrides not resolved)",
            name = target.name,
            a = signature_label(kind.signature),
            raw_form_id = format!("{:08X}", location.raw_form_id),
            subrecords = target.details.subrecords.len()
        );
        self.inspected_name = Some(target.name);
        self.inspected = Some(Arc::new(target.summary));
        self.current_location = Some(location);
        self.details = Some(target.details);
        self.record_context = Some(target.context);
        self.selected_subrecord = None;
        self.byte_offset = 0;
        self.editor_results = None;
        self.plugin_editor_results = None;
        self.plugin_form_results = None;
        self.browser = BrowserView::Subrecords(target.type_index);
        text
    }
    fn return_to_reference_source(&mut self) {
        if self.loading {
            return;
        }
        let Some(previous) = self.reference_history.take() else {
            return;
        };
        self.inspection = Some(tr!(
            "Returned to {name} — {raw_form_id} (snapshot; re-inspect if the file changed)",
            name = previous.name,
            raw_form_id = format!("{:08X}", previous.location.raw_form_id)
        ));
        self.inspected = Some(previous.inspected);
        self.inspected_name = Some(previous.name);
        self.details = Some(previous.details);
        self.record_context = Some(previous.context);
        self.current_location = Some(previous.location);
        self.selected_subrecord = previous.subrecord;
        self.byte_offset = previous.byte_offset;
        self.editor_results = if self.record_query == previous.record_query
            && self.editor_query == previous.editor_query
        {
            previous.editor_results
        } else {
            None
        };
        self.plugin_editor_results = if self.editor_query == previous.editor_query {
            previous.plugin_editor_results
        } else {
            None
        };
        self.plugin_form_results = if self.record_query == previous.record_query {
            previous.plugin_form_results
        } else {
            None
        };
        self.browser = BrowserView::Subrecords(previous.type_index);
    }
    fn invalidate_draft_searches(&mut self) {
        self.editor_results = None;
        self.plugin_editor_results = None;
        self.selection_editor_results = None;
        self.selection_next_cursor = None;
        self.selection_status = None;
        self.override_comparison = None;
        self.override_target = None;
        self.override_compare_hit = None;
        self.selected_comparison_field = None;
        if self.browser == BrowserView::Comparison {
            self.browser = BrowserView::Overrides;
        }
        if let Some(previous) = &mut self.reference_history {
            previous.editor_results = None;
            previous.plugin_editor_results = None;
        }
        match self.browser {
            BrowserView::SearchResults => self.browser = BrowserView::Types,
            BrowserView::SelectionResults => self.browser = BrowserView::Plugins,
            _ => {}
        }
    }
    fn search_editor_ids(&mut self, type_index: usize, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if !self.record_query.trim().is_empty() {
            self.inspection =
                Some(tr!("Clear the raw FormID filter before searching EditorIDs.").into());
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let Some(name) = self.inspected_name.clone() else {
            return;
        };
        let Some(index) = self.inspected.clone() else {
            return;
        };
        if index.types.get(type_index).is_none() {
            return;
        }
        let query = self.editor_query.clone();
        let drafts = self.draft_workspace.editor_drafts_snapshot();
        let revision = drafts.revision;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.editor_results = None;
        self.inspection = Some(tr!("Searching EditorIDs…").into());
        let task = cx.background_executor().spawn(async move {
            let kind = &index.types[type_index];
            let result = sesp_service::search_editor_ids_with_drafts(
                &root,
                &name,
                kind.signature,
                &kind.records,
                &query,
                &cancelled,
                &drafts,
            );
            (query, result)
        });
        cx.spawn(async move |view, cx| {
            let (query, result) = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(if this.cancelled.load(Ordering::Relaxed) {
                    tr!("EditorID search cancelled; no results applied.").into()
                } else if this.draft_workspace.revision() != revision
                    || this.editor_query != query
                    || !this.record_query.trim().is_empty()
                    || this.browser != BrowserView::Records(type_index)
                {
                    tr!("Search inputs changed; no results applied.").into()
                } else {
                    match result {
                        Ok(found) => {
                            let status = tr!("EditorID search: {matches} matches; scanned {scanned}/{total}; skipped {skipped}{a}", matches = found.matches.len(), scanned = found.scanned, total = found.total, skipped = found.skipped, a = if found.limited {
                                    tr!(" — limit reached; results incomplete")
                                } else if found.skipped > 0 {
                                    tr!(" — results incomplete")
                                } else {
                                    ""
                                });
                            this.editor_results = Some((type_index, found));
                            status
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                            tr!("EditorID search cancelled; no results applied.").into()
                        }
                        Err(error) => tr!("Could not search EditorIDs: {error}", error = crate::language::reason(&error)),
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    fn search_all_form_ids(&mut self) {
        if self.loading {
            return;
        }
        let raw = match sesp_service::parse_raw_form_id(&self.record_query) {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                self.inspection = Some(tr!("Enter a raw file-relative FormID to search.").into());
                return;
            }
            Err(error) => {
                self.inspection = Some(error.into());
                return;
            }
        };
        let Some(index) = &self.inspected else {
            return;
        };
        let found = sesp_service::search_plugin_form_id(index, raw);
        self.inspection = Some(tr!(
            "Plugin raw FormID {raw}: {matches} matches; searched {types_searched}/{total_types} types{a}",
            raw = format!("{:08X}", raw),
            matches = found.matches.len(),
            types_searched = found.types_searched,
            total_types = found.total_types,
            a = if found.limited {
                tr!(" — limit reached; results incomplete")
            } else {
                ""
            }
        ));
        self.plugin_form_results = Some(found);
        self.browser = BrowserView::FormResults;
    }
    fn search_all_editor_ids(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let Some(name) = self.inspected_name.clone() else {
            return;
        };
        let Some(index) = self.inspected.clone() else {
            return;
        };
        let query = self.editor_query.clone();
        let drafts = self.draft_workspace.editor_drafts_snapshot();
        let revision = drafts.revision;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.plugin_editor_results = None;
        self.inspection = Some(tr!("Searching all record types…").into());
        let task = cx.background_executor().spawn(async move {
            let result = sesp_service::search_plugin_editor_ids_with_drafts(
                &root, &name, &index, &query, &cancelled, &drafts,
            );
            (query, result)
        });
        cx.spawn(async move |view, cx| {
            let (query, result) = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(if this.cancelled.load(Ordering::Relaxed) {
                    tr!("EditorID search cancelled; no results applied.").into()
                } else if this.draft_workspace.revision() != revision
                    || this.editor_query != query
                    || this.browser != BrowserView::Types
                {
                    tr!("Search inputs changed; no results applied.").into()
                } else {
                    match result {
                        Ok(found) => {
                            let status = tr!("Plugin EditorID search: {matches} matches; scanned {scanned}/{total}; skipped {skipped}{a}", matches = found.matches.len(), scanned = found.scanned, total = found.total, skipped = found.skipped, a = if found.limited {
                                    tr!(" — limit reached; results incomplete")
                                } else if found.skipped > 0 {
                                    tr!(" — results incomplete")
                                } else {
                                    ""
                                });
                            this.plugin_editor_results = Some(found);
                            this.browser = BrowserView::SearchResults;
                            status
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                            tr!("EditorID search cancelled; no results applied.").into()
                        }
                        Err(error) => tr!("Could not search EditorIDs: {error}", error = crate::language::reason(&error)),
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    fn active_draft_source(&self) -> Option<sesp_service::draft::DraftSource> {
        let BrowserView::Subrecords(type_index) = self.browser else {
            return None;
        };
        Some(sesp_service::draft::DraftSource {
            plugin: self.record_context.clone()?,
            signature: self.inspected.as_ref()?.types.get(type_index)?.signature,
            location: self.current_location.clone()?,
        })
    }
    fn draft_source_is_selected(&self, name: &str) -> bool {
        sesp_service::selection_closure(&self.plugins, &self.targets).is_ok_and(|indices| {
            indices
                .into_iter()
                .any(|index| self.plugins[index].name.eq_ignore_ascii_case(name))
        })
    }
    fn prepare_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source)) = (self.data_root.clone(), self.active_draft_source())
        else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection =
                Some(tr!("Select the plugin or its dependent before drafting.").into());
            return;
        }
        let text = self.draft_text.clone();
        let original_source = source.clone();
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing draft preview…").into());
        let task = cx
            .background_executor()
            .spawn(async move { sesp_service::draft::read_editor_id(&root, &source, &cancelled) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft preview cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&original_source)
                    || this.draft_text != text
                    || !this.draft_source_is_selected(&original_source.plugin.name)
                {
                    this.inspection =
                        Some(tr!("Draft inputs changed; prepare the preview again.").into());
                } else {
                    match result.and_then(|snapshot| this.draft_workspace.propose(snapshot, text)) {
                        Ok(proposal) => {
                            this.draft_proposal = Some(proposal);
                            this.inspection = Some(
                                tr!("Review the proposal before applying it to the session.")
                                    .into(),
                            );
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot prepare draft: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                this.finish_preview(cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn apply_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(proposal)) = (self.data_root.clone(), self.draft_proposal.clone())
        else {
            return;
        };
        if self.active_draft_source().as_ref() != Some(&proposal.snapshot.source)
            || !self.draft_source_is_selected(&proposal.snapshot.source.plugin.name)
        {
            self.draft_proposal = None;
            self.numeric_proposal = None;
            self.text_proposal = None;
            self.list_proposal = None;
            self.inspection =
                Some(tr!("Record or selection changed; prepare the preview again.").into());
            return;
        }
        let source = proposal.snapshot.source.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Rechecking the source before applying the draft…").into());
        let task = cx
            .background_executor()
            .spawn(async move { sesp_service::draft::read_editor_id(&root, &source, &cancelled) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft application cancelled.").into());
                } else if this.draft_proposal.as_ref() != Some(&proposal)
                    || this.active_draft_source().as_ref() != Some(&proposal.snapshot.source)
                    || !this.draft_source_is_selected(&proposal.snapshot.source.plugin.name)
                {
                    this.inspection = Some(tr!("Draft inputs changed; no change applied.").into());
                } else {
                    this.inspection = Some(
                        match result.and_then(|fresh| this.draft_workspace.apply(&proposal, &fresh))
                        {
                            Ok(()) => {
                                this.export_plan = None;
                                this.export_destination = None;
                                this.invalidate_draft_searches();
                                tr!("Draft applied to this session only; no plugin file was saved.")
                                    .into()
                            }
                            Err(error) => tr!(
                                "Could not apply draft: {error}",
                                error = crate::language::reason(&error)
                            ),
                        },
                    );
                    this.draft_proposal = None;
                    this.numeric_proposal = None;
                    this.text_proposal = None;
                    this.list_proposal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn preview_numeric_value(
        &mut self,
        field: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.draft_input.clone() {
            input.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        }
        self.draft_text = value;
        self.prepare_numeric_draft(field.into(), cx);
    }

    fn prepare_alternate_draft(
        &mut self,
        entry: usize,
        field: sesp_service::AlternateField,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source), Some(index)) = (
            self.data_root.clone(),
            self.active_draft_source(),
            self.selected_subrecord,
        ) else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection = Some(tr!("Select the source plugin before drafting.").into());
            return;
        }
        let text = self.draft_text.clone();
        let task_text = text.clone();
        let task_source = source.clone();
        self.alternate_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.draft_proposal = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing alternate texture preview…").into());
        let task = cx.background_executor().spawn(async move {
            let snapshot =
                sesp_service::draft::read_alternate(&root, &task_source, index, &cancel)?;
            if matches!(
                field,
                sesp_service::AlternateField::Texture | sesp_service::AlternateField::Add
            ) {
                let text = task_text.trim();
                if text.len() != 8 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        tr!("enter eight hexadecimal digits for the file-relative FormID"),
                    ));
                }
                let raw = u32::from_str_radix(text, 16).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, tr!("invalid FormID"))
                })?;
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    snapshot.subrecord,
                    raw,
                    &cancel,
                )?;
            }
            Ok(snapshot)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Alternate texture preview cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&source)
                    || this.selected_subrecord != Some(index)
                    || this.draft_text != text
                    || !this.draft_source_is_selected(&source.plugin.name)
                {
                    this.inspection = Some(tr!("Draft inputs changed; preview again.").into());
                } else {
                    match result.and_then(|snapshot| {
                        this.draft_workspace
                            .propose_alternate(snapshot, entry, field, &text)
                    }) {
                        Ok(proposal) => {
                            this.alternate_proposal = Some(proposal);
                            this.inspection = Some(
                                tr!("Review the alternate texture proposal before applying it.")
                                    .into(),
                            );
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot prepare alternate texture draft: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                this.finish_preview(cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn apply_alternate_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(proposal)) =
            (self.data_root.clone(), self.alternate_proposal.clone())
        else {
            return;
        };
        let source = proposal.snapshot.source.clone();
        let index = proposal.snapshot.subrecord_index;
        if self.active_draft_source().as_ref() != Some(&source)
            || self.selected_subrecord != Some(index)
            || !self.draft_source_is_selected(&source.plugin.name)
        {
            self.alternate_proposal = None;
            self.inspection = Some(tr!("Record or selection changed; preview again.").into());
            return;
        }
        let task_source = source.clone();
        let task_proposal = proposal.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Rechecking the alternate texture draft…").into());
        let task = cx.background_executor().spawn(async move {
            let fresh = sesp_service::draft::read_alternate(&root, &task_source, index, &cancel)?;
            if matches!(
                task_proposal.field,
                sesp_service::AlternateField::Texture | sesp_service::AlternateField::Add
            ) {
                let raw = u32::from_str_radix(&task_proposal.after, 16).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, tr!("invalid FormID"))
                })?;
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    fresh.subrecord,
                    raw,
                    &cancel,
                )?;
            }
            Ok(fresh)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) { this.inspection = Some(tr!("Draft application cancelled.").into()); }
                else if this.alternate_proposal.as_ref() != Some(&proposal) || this.active_draft_source().as_ref() != Some(&source) || this.selected_subrecord != Some(index) || !this.draft_source_is_selected(&source.plugin.name) { this.inspection = Some(tr!("Draft inputs changed; no change applied.").into()); }
                else {
                    this.inspection = Some(match result.and_then(|fresh| this.draft_workspace.apply_alternate(&proposal, &fresh)) {
                        Ok(()) => { this.export_plan = None; this.export_destination = None; this.alternate_picker_entry = None; this.invalidate_draft_searches(); tr!("Alternate texture draft applied to this session; no file was saved.").into() }
                        Err(error) => tr!("Cannot apply alternate texture draft: {error}", error = crate::language::reason(&error)),
                    });
                    this.alternate_proposal = None;
                }
                cx.notify();
            });
        }).detach();
    }

    fn prepare_creation_draft(
        &mut self,
        entry: usize,
        field: sesp_service::AlternateField,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source), Some(index)) = (
            self.data_root.clone(),
            self.active_draft_source(),
            self.selected_subrecord,
        ) else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection = Some(tr!("Select the source plugin before drafting.").into());
            return;
        }
        let text = self.draft_text.clone();
        let task_text = text.clone();
        let task_source = source.clone();
        self.creation_proposal = None;
        self.alternate_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.draft_proposal = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing new alternate texture preview…").into());
        let task = cx.background_executor().spawn(async move {
            let snapshot =
                sesp_service::draft::read_alternate_insertion(&root, &task_source, index, &cancel)?;
            if matches!(
                field,
                sesp_service::AlternateField::Texture | sesp_service::AlternateField::Add
            ) {
                let text = task_text.trim();
                let raw = u32::from_str_radix(text, 16)
                    .ok()
                    .filter(|_| text.len() == 8 && text.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            tr!("enter eight hexadecimal digits for the file-relative FormID"),
                        )
                    })?;
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    snapshot.signature,
                    raw,
                    &cancel,
                )?;
            }
            Ok(snapshot)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ =
                view.update(cx, |this, cx| {
                    this.loading = false;
                    if this.cancelled.load(Ordering::Relaxed) {
                        this.inspection = Some(tr!("Alternate texture preview cancelled.").into());
                    } else if this.active_draft_source().as_ref() != Some(&source)
                        || this.selected_subrecord != Some(index)
                        || this.draft_text != text
                        || !this.draft_source_is_selected(&source.plugin.name)
                    {
                        this.inspection = Some(tr!("Draft inputs changed; preview again.").into());
                    } else {
                        match result.and_then(|snapshot| {
                            this.draft_workspace
                                .propose_creation(snapshot, entry, field, &text)
                        }) {
                            Ok(proposal) => {
                                this.creation_proposal = Some(proposal);
                                this.inspection = Some(
                                tr!("Review the new alternate texture proposal before applying it.")
                                    .into(),
                            );
                            }
                            Err(error) => {
                                this.inspection = Some(tr!(
                                    "Cannot prepare alternate texture draft: {error}",
                                    error = crate::language::reason(&error)
                                ))
                            }
                        }
                    }
                    this.finish_preview(cx);
                    cx.notify();
                });
        })
        .detach();
    }

    fn apply_creation_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(proposal)) = (self.data_root.clone(), self.creation_proposal.clone())
        else {
            return;
        };
        let source = proposal.snapshot.source.clone();
        let index = proposal.snapshot.model_index;
        if self.active_draft_source().as_ref() != Some(&source)
            || self.selected_subrecord != Some(index)
            || !self.draft_source_is_selected(&source.plugin.name)
        {
            self.creation_proposal = None;
            self.inspection = Some(tr!("Record or selection changed; preview again.").into());
            return;
        }
        let task_source = source.clone();
        let task_proposal = proposal.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Rechecking the alternate texture draft…").into());
        let task = cx.background_executor().spawn(async move {
            let fresh =
                sesp_service::draft::read_alternate_insertion(&root, &task_source, index, &cancel)?;
            if matches!(
                task_proposal.field,
                sesp_service::AlternateField::Texture | sesp_service::AlternateField::Add
            ) {
                let raw = u32::from_str_radix(&task_proposal.after, 16).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, tr!("invalid FormID"))
                })?;
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    fresh.signature,
                    raw,
                    &cancel,
                )?;
            }
            Ok(fresh)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft application cancelled.").into());
                } else if this.creation_proposal.as_ref() != Some(&proposal)
                    || this.active_draft_source().as_ref() != Some(&source)
                    || this.selected_subrecord != Some(index)
                    || !this.draft_source_is_selected(&source.plugin.name)
                {
                    this.inspection = Some(tr!("Draft inputs changed; no change applied.").into());
                } else {
                    let applied = result
                        .and_then(|fresh| this.draft_workspace.apply_creation(&proposal, &fresh));
                    this.inspection = Some(match applied {
                        Ok(()) => {
                            this.export_plan = None;
                            this.export_destination = None;
                            this.alternate_picker_entry = None;
                            this.invalidate_draft_searches();
                            tr!("Alternate texture draft applied to this session; no file was saved.")
                                .into()
                        }
                        Err(error) => tr!("Cannot apply alternate texture draft: {error}", error = crate::language::reason(&error)),
                    });
                    this.creation_proposal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prepare_numeric_draft(&mut self, field: String, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source), Some(index)) = (
            self.data_root.clone(),
            self.active_draft_source(),
            self.selected_subrecord,
        ) else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection =
                Some(tr!("Select the plugin or its dependent before drafting.").into());
            return;
        }
        let text = self.draft_text.clone();
        let original_source = source.clone();
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing numeric draft preview…").into());
        let check_text = text.clone();
        let task = cx.background_executor().spawn(async move {
            let snapshot = sesp_service::draft::read_numeric(&root, &source, index, &cancelled)?;
            if !sesp_service::draft::reference_targets(source.signature, snapshot.subrecord)
                .is_empty()
            {
                let value = check_text.trim();
                if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        tr!("enter eight hexadecimal digits for the file-relative FormID"),
                    ));
                }
                let raw = u32::from_str_radix(value, 16).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, tr!("invalid FormID"))
                })?;
                sesp_service::draft::validate_reference_target(
                    &root,
                    &source,
                    snapshot.subrecord,
                    raw,
                    &cancelled,
                )?;
            }
            Ok(snapshot)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft preview cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&original_source)
                    || this.selected_subrecord != Some(index)
                    || this.draft_text != text
                    || !this.draft_source_is_selected(&original_source.plugin.name)
                {
                    this.inspection =
                        Some(tr!("Draft inputs changed; prepare the preview again.").into());
                } else {
                    match result.and_then(|snapshot| {
                        this.draft_workspace
                            .propose_numeric(snapshot, &field, &text)
                    }) {
                        Ok(proposal) => {
                            this.numeric_proposal = Some(proposal);
                            this.inspection = Some(
                                tr!(
                                    "Review the numeric proposal before applying it to the session."
                                )
                                .into(),
                            );
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot prepare numeric draft: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                this.finish_preview(cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn apply_numeric_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(proposal)) = (self.data_root.clone(), self.numeric_proposal.clone())
        else {
            return;
        };
        if self.active_draft_source().as_ref() != Some(&proposal.snapshot.source)
            || self.selected_subrecord != Some(proposal.snapshot.subrecord_index)
            || !self.draft_source_is_selected(&proposal.snapshot.source.plugin.name)
        {
            self.numeric_proposal = None;
            self.text_proposal = None;
            self.list_proposal = None;
            self.inspection =
                Some(tr!("Record or selection changed; prepare the preview again.").into());
            return;
        }
        let source = proposal.snapshot.source.clone();
        let index = proposal.snapshot.subrecord_index;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Rechecking the source before applying the draft…").into());
        let check_proposal = proposal.clone();
        let task = cx.background_executor().spawn(async move {
            let snapshot = sesp_service::draft::read_numeric(&root, &source, index, &cancelled)?;
            if !sesp_service::draft::reference_targets(source.signature, snapshot.subrecord)
                .is_empty()
            {
                let raw = u32::from_str_radix(&check_proposal.after_display, 16).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, tr!("invalid FormID"))
                })?;
                sesp_service::draft::validate_reference_target(
                    &root,
                    &source,
                    snapshot.subrecord,
                    raw,
                    &cancelled,
                )?;
            }
            Ok(snapshot)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft application cancelled.").into());
                } else if this.numeric_proposal.as_ref() != Some(&proposal)
                    || this.active_draft_source().as_ref() != Some(&proposal.snapshot.source)
                    || this.selected_subrecord != Some(index)
                    || !this.draft_source_is_selected(&proposal.snapshot.source.plugin.name)
                {
                    this.inspection = Some(tr!("Draft inputs changed; no change applied.").into());
                } else {
                    this.inspection = Some(
                        match result
                            .and_then(|fresh| this.draft_workspace.apply_numeric(&proposal, &fresh))
                        {
                            Ok(()) => {
                                this.export_plan = None;
                                this.export_destination = None;
                                this.invalidate_draft_searches();
                                tr!("Numeric draft applied to this session; no plugin file was saved.")
                                    .into()
                            }
                            Err(error) => tr!("Could not apply numeric draft: {error}", error = crate::language::reason(&error)),
                        },
                    );
                    this.numeric_proposal = None;
                    this.text_proposal = None;
                    this.list_proposal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn prepare_text_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source), Some(index)) = (
            self.data_root.clone(),
            self.active_draft_source(),
            self.selected_subrecord,
        ) else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection =
                Some(tr!("Select the plugin or its dependent before drafting.").into());
            return;
        }
        let text = self.text_draft_value.clone();
        let original_source = source.clone();
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing text draft preview…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft::read_text(&root, &source, index, &cancelled)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft preview cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&original_source)
                    || this.selected_subrecord != Some(index)
                    || this.text_draft_value != text
                    || !this.draft_source_is_selected(&original_source.plugin.name)
                {
                    this.inspection =
                        Some(tr!("Draft inputs changed; prepare the preview again.").into());
                } else {
                    match result
                        .and_then(|snapshot| this.draft_workspace.propose_text(snapshot, &text))
                    {
                        Ok(proposal) => {
                            this.text_proposal = Some(proposal);
                            this.inspection = Some(
                                tr!("Review the text proposal before applying it to the session.")
                                    .into(),
                            );
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot prepare text draft: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                this.finish_preview(cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn apply_text_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(proposal)) = (self.data_root.clone(), self.text_proposal.clone())
        else {
            return;
        };
        if self.active_draft_source().as_ref() != Some(&proposal.snapshot.source)
            || self.selected_subrecord != Some(proposal.snapshot.subrecord_index)
            || !self.draft_source_is_selected(&proposal.snapshot.source.plugin.name)
        {
            self.text_proposal = None;
            self.list_proposal = None;
            self.inspection =
                Some(tr!("Record or selection changed; prepare the preview again.").into());
            return;
        }
        let source = proposal.snapshot.source.clone();
        let index = proposal.snapshot.subrecord_index;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Rechecking the source before applying the draft…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft::read_text(&root, &source, index, &cancelled)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft application cancelled.").into());
                } else if this.text_proposal.as_ref() != Some(&proposal)
                    || this.active_draft_source().as_ref() != Some(&proposal.snapshot.source)
                    || this.selected_subrecord != Some(index)
                    || !this.draft_source_is_selected(&proposal.snapshot.source.plugin.name)
                {
                    this.inspection = Some(tr!("Draft inputs changed; no change applied.").into());
                } else {
                    this.inspection = Some(
                        match result
                            .and_then(|fresh| this.draft_workspace.apply_text(&proposal, &fresh))
                        {
                            Ok(()) => {
                                this.export_plan = None;
                                this.export_destination = None;
                                this.invalidate_draft_searches();
                                tr!("Text draft applied to this session; no plugin file was saved.")
                                    .into()
                            }
                            Err(error) => tr!(
                                "Could not apply text draft: {error}",
                                error = crate::language::reason(&error)
                            ),
                        },
                    );
                    this.text_proposal = None;
                    this.list_proposal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn prepare_draft_export(&mut self, name: String, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        if !self.draft_source_is_selected(&name) {
            self.inspection =
                Some(tr!("Select this plugin or a dependent before preparing a copy.").into());
            return;
        }
        let request = match self.draft_workspace.export_request(&name) {
            Ok(request) => request,
            Err(error) => {
                self.inspection = Some(tr!(
                    "Cannot prepare copy: {error}",
                    error = crate::language::reason(&error)
                ));
                return;
            }
        };
        let revision = self.draft_workspace.revision();
        self.export_plan = None;
        self.export_destination = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing and validating plugin copy…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft_export::prepare_export(&root, &request, &cancelled)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) { this.inspection = Some(tr!("Copy preparation cancelled.").into()); }
                else if this.draft_workspace.revision() != revision || !this.draft_source_is_selected(&name) { this.inspection = Some(tr!("Drafts or selection changed; prepare the copy again.").into()); }
                else { match result {
                    Ok(plan) => { this.inspection = Some(tr!("Copy ready: {a} changes in {b} ({c} → {d} bytes). Choose a new destination and confirm.", a = plan.count(), b = plan.name(), c = plan.original_size(), d = plan.output_size())); this.export_plan = Some(Arc::new(plan)); }
                    Err(error) => this.inspection = Some(tr!("Cannot prepare copy: {error}", error = crate::language::reason(&error))),
                }}
                cx.notify();
            });
        }).detach();
    }
    fn choose_draft_export_destination(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(plan) = self.export_plan.clone() else {
            return;
        };
        if self.draft_workspace.revision() != plan.revision()
            || !self.draft_source_is_selected(plan.source_name())
        {
            self.inspection =
                Some(tr!("Drafts or selection changed; prepare the copy again.").into());
            self.export_plan = None;
            return;
        }
        let directory = env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| self.data_root.clone())
            .unwrap_or_default();
        let prompt = cx.prompt_for_new_path(&directory, Some(plan.name()));
        self.loading = true;
        self.cancelled = Arc::new(AtomicBool::new(false));
        cx.spawn(async move |view, cx| {
            let result = prompt.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) { this.inspection = Some(tr!("Destination selection cancelled.").into()); }
                else if this.draft_workspace.revision() != plan.revision() || !this.draft_source_is_selected(plan.source_name()) { this.inspection = Some(tr!("Drafts or selection changed; prepare the copy again.").into()); this.export_plan = None; }
                else { match result {
                    Ok(Ok(Some(path))) => { this.export_destination = Some(path.clone()); this.inspection = Some(tr!("Review destination: {a}. Confirm to write a new copy; existing files are never overwritten.", a = path.display())); }
                    Ok(Ok(None)) => this.inspection = Some(tr!("Destination selection cancelled.").into()),
                    Ok(Err(error)) => this.inspection = Some(tr!("Could not choose destination: {error}", error = crate::language::reason(&error))),
                    Err(error) => this.inspection = Some(tr!("Destination picker closed unexpectedly: {error}", error = crate::language::reason(error))),
                }}
                cx.notify();
            });
        }).detach();
    }
    fn write_draft_export(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(plan), Some(destination)) = (
            self.data_root.clone(),
            self.export_plan.clone(),
            self.export_destination.clone(),
        ) else {
            return;
        };
        if self.draft_workspace.revision() != plan.revision()
            || !self.draft_source_is_selected(plan.source_name())
        {
            self.inspection =
                Some(tr!("Drafts or selection changed; prepare the copy again.").into());
            self.export_plan = None;
            self.export_destination = None;
            return;
        }
        let revision = self.draft_workspace.revision();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Writing the approved new copy…").into());
        let shown = destination.clone();
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft_export::write_copy(&root, &plan, revision, &destination, &cancelled)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(match result {
                    Ok(()) => {
                        this.export_plan = None;
                        this.export_destination = None;
                        tr!(
                            "New plugin copy written: {a}. Session drafts remain until discarded.",
                            a = shown.display()
                        )
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                        tr!("Copy export cancelled; no copy published.").into()
                    }
                    Err(error) => tr!(
                        "Could not write copy: {error}",
                        error = crate::language::reason(&error)
                    ),
                });
                cx.notify();
            });
        })
        .detach();
    }
    fn open_draft(&mut self, edit: sesp_service::draft::SessionEdit, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        if !self.draft_source_is_selected(&edit.source().plugin.name) {
            self.inspection =
                Some(tr!("Select the draft's plugin or a dependent to inspect it.").into());
            return;
        }
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Opening draft record…").into());
        let source = edit.source().clone();
        let selected_subrecord = match &edit {
            sesp_service::draft::SessionEdit::Numeric(edit) => Some(edit.snapshot.subrecord_index),
            sesp_service::draft::SessionEdit::Text(edit) => Some(edit.snapshot.subrecord_index),
            sesp_service::draft::SessionEdit::Alternate(edit) => {
                Some(edit.snapshot.subrecord_index)
            }
            sesp_service::draft::SessionEdit::CreateAlternate(edit) => {
                Some(edit.snapshot.model_index)
            }
            sesp_service::draft::SessionEdit::List(edit) => Some(edit.snapshot.list_index),
            sesp_service::draft::SessionEdit::Items(edit) => Some(edit.snapshot.first),
            _ => None,
        };
        // Such a list hangs off the subrecord before it, so the row has to be named too.
        let list_row = match &edit {
            sesp_service::draft::SessionEdit::List(edit) => {
                sesp_service::draft::entry_list(edit.snapshot.source.signature)
                    .map(|list| format!("group:{}#1", list.title))
            }
            sesp_service::draft::SessionEdit::Add(edit) => {
                Some(format!("add:{}", signature_label(edit.snapshot.subrecord)))
            }
            sesp_service::draft::SessionEdit::Run(edit) => Some(format!(
                "group:run:{}",
                signature_label(edit.snapshot.kind.entry())
            )),
            _ => None,
        };
        let added = matches!(
            edit,
            sesp_service::draft::SessionEdit::Add(_) | sesp_service::draft::SessionEdit::Run(_)
        );
        let task = cx.background_executor().spawn(async move {
            match &edit {
                sesp_service::draft::SessionEdit::EditorId(edit) => {
                    sesp_service::draft::open_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::Numeric(edit) => {
                    sesp_service::draft::open_numeric_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::Text(edit) => {
                    sesp_service::draft::open_text_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::Alternate(edit) => {
                    sesp_service::draft::open_alternate_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::CreateAlternate(edit) => {
                    sesp_service::draft::open_alternate_creation_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::List(edit) => {
                    sesp_service::draft::open_list_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::Items(edit) => {
                    sesp_service::draft::open_items_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::Add(edit) => {
                    sesp_service::draft::open_add_draft(&root, edit, &cancelled)
                }
                sesp_service::draft::SessionEdit::Run(edit) => {
                    sesp_service::draft::open_run_draft(&root, edit, &cancelled)
                }
            }
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Opening draft cancelled.").into());
                } else if !this.draft_source_is_selected(&source.plugin.name) {
                    this.inspection =
                        Some(tr!("Selection changed; draft remains in the session.").into());
                } else {
                    match result {
                        Ok(target) => {
                            this.current_location = Some(
                                target.summary.types[target.type_index].records
                                    [target.record_index]
                                    .clone(),
                            );
                            this.inspection = Some(tr!(
                                "{name} — {a} (draft applies in this session)",
                                name = target.name,
                                a = signature_label(
                                    target.summary.types[target.type_index].signature
                                )
                            ));
                            this.inspected_name = Some(target.name);
                            this.inspected = Some(Arc::new(target.summary));
                            this.details = Some(target.details);
                            this.record_context = Some(target.context);
                            this.selected_subrecord = selected_subrecord;
                            // An added field has no row of its own to select.
                            if added {
                                this.selected_subrecord = Some(0);
                            }
                            this.view.selected_node = list_row;
                            this.byte_offset = 0;
                            this.editor_results = None;
                            this.plugin_editor_results = None;
                            this.plugin_form_results = None;
                            this.reference_history = None;
                            this.draft_proposal = None;
                            this.numeric_proposal = None;
                            this.text_proposal = None;
                            this.list_proposal = None;
                            this.browser = BrowserView::Subrecords(target.type_index);
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot open draft: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn find_record_overrides(&mut self, type_index: usize, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source), Some(location), Some(kind)) = (
            self.data_root.clone(),
            self.record_context.clone(),
            self.current_location.clone(),
            self.inspected
                .as_ref()
                .and_then(|index| index.types.get(type_index)),
        ) else {
            return;
        };
        let allowed_plugins = match sesp_service::selection_closure(&self.plugins, &self.targets) {
            Ok(indices) => indices
                .into_iter()
                .map(|index| self.plugins[index].name.clone())
                .collect(),
            Err(error) => {
                self.inspection = Some(tr!(
                    "Cannot find overrides: {error}",
                    error = format!("{:?}", error)
                ));
                return;
            }
        };
        let request = sesp_service::OverrideRequest {
            source,
            signature: kind.signature,
            location,
            allowed_plugins,
        };
        let work = request.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Finding records with the same origin…").into());
        let task = cx
            .background_executor()
            .spawn(async move { sesp_service::find_overrides(&root, &work, &cancelled) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Override search cancelled.").into());
                } else {
                    match result {
                        Ok(found) => {
                            let failed = found
                                .failures
                                .iter()
                                .map(|(name, error)| format!("{name}: {error}"))
                                .collect::<Vec<_>>()
                                .join("; ");
                            this.inspection = Some(tr!("Origin {origin}:{object_id}; {matches} records; searched {searched}/{total} plugins{a}{b}", origin = found.origin, object_id = format!("{:06X}", found.object_id), matches = found.matches.len(), searched = found.searched, total = found.total, a = if found.limited || !found.failures.is_empty() {
                                    tr!(" — results incomplete")
                                } else {
                                    ""
                                }, b = if failed.is_empty() {
                                    String::new()
                                } else {
                                    tr!("; failed: {failed}", failed = failed)
                                }));
                            this.override_status = this.inspection.clone();
                            this.override_request = Some(request);
                            this.override_results = Some(found);
                            this.override_comparison = None;
                            this.override_target = None;
                            this.override_compare_hit = None;
                            this.browser = BrowserView::Overrides;
                        }
                        Err(error) => {
                            this.inspection = Some(tr!("Cannot find overrides: {error}", error = crate::language::reason(&error)))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn compare_override(&mut self, hit: sesp_service::OverrideMatch, cx: &mut Context<Self>) {
        self.compare_override_mode(hit, true, cx);
    }
    fn compare_override_mode(
        &mut self,
        hit: sesp_service::OverrideMatch,
        include_drafts: bool,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let (Some(root), Some(request)) = (self.data_root.clone(), self.override_request.clone())
        else {
            return;
        };
        let snapshot = if include_drafts {
            self.draft_workspace.snapshot()
        } else {
            sesp_service::draft::DraftSnapshot::default()
        };
        let revision = self.draft_workspace.revision();
        let selected_hit = hit.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Comparing record bytes…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::open_override_comparison_with_drafts(
                &root, &request, &hit, &cancelled, &snapshot,
            )
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Comparison cancelled.").into());
                } else if this.draft_workspace.revision() != revision {
                    this.inspection = Some(tr!("Drafts changed; compare again.").into());
                } else {
                    match result {
                        Ok((target, comparison)) => {
                            this.inspection = Some(tr!(
                                "Comparing with {name} — {a} {raw_form_id}{b}",
                                name = target.name,
                                a = signature_label(
                                    target.summary.types[target.type_index].signature
                                ),
                                raw_form_id = format!(
                                    "{:08X}",
                                    target.summary.types[target.type_index].records
                                        [target.record_index]
                                        .raw_form_id
                                ),
                                b = if comparison.limited {
                                    tr!(" — comparison truncated")
                                } else {
                                    ""
                                }
                            ));
                            this.override_compare_hit = Some(selected_hit);
                            this.comparison_uses_drafts = include_drafts;
                            this.selected_comparison_field = None;
                            this.override_target = Some(target);
                            this.override_comparison = Some(comparison);
                            this.browser = BrowserView::Comparison;
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot compare record: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn back_to_override_source(&mut self) {
        if self.loading {
            return;
        }
        let Some(request) = &self.override_request else {
            return;
        };
        let current_is_source = self.record_context.as_ref() == Some(&request.source)
            && self.current_location.as_ref() == Some(&request.location);
        if current_is_source {
            if let Some(type_index) = self.inspected.as_ref().and_then(|index| {
                index
                    .types
                    .iter()
                    .position(|kind| kind.signature == request.signature)
            }) {
                self.browser = BrowserView::Subrecords(type_index);
            }
        } else if self.reference_history.as_ref().is_some_and(|previous| {
            previous.context == request.source && previous.location == request.location
        }) {
            self.return_to_reference_source();
        }
    }

    fn inspect_compared_override(&mut self) {
        if self.loading {
            return;
        }
        let Some(target) = self.override_target.take() else {
            return;
        };
        let BrowserView::Comparison = self.browser else {
            self.override_target = Some(target);
            return;
        };
        let is_source = self.override_request.as_ref().is_some_and(|request| {
            self.record_context.as_ref() == Some(&request.source)
                && self.current_location.as_ref() == Some(&request.location)
        });
        if is_source {
            let source_type = self.inspected.as_ref().and_then(|index| {
                self.override_request.as_ref().and_then(|request| {
                    index
                        .types
                        .iter()
                        .position(|kind| kind.signature == request.signature)
                })
            });
            self.reference_history = match (
                source_type,
                self.inspected.clone(),
                self.inspected_name.clone(),
                self.record_context.clone(),
                self.current_location.clone(),
                self.details.take(),
            ) {
                (
                    Some(type_index),
                    Some(inspected),
                    Some(name),
                    Some(context),
                    Some(location),
                    Some(details),
                ) => Some(ReferenceHistory {
                    inspected,
                    name,
                    details,
                    context,
                    location,
                    type_index,
                    subrecord: self.selected_subrecord,
                    byte_offset: self.byte_offset,
                    record_query: self.record_query.clone(),
                    editor_query: self.editor_query.clone(),
                    editor_results: self.editor_results.take(),
                    plugin_editor_results: self.plugin_editor_results.take(),
                    plugin_form_results: self.plugin_form_results.take(),
                }),
                _ => None,
            };
        }
        let location = target.summary.types[target.type_index].records[target.record_index].clone();
        self.inspection = Some(format!(
            "{} — {} {:08X}",
            target.name,
            signature_label(target.summary.types[target.type_index].signature),
            location.raw_form_id
        ));
        self.inspected_name = Some(target.name);
        self.inspected = Some(Arc::new(target.summary));
        self.current_location = Some(location);
        self.details = Some(target.details);
        self.record_context = Some(target.context);
        self.selected_subrecord = None;
        self.byte_offset = 0;
        self.editor_results = None;
        self.plugin_editor_results = None;
        self.plugin_form_results = None;
        self.browser = BrowserView::Subrecords(target.type_index);
    }
    fn selection_search_names(&self) -> Result<Vec<String>, String> {
        let closure = sesp_service::selection_closure(&self.plugins, &self.targets)
            .map_err(|error| tr!("Selection blocked: {error}", error = format!("{:?}", error)))?;
        let mut names = Vec::new();
        for target in &self.targets {
            if let Some(plugin) = self
                .plugins
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(target))
                && !names
                    .iter()
                    .any(|name: &String| name.eq_ignore_ascii_case(&plugin.name))
            {
                names.push(plugin.name.clone());
            }
        }
        for index in closure {
            let name = &self.plugins[index].name;
            if !names
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(name))
            {
                names.push(name.clone());
            }
        }
        Ok(names)
    }

    fn search_selected_editor_ids(&mut self, cx: &mut Context<Self>) {
        self.search_selected_editor_batch(None, cx);
    }

    fn search_selected_editor_batch(
        &mut self,
        cursor: Option<sesp_service::SelectedSearchCursor>,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let names = match self.selection_search_names() {
            Ok(names) => names,
            Err(error) => {
                self.inspection = Some(error);
                return;
            }
        };
        if cursor.is_some()
            && (self.browser != BrowserView::SelectionResults
                || self.selection_next_cursor != cursor)
        {
            return;
        }
        let offset = cursor.as_ref().map_or(0, |cursor| cursor.plugin_index);
        let total = names.len();
        let source_browser = self.browser;
        let query = self.editor_query.clone();
        let drafts = self.draft_workspace.editor_drafts_snapshot();
        let revision = drafts.revision;
        let targets = self.targets.clone();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Searching selected plugins and required masters…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::search_selected_editor_ids_page_with_drafts(
                &root, &names, &query, &cancelled, cursor, &drafts,
            )
            .map(|result| (query, result))
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Search cancelled; no results applied.").into());
                } else if this.draft_workspace.revision() != revision || this.targets != targets || this.browser != source_browser {
                    this.inspection = Some(tr!("Selection changed; no results applied.").into());
                } else {
                    match result {
                        Ok((query, found)) if this.editor_query == query => {
                            let failures = found
                                .failed_plugins
                                .iter()
                                .map(|(name, error)| format!("{name}: {error}"))
                                .collect::<Vec<_>>()
                                .join("; ");
                            let processed = found.plugins_searched + found.failed_plugins.len();
                            let end = offset + processed;
                            this.selection_next_cursor = found.next.clone();
                            this.inspection = Some(tr!("Batch plugins {a}–{end} of {total}: {matches} matches; searched {plugins_searched} plugins, {records_scanned} records; skipped {skipped_records}{b}{c}{d}{e}", a = offset + 1, end = end, total = total, matches = found.matches.len(), plugins_searched = found.plugins_searched, records_scanned = found.records_scanned, skipped_records = found.skipped_records, b = if found.limited
                                    || found.skipped_records > 0
                                    || !found.failed_plugins.is_empty()
                                {
                                    tr!(" — results incomplete")
                                } else {
                                    ""
                                }, c = if failures.is_empty() {
                                    String::new()
                                } else {
                                    tr!("; failed: {failures}", failures = failures)
                                }, d = if offset > 0 { tr!("; previous batches may have been incomplete") } else { "" }, e = found.partial_plugin.as_ref().map_or_else(String::new, |name| tr!("; next batch continues within {name}", name = name))));
                            this.selection_status = this.inspection.clone();
                            this.selection_editor_results = Some(found);
                            this.browser = BrowserView::SelectionResults;
                        }
                        Ok(_) => {
                            this.inspection =
                                Some(tr!("Search inputs changed; no results applied.").into())
                        }
                        Err(error) => {
                            this.inspection = Some(tr!("Could not search EditorIDs: {error}", error = crate::language::reason(&error)))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_selection_editor_match(
        &mut self,
        hit: sesp_service::SelectedEditorMatch,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let names = match self.selection_search_names() {
            Ok(names) => names,
            Err(error) => {
                self.inspection = Some(error);
                return;
            }
        };
        let drafts = self.draft_workspace.editor_drafts_snapshot();
        let revision = drafts.revision;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Opening search result…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::open_selected_editor_match_with_drafts(
                &root, &hit, &names, &cancelled, &drafts,
            )
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Opening result cancelled.").into());
                } else if this.draft_workspace.revision() != revision {
                    this.inspection = Some(tr!("Drafts changed; search again.").into());
                } else {
                    match result {
                        Ok(target) => {
                            this.current_location = Some(
                                target.summary.types[target.type_index].records
                                    [target.record_index]
                                    .clone(),
                            );
                            this.inspection = Some(format!(
                                "{} — {}",
                                target.name,
                                signature_label(target.summary.types[target.type_index].signature)
                            ));
                            this.inspected_name = Some(target.name);
                            this.inspected = Some(Arc::new(target.summary));
                            this.details = Some(target.details);
                            this.record_context = Some(target.context);
                            this.selected_subrecord = None;
                            this.byte_offset = 0;
                            this.editor_results = None;
                            this.plugin_editor_results = None;
                            this.plugin_form_results = None;
                            this.reference_history = None;
                            this.browser = BrowserView::Subrecords(target.type_index);
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Could not open search result: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn scan_chosen_directory(
        &mut self,
        path: PathBuf,
        local_app_data: Option<std::ffi::OsString>,
        cx: &mut Context<Self>,
    ) {
        if !self.draft_workspace.is_empty()
            || self.draft_workspace.can_undo()
            || self.draft_workspace.can_redo()
        {
            self.error = Some(
                tr!("Discard the session draft history before changing Data directories.").into(),
            );
            self.inspection = self.error.clone();
            cx.notify();
            return;
        }
        if let Some(name) = self.unsaved_names().first() {
            self.error = Some(tr!(
                "{name} is not saved yet. Save or remove it before changing Data directories.",
                name = name
            ));
            self.inspection = self.error.clone();
            cx.notify();
            return;
        }
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.candidate = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.loading = true;
        self.lines = vec![tr!("Scanning plugin headers…").into()];
        self.plugins.clear();
        self.targets.clear();
        self.override_request = None;
        self.override_results = None;
        self.override_comparison = None;
        self.override_target = None;
        self.selection_editor_results = None;
        self.data_root = None;
        self.inspection = None;
        self.inspected = None;
        self.reference_history = None;
        self.details = None;
        self.browser = BrowserView::Plugins;
        self.unavailable = 0;
        self.error = None;
        self.start_discovery(Some(path.into_os_string()), None, local_app_data, true, cx);
        cx.notify();
    }

    fn choose_directory(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("Choose the Skyrim Data directory used by your MO2 profile").into()),
        });
        cx.spawn(async move |view, cx| {
            let result = prompt.await;
            let _ = view.update(cx, |this, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        let base = this.view.local_app_data.clone();
                        this.scan_chosen_directory(path, base, cx);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    this.error = Some(tr!(
                        "Could not open directory picker: {error}",
                        error = crate::language::reason(&error)
                    ));
                    cx.notify();
                }
                Err(error) => {
                    this.error = Some(tr!(
                        "Directory picker closed unexpectedly: {error}",
                        error = crate::language::reason(error)
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn start_registry_discovery(
        &mut self,
        lookup: impl FnOnce() -> std::io::Result<Option<InitialDirectory>> + Send + 'static,
        local_app_data: Option<std::ffi::OsString>,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_executor().spawn(async move { lookup() });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.lines = vec![tr!("Game discovery cancelled.").into()];
                } else {
                    match result {
                        Ok(Some(InitialDirectory::Saved(path))) => {
                            this.loading = true;
                            this.lines = vec![tr!("Restoring saved Data directory…").into()];
                            this.start_discovery(Some(path.into_os_string()), None, local_app_data, false, cx);
                        }
                        Ok(Some(InitialDirectory::Suggested(path))) => {
                            this.candidate = Some(path);
                            this.lines = vec![tr!("Confirm the detected directory matches the MO2 profile before scanning.").into()];
                        }
                        Ok(None) => this.lines = vec![tr!("No game directory found. Pass a Data directory as the first argument.").into()],
                        Err(error) => this.lines = vec![tr!("Could not discover game directory: {error}. Pass a Data path explicitly.", error = crate::language::reason(&error))],
                    }
                }
                cx.notify();
            });
        }).detach();
    }
    fn start_discovery(
        &mut self,
        data_path: Option<std::ffi::OsString>,
        profile_path: Option<std::ffi::OsString>,
        local_app_data: Option<std::ffi::OsString>,
        remember: bool,
        cx: &mut Context<Self>,
    ) {
        let root = data_path.as_ref().map(PathBuf::from);
        let settings_base = local_app_data.clone();
        let cancelled = Arc::clone(&self.cancelled);
        let task = cx
            .background_executor()
            .spawn(async move { discover(data_path, profile_path, local_app_data, &cancelled) });
        cx.spawn(async move |view, cx| {
            let (lines, plugins, unavailable, scanned) = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.cancelled.load(Ordering::Relaxed) {
                    this.lines = vec![tr!("Plugin discovery cancelled.").into()];
                    this.plugins.clear();
                    this.unavailable = 0;
                } else {
                    this.lines = lines;
                    this.plugins = plugins;
                    this.unavailable = unavailable;
                    this.data_root = root.clone().filter(|_| scanned);
                }
                this.loading = false;
                this.error = None;
                if remember && scanned && !this.cancelled.load(Ordering::Relaxed) {
                    if this.plugins.is_empty() {
                        this.error = Some(
                            tr!("Data directory was not saved because no readable plugins were found.")
                                .into(),
                        );
                    } else if let Some(path) = root {
                        this.remember_directory(path, settings_base, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn with_search(mut self, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search plugin filenames")));
        let subscription =
            cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    cx.notify();
                }
            });
        self.search = Some(search);
        self._search_subscription = Some(subscription);
        let record_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr!("Raw file-relative FormID (hex)"))
        });
        let record_subscription = cx.subscribe_in(
            &record_search,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.record_query = state.read(cx).value().to_string();
                    this.editor_results = None;
                    this.plugin_form_results = None;
                    cx.notify();
                }
            },
        );
        self.record_search = Some(record_search);
        self._record_search_subscription = Some(record_subscription);
        let editor_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Type here to search")));
        let editor_subscription = cx.subscribe_in(
            &editor_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.editor_query = state.read(cx).value().to_string();
                    this.editor_results = None;
                    this.plugin_editor_results = None;
                    this.selection_editor_results = None;
                    cx.notify();
                }
            },
        );
        self.editor_input = Some(editor_input);
        self._editor_subscription = Some(editor_subscription);
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr!("Filter by EditorID, name or FormID"))
        });
        // The key must not stay behind when the app ends without dropping its windows.
        self.view.quit_subscription = Some(cx.on_app_quit(|this, _| {
            this.view.ai = None;
            async {}
        }));
        let picker_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr!("Filter by EditorID, name or FormID"))
        });
        let typed = cx.subscribe_in(&picker_input, window, |this, state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.view.picker_query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        let shown = cx.entity();
        let opened = cx.observe_in(&shown, window, |this, _, window, cx| {
            this.watch_picker(window, cx);
        });
        self.view.picker_input = Some(picker_input);
        self.view.picker_subscriptions = vec![typed, opened];
        self.view.referrer_watch = Some(cx.observe_self(|this, cx| this.watch_referrers(cx)));
        self.view.keys_subscription = Some(
            cx.observe_keystrokes(|this, event, window, cx| this.key_pressed(event, window, cx)),
        );
        self.view.filter_subscription = Some(cx.subscribe_in(
            &filter_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.view.filter = state.read(cx).value().to_string();
                    this.load_shown_labels(cx);
                    cx.notify();
                }
            },
        ));
        self.view.filter_input = Some(filter_input);
        self.build_field_filter(window, cx);
        let draft_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr!("New draft value")));
        let draft_subscription = cx.subscribe_in(
            &draft_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft_text = state.read(cx).value().to_string();
                    this.draft_proposal = None;
                    this.numeric_proposal = None;
                    this.text_proposal = None;
                    this.list_proposal = None;
                    this.view.edit_error = None;
                    cx.notify();
                }
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_value(cx);
                    cx.notify();
                }
            },
        );
        self.draft_input = Some(draft_input);
        self._draft_subscription = Some(draft_subscription);
        let text_draft_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr!("New text (up to 255 bytes)")));
        let long_text_input = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(2, 4)
                .placeholder(tr!("New text (up to 255 bytes)"))
        });
        let text_changed = |this: &mut Self,
                            state: &Entity<InputState>,
                            event: &InputEvent,
                            cx: &mut Context<Self>,
                            long: bool| {
            // Only the box on screen speaks for the selected field.
            if (this.selected_signature() == Some(*b"DESC")) != long {
                return;
            }
            if matches!(event, InputEvent::Change) {
                this.text_draft_value = state.read(cx).value().to_string();
                this.draft_proposal = None;
                this.numeric_proposal = None;
                this.text_proposal = None;
                this.list_proposal = None;
                this.view.edit_error = None;
                cx.notify();
            }
            if !long && matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_text(cx);
                cx.notify();
            }
        };
        let text_draft_subscription = cx.subscribe_in(
            &text_draft_input,
            window,
            move |this, state, event: &InputEvent, _, cx| {
                text_changed(this, state, event, cx, false)
            },
        );
        self.view.long_text_subscription = Some(cx.subscribe_in(
            &long_text_input,
            window,
            move |this, state, event: &InputEvent, _, cx| {
                text_changed(this, state, event, cx, true)
            },
        ));
        self.view.long_text_input = Some(long_text_input);
        for slot in 0..views::VALUE_INPUTS {
            let input = cx.new(|cx| InputState::new(window, cx));
            self.view.value_subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) && this.view.edit_error.is_some() {
                        this.view.edit_error = None;
                        cx.notify();
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit_box(slot, cx);
                        cx.notify();
                    }
                },
            ));
            self.view.value_inputs.push(input);
        }
        self.text_draft_input = Some(text_draft_input);
        self.view.fields_focus = Some(cx.focus_handle());
        self.view.picks.focus = Some(cx.focus_handle());
        // Files may have been added while another program was in front.
        self.view.activation_subscription =
            Some(cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.view.path_checks.asked = None;
                    this.view.asset_status = None;
                    cx.notify();
                }
            }));
        self._text_draft_subscription = Some(text_draft_subscription);
        self
    }
    fn visible_rows(&self) -> Vec<usize> {
        let names: HashSet<&str> = self
            .plugins
            .iter()
            .map(|plugin| plugin.name.as_str())
            .collect();
        let query = self.query.trim().to_lowercase();
        // What would be loaded: ticked plugins and the masters they require.
        let selected: HashSet<&str> = if matches!(self.filter, ListFilter::Selected) {
            sesp_service::selection_closure(&self.plugins, &self.targets)
                .unwrap_or_default()
                .into_iter()
                .map(|index| self.plugins[index].name.as_str())
                .collect()
        } else {
            HashSet::new()
        };
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| {
                if index < 3 {
                    return Some(index);
                }
                let name = line.split_once(": ").map(|(name, _)| name);
                if !query.is_empty()
                    && !name.is_some_and(|name| name.to_lowercase().contains(&query))
                {
                    return None;
                }
                let readable = name.is_some_and(|name| names.contains(name));
                match self.filter {
                    ListFilter::All => Some(index),
                    ListFilter::MarkedActive
                        if line.ends_with("[marked active in plugins.txt]") =>
                    {
                        Some(index)
                    }
                    ListFilter::Selected if name.is_some_and(|name| selected.contains(name)) => {
                        Some(index)
                    }
                    ListFilter::Unreadable if !readable => Some(index),
                    _ => None,
                }
            })
            .collect()
    }
    /// A click ticks or unticks a plugin; a double click ticks and opens it.
    fn click_plugin(&mut self, name: &str, clicks: usize, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if clicks < 2 {
            self.view.last_clicked = Some(name.to_owned());
            self.toggle(name);
            return;
        }
        // The first click may have moved rows, so open the plugin it was on.
        let Some(name) = self.view.last_clicked.take() else {
            return;
        };
        if !self
            .targets
            .iter()
            .any(|target| target.eq_ignore_ascii_case(&name))
        {
            self.toggle(&name);
        }
        if self
            .targets
            .iter()
            .any(|target| target.eq_ignore_ascii_case(&name))
        {
            self.open_plugin(name, cx);
        }
    }
    fn select_all(&mut self) {
        if self.loading {
            self.error = Some(tr!("Wait for plugin discovery to finish").into());
            return;
        }
        if self.unavailable > 0 {
            self.error = Some(tr!(
                "Selection blocked: {unavailable} plugin headers could not be read",
                unavailable = self.unavailable
            ));
            return;
        }
        let targets: Vec<_> = self
            .plugins
            .iter()
            .map(|plugin| plugin.name.clone())
            .collect();
        match sesp_service::selection_closure(&self.plugins, &targets) {
            Ok(_) => {
                self.targets = targets;
                self.override_request = None;
                self.override_results = None;
                self.override_comparison = None;
                self.override_target = None;
                self.selection_editor_results = None;
                self.error = None;
                self.inspection = None;
                self.inspected = None;
                self.reference_history = None;
                self.browser = BrowserView::Plugins;
            }
            Err(error) => {
                self.error = Some(tr!(
                    "Selection blocked: {error}",
                    error = format!("{:?}", error)
                ))
            }
        }
    }

    fn select_none(&mut self) {
        if self.loading {
            self.error = Some(tr!("Wait for the current operation to finish").into());
            return;
        }
        self.targets.clear();
        self.override_request = None;
        self.override_results = None;
        self.override_comparison = None;
        self.override_target = None;
        self.selection_editor_results = None;
        self.error = None;
        self.inspection = None;
        self.inspected = None;
        self.reference_history = None;
        self.details = None;
        self.browser = BrowserView::Plugins;
    }
    fn toggle(&mut self, name: &str) {
        if self.loading {
            return;
        }
        let selected = !self
            .targets
            .iter()
            .any(|target| target.eq_ignore_ascii_case(name));
        match sesp_service::propose_target_change(&self.plugins, &self.targets, name, selected) {
            Ok(targets) => {
                self.targets = targets;
                self.override_request = None;
                self.override_results = None;
                self.override_comparison = None;
                self.override_target = None;
                self.selection_editor_results = None;
                self.error = None;
                self.inspection = None;
                self.inspected = None;
                self.reference_history = None;
                self.browser = BrowserView::Plugins;
            }
            Err(error) => {
                self.error = Some(tr!(
                    "Selection blocked: {error}",
                    error = format!("{:?}", error)
                ))
            }
        }
    }
}

fn discover(
    data_path: Option<std::ffi::OsString>,
    profile_path: Option<std::ffi::OsString>,
    local_app_data: Option<std::ffi::OsString>,
    cancelled: &AtomicBool,
) -> (Vec<String>, Vec<sesp_service::Plugin>, usize, bool) {
    let _timer = sesp_service::logs::timer("find plugins", "");
    let mut plugins = Vec::new();
    let mut unavailable = 0;
    let mut scanned = false;
    let lines = match data_path {
        Some(path) => match probe(Path::new(&path), cancelled) {
            Ok((mut entries, discovered)) => {
                scanned = true;
                unavailable = entries.len().saturating_sub(discovered.len());
                plugins = discovered;
                let explicit = profile_path.is_some();
                let order_path = profile_path
                    .map(PathBuf::from)
                    .or_else(|| default_plugins_path(local_app_data));
                let order_status = match order_path {
                    Some(path) => match fs::read_to_string(&path) {
                        Ok(profile) => {
                            sort_by_profile(&mut entries, &profile, !explicit);
                            if !explicit {
                                annotate_plugin_list(&mut entries, &profile);
                            }
                            tr!(
                                "Approximate order from {a} (not runtime indexes)",
                                a = path.display()
                            )
                        }
                        Err(error) => {
                            tr!(
                                "Cannot read profile order: {error}; showing filename order",
                                error = crate::language::reason(&error)
                            )
                        }
                    },
                    None => tr!("LOCALAPPDATA unavailable; showing filename order").into(),
                };
                let mut lines = vec![
                    format!("Directory: {}", Path::new(&path).display()),
                    format!("Visible plugin files: {}", entries.len()),
                    order_status,
                ];
                lines.extend(entries);
                lines
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                vec![tr!("Plugin discovery cancelled.").into()]
            }
            Err(error) => vec![
                tr!("Directory received: {a}", a = Path::new(&path).display()),
                tr!(
                    "Could not inspect directory: {error}",
                    error = crate::language::reason(&error)
                ),
                tr!(
                    "Enclose the entire Data directory path in double quotes if it contains spaces."
                )
                .into(),
            ],
        },
        None => {
            vec![
                tr!("Pass a Data directory as the first argument; this probe only reads files.")
                    .into(),
            ]
        }
    };
    // The folder, the number of plugins and where their order is from.
    let summary = lines.iter().take(3).map(String::as_str);
    sesp_service::logs::info(&summary.collect::<Vec<_>>().join(" · "));
    (lines, plugins, unavailable, scanned)
}

fn install_draft_close_guard(window: &mut Window, cx: &App, view: Entity<ProofOfConcept>) {
    window.on_window_should_close(cx, move |window, cx| {
        view.update(cx, |this, cx| this.may_close(window, cx))
    });
}

/// The app's view, reading the plugins of `data_path` or looking for the game.
fn workbench(
    data_path: Option<std::ffi::OsString>,
    profile_path: Option<std::ffi::OsString>,
    local_app_data: Option<std::ffi::OsString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ProofOfConcept> {
    let view = cx.new(|cx| {
        let mut view = ProofOfConcept {
            lines: vec![
                if data_path.is_some() {
                    tr!("Scanning plugin headers…")
                } else {
                    tr!("Looking for the game directory…")
                }
                .into(),
            ],
            plugins: Vec::new(),
            targets: Vec::new(),
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: true,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        }
        .with_search(window, cx);
        view.view.local_app_data.clone_from(&local_app_data);
        view.load_developer_mode(cx);
        view.load_shortcuts();
        if data_path.is_some() {
            view.start_discovery(data_path, profile_path, local_app_data, false, cx);
        } else {
            let base = local_app_data.clone();
            view.start_registry_discovery(
                move || initial_directory(base.as_deref()),
                local_app_data,
                cx,
            );
        }
        view
    });
    install_draft_close_guard(window, cx, view.clone());
    view
}

fn main() {
    let mut args = env::args_os().skip(1);
    let data_path = args.next();
    let profile_path = args.next();
    let local_app_data = env::var_os("LOCALAPPDATA");
    // Lets the AI helper say whether the app is closed or AI access is only off.
    let base = local_app_data.as_deref().map(Path::new);
    views::developer::start_log(base);
    let windows_language = sys_locale::get_locale();
    let _running = base.and_then(|base| sesp_ipc::announce(base).ok());
    Application::new()
        .with_assets(views::menu_bar::Icons)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    let view = workbench(data_path, profile_path, local_app_data, window, cx);
                    view.update(cx, |view, cx| {
                        view.load_language(windows_language);
                        view.relabel_inputs(window, cx);
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .expect("failed to open the SESPstudio window");
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn renders_probe_window(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec!["Synthetic plugin result".into()],
            plugins: vec![],
            targets: vec![],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.run_until_parked();
        view.read_with(cx, |probe, _| {
            assert_eq!(probe.lines, ["Synthetic plugin result"])
        });
    }

    #[gpui::test]
    fn detected_directory_waits_for_user_confirmation(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let expected = path.clone();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec!["Confirm directory".into()],
            plugins: vec![],
            targets: vec![],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: Some(path),
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.candidate.as_ref(), Some(&expected));
            assert!(view.plugins.is_empty());
            assert!(!view.loading);
        });
    }

    #[gpui::test]
    fn background_game_lookup_shows_candidate_without_scanning(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let expected = path.clone();
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut view = ProofOfConcept {
                lines: vec![],
                plugins: vec![],
                targets: vec![],
                error: None,
                unavailable: 0,
                filter: ListFilter::All,
                query: String::new(),
                search: None,
                _search_subscription: None,
                record_query: String::new(),
                record_search: None,
                _record_search_subscription: None,
                editor_query: String::new(),
                editor_input: None,
                _editor_subscription: None,
                editor_results: None,
                plugin_editor_results: None,
                plugin_form_results: None,
                selection_editor_results: None,
                selection_next_cursor: None,
                selection_status: None,
                view: Default::default(),
                override_request: None,
                override_results: None,
                override_status: None,
                override_comparison: None,
                override_target: None,
                override_compare_hit: None,
                comparison_uses_drafts: true,
                selected_comparison_field: None,
                show_session_values: true,
                draft_workspace: sesp_service::draft::DraftWorkspace::default(),
                draft_input: None,
                _draft_subscription: None,
                draft_text: String::new(),
                draft_proposal: None,
                numeric_proposal: None,
                alternate_proposal: None,
                list_proposal: None,
                alternate_picker_entry: None,
                creation_proposal: None,
                text_draft_input: None,
                _text_draft_subscription: None,
                text_draft_value: String::new(),
                text_proposal: None,
                export_plan: None,
                export_destination: None,
                loading: true,
                saving: false,
                cancelled: Arc::new(AtomicBool::new(false)),
                candidate: None,
                data_root: None,
                inspection: None,
                inspected: None,
                inspected_name: None,
                details: None,
                record_context: None,
                current_location: None,
                reference_history: None,
                selected_subrecord: None,
                byte_offset: 0,
                browser: BrowserView::Plugins,
            };
            view.start_registry_discovery(
                move || Ok(Some(InitialDirectory::Suggested(path))),
                None,
                cx,
            );
            view
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.candidate.as_ref(), Some(&expected));
            assert!(!view.loading);
            assert!(view.plugins.is_empty());
        });
    }

    #[test]
    fn saved_directory_takes_precedence_and_missing_saved_path_is_reported() {
        let settings = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        sesp_service::settings::save_data_directory(settings.path(), data.path()).unwrap();
        match initial_directory(Some(settings.path().as_os_str())).unwrap() {
            Some(InitialDirectory::Saved(path)) => assert_eq!(path, data.path()),
            _ => panic!("expected saved directory"),
        }
        data.close().unwrap();
        assert_eq!(
            initial_directory(Some(settings.path().as_os_str()))
                .err()
                .unwrap()
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn invalid_saved_settings_are_reported_without_registry_fallback() {
        let base = tempfile::tempdir().unwrap();
        let folder = base.path().join("SESPstudio");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("settings.json"), b"not json").unwrap();
        assert_eq!(
            initial_directory(Some(base.path().as_os_str()))
                .err()
                .unwrap()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
    }

    #[gpui::test]
    fn saved_directory_is_scanned_on_startup(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        fs::write(dir.path().join("restored.esp"), header).unwrap();
        let path = dir.path().to_path_buf();
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut view = ProofOfConcept {
                lines: vec![],
                plugins: vec![],
                targets: vec![],
                error: None,
                unavailable: 0,
                filter: ListFilter::All,
                query: String::new(),
                search: None,
                _search_subscription: None,
                record_query: String::new(),
                record_search: None,
                _record_search_subscription: None,
                editor_query: String::new(),
                editor_input: None,
                _editor_subscription: None,
                editor_results: None,
                plugin_editor_results: None,
                plugin_form_results: None,
                selection_editor_results: None,
                selection_next_cursor: None,
                selection_status: None,
                view: Default::default(),
                override_request: None,
                override_results: None,
                override_status: None,
                override_comparison: None,
                override_target: None,
                override_compare_hit: None,
                comparison_uses_drafts: true,
                selected_comparison_field: None,
                show_session_values: true,
                draft_workspace: sesp_service::draft::DraftWorkspace::default(),
                draft_input: None,
                _draft_subscription: None,
                draft_text: String::new(),
                draft_proposal: None,
                numeric_proposal: None,
                alternate_proposal: None,
                list_proposal: None,
                alternate_picker_entry: None,
                creation_proposal: None,
                text_draft_input: None,
                _text_draft_subscription: None,
                text_draft_value: String::new(),
                text_proposal: None,
                export_plan: None,
                export_destination: None,
                loading: true,
                saving: false,
                cancelled: Arc::new(AtomicBool::new(false)),
                candidate: None,
                data_root: None,
                inspection: None,
                inspected: None,
                inspected_name: None,
                details: None,
                record_context: None,
                current_location: None,
                reference_history: None,
                selected_subrecord: None,
                byte_offset: 0,
                browser: BrowserView::Plugins,
            };
            view.start_registry_discovery(
                move || Ok(Some(InitialDirectory::Saved(path))),
                None,
                cx,
            );
            view
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.loading);
            assert_eq!(view.plugins[0].name, "restored.esp");
            assert!(view.candidate.is_none());
        });
    }

    #[gpui::test]
    fn chosen_directory_replaces_the_previous_selection(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let settings = tempfile::tempdir().unwrap();
        let settings_base = settings.path().as_os_str().to_owned();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        fs::write(dir.path().join("new.esp"), header).unwrap();
        let path = dir.path().to_path_buf();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec![],
            plugins: vec![],
            targets: vec!["old.esp".into()],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(true)),
            candidate: Some(path.clone()),
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.scan_chosen_directory(path, Some(settings_base), cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.candidate.is_none());
            assert!(view.targets.is_empty());
            assert!(!view.loading);
            assert_eq!(view.plugins[0].name, "new.esp");
            assert!(view.error.is_none());
        });
        assert_eq!(
            sesp_service::settings::load_data_directory(settings.path()).unwrap(),
            Some(dir.path().to_path_buf())
        );
    }

    #[gpui::test]
    fn unreadable_settings_location_reports_save_failure_without_losing_scan(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let invalid_base = base.path().join("not-a-directory");
        fs::write(&invalid_base, b"file").unwrap();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        fs::write(dir.path().join("valid.esp"), header).unwrap();
        let path = dir.path().to_path_buf();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec![],
            plugins: vec![],
            targets: vec![],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.scan_chosen_directory(path, Some(invalid_base.into_os_string()), cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.loading);
            assert_eq!(view.plugins[0].name, "valid.esp");
            assert!(view.error.as_ref().unwrap().contains("Could not remember"));
        });
    }

    #[gpui::test]
    fn empty_scan_does_not_replace_previously_saved_directory(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let old = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let settings = tempfile::tempdir().unwrap();
        sesp_service::settings::save_data_directory(settings.path(), old.path()).unwrap();
        let chosen = empty.path().to_path_buf();
        let base = settings.path().as_os_str().to_owned();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec![],
            plugins: vec![],
            targets: vec![],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.scan_chosen_directory(chosen, Some(base), cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.error.as_ref().unwrap().contains("not saved"));
            assert!(!view.loading);
        });
        assert_eq!(
            sesp_service::settings::load_data_directory(settings.path()).unwrap(),
            Some(old.path().into())
        );
    }

    #[gpui::test]
    fn background_discovery_updates_the_window(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        fs::write(dir.path().join("sample.esp"), header).unwrap();
        let path = dir.path().as_os_str().to_owned();
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut view = ProofOfConcept {
                lines: vec!["Scanning".into()],
                plugins: vec![],
                targets: vec![],
                error: None,
                unavailable: 0,
                filter: ListFilter::All,
                query: String::new(),
                search: None,
                _search_subscription: None,
                record_query: String::new(),
                record_search: None,
                _record_search_subscription: None,
                editor_query: String::new(),
                editor_input: None,
                _editor_subscription: None,
                editor_results: None,
                plugin_editor_results: None,
                plugin_form_results: None,
                selection_editor_results: None,
                selection_next_cursor: None,
                selection_status: None,
                view: Default::default(),
                override_request: None,
                override_results: None,
                override_status: None,
                override_comparison: None,
                override_target: None,
                override_compare_hit: None,
                comparison_uses_drafts: true,
                selected_comparison_field: None,
                show_session_values: true,
                draft_workspace: sesp_service::draft::DraftWorkspace::default(),
                draft_input: None,
                _draft_subscription: None,
                draft_text: String::new(),
                draft_proposal: None,
                numeric_proposal: None,
                alternate_proposal: None,
                list_proposal: None,
                alternate_picker_entry: None,
                creation_proposal: None,
                text_draft_input: None,
                _text_draft_subscription: None,
                text_draft_value: String::new(),
                text_proposal: None,
                export_plan: None,
                export_destination: None,
                loading: true,
                saving: false,
                cancelled: Arc::new(AtomicBool::new(false)),
                candidate: None,
                data_root: None,
                inspection: None,
                inspected: None,
                inspected_name: None,
                details: None,
                record_context: None,
                current_location: None,
                reference_history: None,
                selected_subrecord: None,
                byte_offset: 0,
                browser: BrowserView::Plugins,
            };
            view.start_discovery(Some(path), None, None, false, cx);
            view
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.loading);
            assert_eq!(view.plugins.len(), 1);
            assert!(
                view.lines
                    .iter()
                    .any(|line| line.starts_with("sample.esp:"))
            );
        });
    }

    #[gpui::test]
    fn inspects_selected_synthetic_plugin_in_background(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = [0; 56];
        bytes[..4].copy_from_slice(b"TES4");
        bytes[4..8].copy_from_slice(&8_u32.to_le_bytes());
        bytes[24..32].copy_from_slice(b"EDID\x02\x00x\x00");
        bytes[32..36].copy_from_slice(b"GRUP");
        bytes[36..40].copy_from_slice(&24_u32.to_le_bytes());
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let root = dir.path().to_path_buf();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec![],
            plugins: vec![sesp_service::Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec![],
            }],
            targets: vec!["fixture.esp".into()],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: Some(root),
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_selected(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.loading);
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("1 records (including TES4), 1 groups")
            );
            assert!(view.browser == BrowserView::Types);
            assert_eq!(
                view.inspected.as_ref().unwrap().types[0].signature,
                *b"TES4"
            );
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                view.record_query = "bad!".into();
                view.search_all_form_ids();
            })
        });
        view.read_with(cx, |view, _| {
            assert!(view.inspection.as_ref().unwrap().contains("hexadecimal"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.record_query = "0x0".into();
                view.search_all_form_ids();
                cx.notify();
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.browser == BrowserView::FormResults);
            let found = view.plugin_form_results.as_ref().unwrap();
            assert_eq!(
                (
                    found.matches.len(),
                    found.matches[0].type_index,
                    found.matches[0].record_index
                ),
                (1, 0, 0)
            );
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(0, 0, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.inspection.as_ref().unwrap().contains("EditorID: x"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Types;
                view.record_query.clear();
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.editor_query = "x".into();
                view.search_all_editor_ids(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.browser == BrowserView::SearchResults);
            let result = view.plugin_editor_results.as_ref().unwrap();
            assert_eq!(result.matches.len(), 1);
            assert_eq!(
                (result.matches[0].type_index, result.matches[0].record_index),
                (0, 0)
            );
            assert_eq!(result.matches[0].preview, "x");
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(0, 0, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.inspection.as_ref().unwrap().contains("EditorID: x"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Records(0);
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.editor_query = "X".into();
                view.search_editor_ids(0, cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let (kind, result) = view.editor_results.as_ref().unwrap();
            assert_eq!(*kind, 0);
            assert_eq!(result.matches[0].index, 0);
            assert_eq!(result.matches[0].preview, "x");
            assert_eq!(
                (result.scanned, result.skipped, result.limited),
                (1, 0, false)
            );
            assert!(view.inspection.as_ref().unwrap().contains("1 matches"));
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(0, 0, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.browser == BrowserView::Subrecords(0));
            assert!(view.inspection.as_ref().unwrap().contains("EditorID: x"));
            assert_eq!(
                view.details.as_ref().unwrap().subrecord_bytes(0),
                Some(&b"x\0"[..])
            );
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.selected_subrecord = Some(0);
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert_eq!(fs::read(dir.path().join("fixture.esp")).unwrap(), bytes);
    }

    #[gpui::test]
    fn inspects_a_selected_plugin_or_required_master_without_changing_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        fn fixture(id: u8) -> Vec<u8> {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(b"TES4");
            bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
            bytes.extend_from_slice(b"EDID\x02\x00");
            bytes.extend_from_slice(&[id, 0]);
            bytes
        }
        fs::write(dir.path().join("master.esm"), fixture(b'a')).unwrap();
        fs::write(dir.path().join("first.esp"), fixture(b'b')).unwrap();
        fs::write(dir.path().join("second.esp"), fixture(b'c')).unwrap();
        let root = dir.path().to_path_buf();
        let parent_cx = cx.clone();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| ProofOfConcept {
                lines: vec![],
                plugins: vec![
                    sesp_service::Plugin {
                        localized: false,
                        name: "master.esm".into(),
                        masters: vec![],
                    },
                    sesp_service::Plugin {
                        localized: false,
                        name: "first.esp".into(),
                        masters: vec!["master.esm".into()],
                    },
                    sesp_service::Plugin {
                        localized: false,
                        name: "second.esp".into(),
                        masters: vec![],
                    },
                    sesp_service::Plugin {
                        localized: false,
                        name: "unused.esp".into(),
                        masters: vec![],
                    },
                ],
                targets: vec!["first.esp".into(), "second.esp".into()],
                error: None,
                unavailable: 0,
                filter: ListFilter::All,
                query: String::new(),
                search: None,
                _search_subscription: None,
                record_query: String::new(),
                record_search: None,
                _record_search_subscription: None,
                editor_query: String::new(),
                editor_input: None,
                _editor_subscription: None,
                editor_results: None,
                plugin_editor_results: None,
                plugin_form_results: None,
                selection_editor_results: None,
                selection_next_cursor: None,
                selection_status: None,
                view: Default::default(),
                override_request: None,
                override_results: None,
                override_status: None,
                override_comparison: None,
                override_target: None,
                override_compare_hit: None,
                comparison_uses_drafts: true,
                selected_comparison_field: None,
                show_session_values: true,
                draft_workspace: sesp_service::draft::DraftWorkspace::default(),
                draft_input: None,
                _draft_subscription: None,
                draft_text: String::new(),
                draft_proposal: None,
                numeric_proposal: None,
                alternate_proposal: None,
                list_proposal: None,
                alternate_picker_entry: None,
                creation_proposal: None,
                text_draft_input: None,
                _text_draft_subscription: None,
                text_draft_value: String::new(),
                text_proposal: None,
                export_plan: None,
                export_destination: None,
                loading: false,
                saving: false,
                cancelled: Arc::new(AtomicBool::new(false)),
                candidate: None,
                data_root: Some(root),
                inspection: None,
                inspected: None,
                inspected_name: None,
                details: None,
                record_context: None,
                current_location: None,
                reference_history: None,
                selected_subrecord: None,
                byte_offset: 0,
                browser: BrowserView::Plugins,
            });
            gpui_component::Root::new(view, window, cx)
        });
        let view = view.read_with(cx, |root, _| {
            root.view().clone().downcast::<ProofOfConcept>().unwrap()
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                assert_eq!(
                    view.selection_search_names().unwrap(),
                    ["first.esp", "second.esp", "master.esm"]
                );
                view.editor_query = "c".into();
                view.search_selected_editor_ids(cx);
            })
        });
        cx.run_until_parked();
        let hit = view.read_with(cx, |view, _| {
            assert!(view.browser == BrowserView::SelectionResults);
            let results = view.selection_editor_results.as_ref().unwrap();
            assert_eq!(results.plugins_searched, 3);
            assert_eq!(results.matches.len(), 1);
            assert_eq!(results.matches[0].plugin, "second.esp");
            results.matches[0].clone()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.open_selection_editor_match(hit, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(matches!(view.browser, BrowserView::Subrecords(_)));
            assert_eq!(view.inspected_name.as_deref(), Some("second.esp"));
            assert_eq!(
                view.details.as_ref().unwrap().editor_id.as_deref(),
                Some(&b"c"[..])
            );
            assert!(view.selection_editor_results.is_some());
            assert_eq!(view.targets, ["first.esp", "second.esp"]);
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                view.browser = BrowserView::Plugins;
            })
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_named("second.esp".into(), cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("second.esp"));
            assert_eq!(view.targets, ["first.esp", "second.esp"]);
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(0, 0, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.details.as_ref().unwrap().editor_id.as_deref(),
                Some(&b"c"[..])
            );
            assert_eq!(view.record_context.as_ref().unwrap().name, "second.esp");
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_named("master.esm".into(), cx)));
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(0, 0, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("master.esm"));
            assert_eq!(
                view.details.as_ref().unwrap().editor_id.as_deref(),
                Some(&b"a"[..])
            );
            assert_eq!(view.targets, ["first.esp", "second.esp"]);
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_named("unused.esp".into(), cx)));
        view.read_with(cx, |view, _| {
            assert!(view.error.as_ref().unwrap().contains("selected plugin"));
            assert_eq!(view.inspected_name.as_deref(), Some("master.esm"));
        });
        let names: Vec<String> = (0..33).map(|i| format!("batch{i:02}.esp")).collect();
        for (i, name) in names.iter().enumerate() {
            if i != 5 {
                fs::write(
                    dir.path().join(name),
                    fixture(if i == 32 { b'c' } else { b'a' }),
                )
                .unwrap();
            }
        }
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.plugins = names
                    .iter()
                    .map(|name| sesp_service::Plugin {
                        localized: false,
                        name: name.clone(),
                        masters: vec![],
                    })
                    .collect();
                view.targets = names.clone();
                view.browser = BrowserView::Plugins;
                view.editor_query = "c".into();
                view.search_selected_editor_ids(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.selection_next_cursor
                    .as_ref()
                    .map(|cursor| cursor.plugin_index),
                Some(32)
            );
            assert_eq!(
                view.selection_editor_results
                    .as_ref()
                    .unwrap()
                    .failed_plugins[0]
                    .0,
                "batch05.esp"
            );
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("results incomplete")
            );
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.search_selected_editor_batch(view.selection_next_cursor.clone(), cx)
            })
        });
        cx.run_until_parked();
        let hit = view.read_with(cx, |view, _| {
            assert!(view.selection_next_cursor.is_none());
            assert!(view.inspection.as_ref().unwrap().contains("33–33 of 33"));
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("previous batches may have been incomplete")
            );
            let results = view.selection_editor_results.as_ref().unwrap();
            assert_eq!(results.matches.len(), 1);
            assert_eq!(results.matches[0].plugin, "batch32.esp");
            results.matches[0].clone()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.open_selection_editor_match(hit, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("batch32.esp"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::SelectionResults;
                view.search_selected_editor_batch(None, cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.selection_next_cursor
                    .as_ref()
                    .map(|cursor| cursor.plugin_index),
                Some(32)
            )
        });
        let mut large = vec![0; 24];
        large[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&22u32.to_le_bytes());
        for id in 0..10_001u32 {
            record[12..16].copy_from_slice(&id.to_le_bytes());
            large.extend_from_slice(&record);
            large.extend_from_slice(b"EDID\x02\x00x\x00");
            large.extend_from_slice(b"DATA\x08\x00");
            large.extend_from_slice(&10i32.to_le_bytes());
            large.extend_from_slice(&1.5f32.to_le_bytes());
        }
        let mut texture = [0; 24];
        texture[..4].copy_from_slice(b"TXST");
        texture[4..8].copy_from_slice(&14u32.to_le_bytes());
        texture[12..16].copy_from_slice(&0x3000u32.to_le_bytes());
        large.extend_from_slice(&texture);
        large.extend_from_slice(b"TX00\x08\x00old.dds\x00");
        fs::write(dir.path().join("large.esp"), large).unwrap();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.plugins = vec![sesp_service::Plugin {
                    localized: false,
                    name: "large.esp".into(),
                    masters: vec![],
                }];
                view.targets = vec!["large.esp".into()];
                view.editor_query = "x".into();
                view.browser = BrowserView::Plugins;
                view.search_selected_editor_ids(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.selection_editor_results
                    .as_ref()
                    .unwrap()
                    .matches
                    .len(),
                10_000
            );
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("continues within large.esp")
            );
            assert_eq!(view.selection_next_cursor.as_ref().unwrap().plugin_index, 0);
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.search_selected_editor_batch(view.selection_next_cursor.clone(), cx)
            })
        });
        cx.run_until_parked();
        let hit = view.read_with(cx, |view, _| {
            assert!(view.selection_next_cursor.is_none());
            let found = view.selection_editor_results.as_ref().unwrap();
            assert_eq!(found.matches.len(), 1);
            assert_eq!(found.matches[0].location.raw_form_id, 10_000);
            found.matches[0].clone()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.open_selection_editor_match(hit, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.current_location.as_ref().unwrap().raw_form_id, 10_000)
        });
        let mut header_payload = b"MAST".to_vec();
        header_payload.extend_from_slice(&10u16.to_le_bytes());
        header_payload.extend_from_slice(b"large.esp\0");
        let mut modified = vec![0; 24];
        modified[..4].copy_from_slice(b"TES4");
        modified[4..8].copy_from_slice(&(header_payload.len() as u32).to_le_bytes());
        modified.extend_from_slice(&header_payload);
        let mut modified_record = [0; 24];
        modified_record[..4].copy_from_slice(b"ARMO");
        modified_record[4..8].copy_from_slice(&22u32.to_le_bytes());
        modified_record[12..16].copy_from_slice(&10_000u32.to_le_bytes());
        modified.extend_from_slice(&modified_record);
        modified.extend_from_slice(b"EDID\x02\x00y\x00DATA\x08\x00");
        modified.extend_from_slice(&20i32.to_le_bytes());
        modified.extend_from_slice(&3.0f32.to_le_bytes());
        fs::write(dir.path().join("override.esp"), modified).unwrap();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.plugins.push(sesp_service::Plugin {
                    localized: false,
                    name: "override.esp".into(),
                    masters: vec!["large.esp".into()],
                });
                view.targets = vec!["override.esp".into()];
                let BrowserView::Subrecords(type_index) = view.browser else {
                    panic!("record expected")
                };
                view.find_record_overrides(type_index, cx);
            })
        });
        cx.run_until_parked();
        let hit = view.read_with(cx, |view, _| {
            assert!(view.browser == BrowserView::Overrides);
            let found = view.override_results.as_ref().unwrap();
            assert_eq!(found.matches.len(), 2);
            found.matches[1].clone()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.compare_override(hit, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.browser == BrowserView::Comparison);
            assert_eq!(
                view.override_comparison.as_ref().unwrap().differences[0].kind,
                sesp_service::DifferenceKind::Changed
            );
        });
        cx.update(|_, cx| view.update(cx, |view, _| view.inspect_compared_override()));
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("override.esp"));
            assert!(view.reference_history.is_some());
        });
        cx.update(|_, cx| view.update(cx, |view, _| view.back_to_override_source()));
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("large.esp"))
        });
        let original_bytes = fs::read(dir.path().join("large.esp")).unwrap();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.draft_text = "ChangedArmor".into();
                view.prepare_draft(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let proposal = view.draft_proposal.as_ref().unwrap();
            assert_eq!(
                (proposal.before.as_str(), proposal.after.as_str()),
                ("x", "ChangedArmor")
            );
            assert!(view.draft_workspace.is_empty());
        });
        let source_offset = view.read_with(cx, |view, _| {
            view.current_location.as_ref().unwrap().offset as usize
        });
        let mut externally_changed = original_bytes.clone();
        externally_changed[source_offset + 24 + 6] = b'z';
        fs::write(dir.path().join("large.esp"), externally_changed).unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.draft_workspace.is_empty());
            assert!(view.inspection.as_ref().unwrap().contains("source changed"));
        });
        fs::write(dir.path().join("large.esp"), &original_bytes).unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.prepare_draft(cx)));
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_draft(cx)));
        cx.run_until_parked();
        let edit = view.read_with(cx, |view, _| {
            assert!(view.draft_proposal.is_none());
            assert_eq!(view.draft_workspace.len(), 1);
            view.draft_workspace.edits()[0].clone()
        });
        assert_eq!(
            fs::read(dir.path().join("large.esp")).unwrap(),
            original_bytes
        );
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Types;
                view.editor_query = "ChangedArmor".into();
                view.search_all_editor_ids(cx);
            })
        });
        cx.run_until_parked();
        let (type_index, record_index) = view.read_with(cx, |view, _| {
            let result = view.plugin_editor_results.as_ref().unwrap();
            assert_eq!(result.matches.len(), 1);
            assert!(result.matches[0].drafted);
            (result.matches[0].type_index, result.matches[0].record_index)
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.inspect_record(type_index, record_index, cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("Session EditorID: ChangedArmor")
            )
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Records(type_index);
                view.search_editor_ids(type_index, cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let found = &view.editor_results.as_ref().unwrap().1;
            assert_eq!(found.matches.len(), 1);
            assert!(found.matches[0].drafted);
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Plugins;
                view.search_selected_editor_ids(cx);
            })
        });
        cx.run_until_parked();
        let hit = view.read_with(cx, |view, _| {
            let found = view.selection_editor_results.as_ref().unwrap();
            assert_eq!(found.matches.len(), 1);
            assert!(found.matches[0].drafted);
            found.matches[0].clone()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.open_selection_editor_match(hit, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("large.esp"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                assert!(view.draft_workspace.undo().unwrap());
                view.invalidate_draft_searches();
                assert!(view.selection_editor_results.is_none());
                assert!(view.draft_workspace.redo().unwrap());
                view.invalidate_draft_searches();
            })
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.selected_subrecord = Some(1);
                view.draft_text = "42".into();
                view.prepare_numeric_draft("Value".into(), cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let proposal = view.numeric_proposal.as_ref().unwrap();
            assert_eq!(
                (
                    proposal.before_display.as_str(),
                    proposal.after_display.as_str()
                ),
                ("10", "42")
            );
        });
        let mut changed_numeric = original_bytes.clone();
        changed_numeric[source_offset + 24 + 8 + 6] ^= 1;
        fs::write(dir.path().join("large.esp"), changed_numeric).unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_numeric_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.draft_workspace.len(), 1);
            assert!(view.inspection.as_ref().unwrap().contains("source changed"));
        });
        fs::write(dir.path().join("large.esp"), &original_bytes).unwrap();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.prepare_numeric_draft("Value".into(), cx)
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_numeric_draft(cx)));
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.draft_text = "2.75".into();
                view.prepare_numeric_draft("Weight".into(), cx);
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_numeric_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.draft_workspace.len(), 2);
            let changes =
                sesp_service::draft::numeric_changes(view.draft_workspace.numeric_edits()[0])
                    .unwrap();
            assert_eq!(changes.len(), 2);
        });
        let comparison_hit = view.read_with(cx, |view, _| {
            let source = view.active_draft_source().unwrap();
            let details = view.details.as_ref().unwrap();
            let session = view
                .draft_workspace
                .view_subrecord(&source, 1, details)
                .unwrap();
            assert!(session.drafted);
            assert_eq!(&session.bytes[..4], &42i32.to_le_bytes());
            assert_eq!(&session.bytes[4..], &2.75f32.to_le_bytes());
            assert_eq!(
                &details.subrecord_bytes(1).unwrap()[..4],
                &10i32.to_le_bytes()
            );
            view.override_results.as_ref().unwrap().matches[1].clone()
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.compare_override(comparison_hit.clone(), cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let comparison = view.override_comparison.as_ref().unwrap();
            assert_eq!((comparison.source_drafts, comparison.target_drafts), (2, 0));
            assert_eq!(
                comparison.differences[0].source.as_ref().unwrap().preview,
                b"ChangedArmor\0"
            );
            assert!(comparison.differences[0].source_drafted);
            assert!(comparison.differences[1].source_drafted);
            let fields = comparison
                .field_comparison(&view.override_target.as_ref().unwrap().details, 1)
                .unwrap();
            let lines = field_comparison_lines(&fields);
            assert!(lines.iter().any(|line| {
                line.contains("Value · source: 42 · target: 20 (different decoded values)")
            }));
            assert!(lines.iter().any(|line| {
                line.contains("Weight · source: 2.75 · target: 3 (different decoded values)")
            }));
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.compare_override_mode(comparison_hit.clone(), false, cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let comparison = view.override_comparison.as_ref().unwrap();
            assert_eq!(comparison.source_drafts, 0);
            assert_eq!(
                comparison.differences[0].source.as_ref().unwrap().preview,
                b"x\0"
            );
            let fields = comparison
                .field_comparison(&view.override_target.as_ref().unwrap().details, 1)
                .unwrap();
            assert!(
                field_comparison_lines(&fields)
                    .iter()
                    .any(|line| line.contains("Value · source: 10 · target: 20"))
            );
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                assert!(view.draft_workspace.undo().unwrap());
                view.invalidate_draft_searches();
                assert!(view.override_comparison.is_none());
                assert!(view.browser == BrowserView::Overrides);
                assert!(view.draft_workspace.redo().unwrap());
                view.invalidate_draft_searches();
                view.back_to_override_source();
            })
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                let type_index = view
                    .inspected
                    .as_ref()
                    .unwrap()
                    .types
                    .iter()
                    .position(|kind| kind.signature == *b"TXST")
                    .unwrap();
                view.inspect_record(type_index, 0, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.selected_subrecord = Some(0);
                view.text_draft_value = "textures\\new.dds".into();
                view.prepare_text_draft(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let proposal = view.text_proposal.as_ref().unwrap();
            assert_eq!(
                (proposal.before.as_str(), proposal.after.as_str()),
                ("old.dds", "textures\\new.dds")
            );
        });
        let texture_offset = view.read_with(cx, |view, _| {
            view.current_location.as_ref().unwrap().offset as usize
        });
        let mut externally_changed = original_bytes.clone();
        externally_changed[texture_offset + 24 + 6] = b'X';
        fs::write(dir.path().join("large.esp"), externally_changed).unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_text_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.draft_workspace.len(), 2);
            assert!(view.inspection.as_ref().unwrap().contains("source changed"));
        });
        fs::write(dir.path().join("large.esp"), &original_bytes).unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.prepare_text_draft(cx)));
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_text_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.draft_workspace.len(), 3);
            assert_eq!(view.draft_workspace.text_edits().len(), 1);
            let source = view.active_draft_source().unwrap();
            let details = view.details.as_ref().unwrap();
            let session = view
                .draft_workspace
                .view_subrecord(&source, 0, details)
                .unwrap();
            assert!(session.drafted);
            assert_eq!(session.bytes.as_ref(), b"textures\\new.dds\0");
            assert_eq!(details.subrecord_bytes(0).unwrap(), b"old.dds\0");
        });
        fs::create_dir_all(dir.path().join("textures").join("textures")).unwrap();
        fs::write(
            dir.path().join("textures").join("textures").join("new.dds"),
            b"fixture",
        )
        .unwrap();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.view.asset_status = None;
                view.text_draft_value = "textures\\new.dds".into();
                view.sync_asset_status(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.asset_note().unwrap().0.contains("✓ Found"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.text_draft_value = "old.dds".into();
                view.sync_asset_status(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.asset_note().unwrap().0.contains("Not found"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.text_draft_value = "../invalid.dds".into();
                view.sync_asset_status(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.asset_note().unwrap().0.contains("⚠"))
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.text_draft_value = "textures\\another.dds".into();
                view.prepare_text_draft(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert!(view.text_proposal.is_some()));
        let export_dir = tempfile::tempdir().unwrap();
        let destination = export_dir.path().join("large.esp");
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Drafts;
                view.prepare_draft_export("large.esp".into(), cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.export_plan.as_ref().unwrap().count(), 3);
            assert!(view.export_destination.is_none());
        });
        assert!(!destination.exists());
        cx.update(|_, cx| view.update(cx, |view, cx| view.choose_draft_export_destination(cx)));
        let selected = destination.clone();
        parent_cx.simulate_new_path_selection(move |_| Some(selected));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.export_destination.as_ref(), Some(&destination))
        });
        assert!(!destination.exists());
        cx.update(|_, cx| view.update(cx, |view, cx| view.write_draft_export(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("New plugin copy written")
            );
            assert_eq!(view.draft_workspace.len(), 3);
            assert!(view.export_plan.is_none());
        });
        let cancel = AtomicBool::new(false);
        let output_index =
            sesp_service::inspect_plugin(export_dir.path(), "large.esp", &cancel).unwrap();
        let kind = output_index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let record_index = kind.matching_raw_id(10_000)[0].1;
        let output = sesp_service::inspect_record(
            export_dir.path(),
            "large.esp",
            *b"ARMO",
            &kind.records[record_index],
        )
        .unwrap();
        assert_eq!(output.editor_id.as_deref(), Some(&b"ChangedArmor"[..]));
        let data = output.subrecord_bytes(1).unwrap();
        assert_eq!(i32::from_le_bytes(data[..4].try_into().unwrap()), 42);
        assert_eq!(f32::from_le_bytes(data[4..8].try_into().unwrap()), 2.75);
        let texture_kind = output_index
            .types
            .iter()
            .find(|kind| kind.signature == *b"TXST")
            .unwrap();
        let texture_out = sesp_service::inspect_record(
            export_dir.path(),
            "large.esp",
            *b"TXST",
            &texture_kind.records[0],
        )
        .unwrap();
        assert_eq!(
            texture_out.subrecord_bytes(0),
            Some(&b"textures\\new.dds\0"[..])
        );
        assert_eq!(
            fs::read(dir.path().join("large.esp")).unwrap(),
            original_bytes
        );
        cx.update(|window, cx| install_draft_close_guard(window, cx, view.clone()));
        assert!(!cx.simulate_close());
        view.read_with(cx, |view, _| {
            assert!(view.view.save.as_ref().unwrap().closing)
        });
        cx.update(|window, cx| view.update(cx, |view, _| view.close_save(window)));
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.scan_chosen_directory(dir.path().join("other"), None, cx);
                assert!(view.inspection.as_ref().unwrap().contains("Discard"));
                assert_eq!(view.data_root.as_deref(), Some(dir.path()));
                assert!(view.draft_workspace.undo().unwrap());
                assert_eq!(view.draft_workspace.len(), 2);
                assert!(view.draft_workspace.text_edits().is_empty());
                assert!(view.draft_workspace.redo().unwrap());
                assert_eq!(view.draft_workspace.text_edits().len(), 1);
                view.browser = BrowserView::Drafts;
                view.open_draft(sesp_service::draft::SessionEdit::EditorId(edit), cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("large.esp"));
            assert_eq!(view.draft_workspace.edits()[0].value, "ChangedArmor");
            assert!(matches!(view.browser, BrowserView::Subrecords(_)));
        });
        let numeric_edit = view.read_with(cx, |view, _| {
            view.draft_workspace.numeric_edits()[0].clone()
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Drafts;
                view.open_draft(sesp_service::draft::SessionEdit::Numeric(numeric_edit), cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.selected_subrecord, Some(1));
            assert_eq!(view.draft_workspace.len(), 3);
        });
        let text_edit = view.read_with(cx, |view, _| view.draft_workspace.text_edits()[0].clone());
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.browser = BrowserView::Drafts;
                view.open_draft(sesp_service::draft::SessionEdit::Text(text_edit), cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.selected_subrecord, Some(0));
            assert_eq!(view.record_context.as_ref().unwrap().name, "large.esp");
        });
        cx.update(|_, cx| view.update(cx, |view, _| view.draft_workspace.discard_all().unwrap()));
        let mut duplicate_fixture = vec![0; 24];
        duplicate_fixture[..4].copy_from_slice(b"TES4");
        duplicate_fixture[4..8].copy_from_slice(&18u32.to_le_bytes());
        duplicate_fixture.extend_from_slice(b"HEDR\x0c\x00");
        duplicate_fixture.extend_from_slice(&1.7f32.to_le_bytes());
        duplicate_fixture.extend_from_slice(&2u32.to_le_bytes());
        duplicate_fixture.extend_from_slice(&0x801u32.to_le_bytes());
        let mut group = vec![0; 24];
        group[..4].copy_from_slice(b"GRUP");
        group[8..12].copy_from_slice(b"ARMO");
        let payload = b"EDID\x04\x00Old\x00FULL\x05\x00Name\x00";
        let mut copied_record = vec![0; 24];
        copied_record[..4].copy_from_slice(b"ARMO");
        copied_record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        copied_record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        copied_record.extend_from_slice(payload);
        group[4..8].copy_from_slice(&((24 + copied_record.len()) as u32).to_le_bytes());
        group.extend_from_slice(&copied_record);
        duplicate_fixture.extend_from_slice(&group);
        fs::write(dir.path().join("duplicate.esp"), &duplicate_fixture).unwrap();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.plugins = vec![sesp_service::Plugin {
                    name: "duplicate.esp".into(),
                    masters: vec![],
                    localized: false,
                }];
                view.targets = vec!["duplicate.esp".into()];
                view.inspect_selected(cx);
            })
        });
        cx.run_until_parked();
        let kind = view.read_with(cx, |view, _| {
            view.inspected
                .as_ref()
                .unwrap()
                .types
                .iter()
                .position(|kind| kind.signature == *b"ARMO")
                .unwrap()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(kind, 0, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.open_copy(&[(kind, 0)], window, cx);
                let dialog = view.view.copy.as_ref().unwrap();
                dialog.type_names(&["NewArmor"], window, cx);
                view.preview_copy(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.export_plan.as_ref().unwrap().duplicated_form_id(),
                Some(0x801)
            );
        });
        let duplicate_dir = tempfile::tempdir().unwrap();
        let duplicate_destination = duplicate_dir.path().join("duplicate.esp");
        cx.update(|_, cx| view.update(cx, |view, cx| view.choose_draft_export_destination(cx)));
        let selected = duplicate_destination.clone();
        parent_cx.simulate_new_path_selection(move |_| Some(selected));
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.write_draft_export(cx)));
        cx.run_until_parked();
        assert!(duplicate_destination.exists());
        assert_eq!(
            fs::read(dir.path().join("duplicate.esp")).unwrap(),
            duplicate_fixture
        );
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_selected(cx)));
        cx.run_until_parked();
        let kind = view.read_with(cx, |view, _| {
            view.inspected
                .as_ref()
                .unwrap()
                .types
                .iter()
                .position(|kind| kind.signature == *b"ARMO")
                .unwrap()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(kind, 0, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.open_copy(&[(kind, 0)], window, cx);
                view.choose_copy_place(views::CopyPlace::New, None, cx);
                let dialog = view.view.copy.as_ref().unwrap();
                dialog.type_names(&["NewOutfit"], window, cx);
                let file_name = dialog.file_name.clone();
                file_name.update(cx, |input, cx| {
                    input.set_value("new-outfit", window, cx);
                });
                view.preview_copy(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let plan = view.export_plan.as_ref().unwrap();
            assert!(plan.is_new_plugin());
            // The record points to nothing, so the new plugin needs no master.
            assert!(plan.new_plugin_masters().is_empty());
            assert_eq!(plan.duplicated_form_id(), Some(0x800));
        });
        // The new plugin joins the list, and only saving it creates the file.
        let new_destination = dir.path().join("new-outfit.esp");
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_prepared(view.copy_note(), cx)));
        cx.run_until_parked();
        assert!(!new_destination.exists() && !cx.simulate_close());
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                assert_eq!(view.unsaved_names(), ["new-outfit.esp"]);
                view.open_save(Some("new-outfit.esp"), false, window, cx);
                view.save_ticked(None, window, cx);
            })
        });
        cx.run_until_parked();
        assert!(new_destination.exists());
        let (_, metadata) = sesp_service::read_plugin(
            "new-outfit.esp".into(),
            fs::File::open(&new_destination).unwrap(),
        )
        .unwrap();
        assert!(metadata.masters.is_empty());
        let saved_outfit = fs::read(&new_destination).unwrap();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                assert!(view.unsaved_names().is_empty());
                assert!(
                    view.view.save.as_ref().unwrap().rows[0]
                        .result
                        .as_ref()
                        .unwrap()
                        .is_ok()
                );
                view.close_save(window);
                view.inspect_named("duplicate.esp".into(), cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                assert!(view.view.copy.is_none());
                view.open_copy(&[(kind, 0)], window, cx);
                assert_eq!(view.copy_destinations(), ["new-outfit.esp"]);
                let to = Some("new-outfit.esp".to_owned());
                view.choose_copy_place(views::CopyPlace::Existing, to, cx);
                let dialog = view.view.copy.as_ref().unwrap();
                dialog.type_names(&["SecondOutfit"], window, cx);
                view.preview_copy(cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let plan = view.export_plan.as_ref().unwrap();
            assert!(plan.is_cross_plugin_copy());
            assert_eq!(plan.duplicated_form_id(), Some(0x801));
        });
        let final_dir = tempfile::tempdir().unwrap();
        let final_destination = final_dir.path().join("new-outfit.esp");
        cx.update(|_, cx| view.update(cx, |view, cx| view.choose_draft_export_destination(cx)));
        let selected = final_destination.clone();
        parent_cx.simulate_new_path_selection(move |_| Some(selected));
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, cx| view.write_draft_export(cx)));
        cx.run_until_parked();
        assert!(final_destination.exists());
        assert_eq!(
            fs::read(dir.path().join("new-outfit.esp")).unwrap(),
            saved_outfit
        );
        assert_eq!(
            fs::read(dir.path().join("duplicate.esp")).unwrap(),
            duplicate_fixture
        );
        assert!(cx.simulate_close());
        assert_eq!(
            fs::read(dir.path().join("large.esp")).unwrap(),
            original_bytes
        );
    }

    #[gpui::test]
    fn follows_a_known_reference_into_a_required_plugin(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut h = vec![0; 24];
            h[..4].copy_from_slice(sig);
            h[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            h[12..16].copy_from_slice(&id.to_le_bytes());
            h.extend_from_slice(payload);
            h
        }
        fn sub(sig: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
            let mut v = sig.to_vec();
            v.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            v.extend_from_slice(bytes);
            v
        }
        let dir = tempfile::tempdir().unwrap();
        let mut target = record(b"TES4", 0, &[]);
        target.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"Target\0")));
        target.extend(record(b"ARMA", 0x801, &sub(b"EDID", b"OutfitAddon\0")));
        target.extend(record(b"ARMA", 0x802, &sub(b"EDID", b"OutfitAlternate\0")));
        target.extend(record(b"TXST", 0x803, &sub(b"EDID", b"TextureOne\0")));
        target.extend(record(b"TXST", 0x804, &sub(b"EDID", b"TextureTwo\0")));
        let mut source = record(b"TES4", 0, &sub(b"MAST", b"target.esm\0"));
        source.extend(record(
            b"COBJ",
            0x01000800,
            &sub(b"CNAM", &0x800u32.to_le_bytes()),
        ));
        source.extend(record(
            b"ARMO",
            0x01000801,
            &sub(b"MODL", &0x801u32.to_le_bytes()),
        ));
        let alternate = [
            1u32.to_le_bytes().as_slice(),
            4u32.to_le_bytes().as_slice(),
            b"body",
            0x803u32.to_le_bytes().as_slice(),
            0i32.to_le_bytes().as_slice(),
        ]
        .concat();
        source.extend(record(
            b"ARMA",
            0x01000802,
            &[sub(b"EDID", b"SourceAddon\0"), sub(b"MO3S", &alternate)].concat(),
        ));
        fs::write(dir.path().join("source.esp"), &source).unwrap();
        fs::write(dir.path().join("target.esm"), &target).unwrap();
        let root = dir.path().to_path_buf();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec![],
            plugins: vec![
                sesp_service::Plugin {
                    localized: false,
                    name: "target.esm".into(),
                    masters: vec![],
                },
                sesp_service::Plugin {
                    localized: false,
                    name: "source.esp".into(),
                    masters: vec!["target.esm".into()],
                },
            ],
            targets: vec!["source.esp".into()],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: Some(root),
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_selected(cx)));
        cx.run_until_parked();
        let recipe_type = view.read_with(cx, |view, _| {
            view.inspected
                .as_ref()
                .unwrap()
                .types
                .iter()
                .position(|kind| kind.signature == *b"COBJ")
                .unwrap()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(recipe_type, 0, cx)));
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.selected_subrecord = Some(0);
                view.record_query = "800".into();
                view.editor_query = "armor".into();
                view.plugin_form_results = Some(sesp_service::PluginFormSearch {
                    matches: vec![],
                    types_searched: 0,
                    total_types: 0,
                    limited: false,
                });
                view.plugin_editor_results = Some(sesp_service::PluginEditorSearch {
                    matches: vec![],
                    scanned: 0,
                    skipped: 0,
                    total: 0,
                    limited: false,
                });
                view.follow_selected_reference(recipe_type, cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("target.esm"));
            assert_eq!(
                view.details.as_ref().unwrap().editor_id.as_deref(),
                Some(&b"Target"[..])
            );
            assert_eq!(view.targets, ["source.esp"]);
            assert!(
                view.inspection
                    .as_ref()
                    .unwrap()
                    .contains("overrides not resolved")
            );
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                view.loading = true;
                view.return_to_reference_source();
            })
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("target.esm"));
            assert!(view.reference_history.is_some());
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.loading = false;
                view.return_to_reference_source();
                cx.notify();
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("source.esp"));
            assert_eq!(view.selected_subrecord, Some(0));
            assert!(view.reference_history.is_none());
            assert!(view.plugin_form_results.is_some());
            assert!(view.plugin_editor_results.is_some());
            assert_eq!(
                view.details.as_ref().unwrap().subrecords[0].signature,
                *b"CNAM"
            );
            assert_eq!(view.targets, ["source.esp"]);
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.follow_selected_reference(recipe_type, cx)
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.record_query = "900".into();
                view.editor_query = "other".into();
                view.return_to_reference_source();
                cx.notify();
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.plugin_form_results.is_none());
            assert!(view.plugin_editor_results.is_none());
        });
        let armor_type = view.read_with(cx, |view, _| {
            view.inspected
                .as_ref()
                .unwrap()
                .types
                .iter()
                .position(|kind| kind.signature == *b"ARMO")
                .unwrap()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(armor_type, 0, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.view.selected_node = Some("run:MODL/0".into());
                view.selected_subrecord = Some(0);
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.view.picker_query = "alternate".into();
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        let raw = view.read_with(cx, |view, _| {
            let found = view.picker_matches();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].editor_id, "OutfitAlternate");
            found[0].raw
        });
        assert_eq!(raw, 0x802);
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                let change = sesp_service::draft::RunChange::Replace(0, raw);
                view.change_run(sesp_service::draft::ListKind::Armature, change, cx)
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| view.update(cx, |view, _| assert!(view.draft_workspace.undo().unwrap())));
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.selected_subrecord = Some(0);
                view.follow_selected_reference(armor_type, cx);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("target.esm"));
            assert_eq!(
                view.details.as_ref().unwrap().editor_id.as_deref(),
                Some(&b"OutfitAddon"[..])
            );
        });
        cx.update(|_, cx| view.update(cx, |view, _| view.return_to_reference_source()));
        view.read_with(cx, |view, _| {
            assert_eq!(view.inspected_name.as_deref(), Some("source.esp"))
        });
        let addon_type = view.read_with(cx, |view, _| {
            view.inspected
                .as_ref()
                .unwrap()
                .types
                .iter()
                .position(|kind| kind.signature == *b"ARMA")
                .unwrap()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(addon_type, 0, cx)));
        cx.run_until_parked();
        for (field, text) in [
            (sesp_service::AlternateField::Name, "new shape"),
            (sesp_service::AlternateField::Index, "-3"),
        ] {
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.selected_subrecord = Some(1);
                    view.draft_text = text.into();
                    view.prepare_alternate_draft(0, field, cx);
                })
            });
            cx.run_until_parked();
            view.read_with(cx, |view, _| {
                assert!(view.alternate_proposal.is_some(), "{:?}", view.inspection)
            });
            cx.update(|_, cx| view.update(cx, |view, cx| view.apply_alternate_draft(cx)));
            cx.run_until_parked();
        }
        // The armor step above chose its row by hand.
        cx.update(|_, cx| view.update(cx, |view, _| view.view.selected_node = None));
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.alternate_picker_entry = Some(0);
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.view.picker_query = "TextureTwo".into();
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        let candidate = view.read_with(cx, |view, _| view.picker_matches()[0].raw);
        assert_eq!(candidate, 0x804);
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.draft_text = format!("{:08X}", candidate);
                view.prepare_alternate_draft(0, sesp_service::AlternateField::Texture, cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.alternate_proposal.is_some(), "{:?}", view.inspection)
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_alternate_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let source = view.active_draft_source().unwrap();
            let details = view.details.as_ref().unwrap();
            let effective = view
                .draft_workspace
                .view_subrecord(&source, 1, details)
                .unwrap();
            let parsed = sesp_service::alternate_textures(&effective.bytes).unwrap();
            assert_eq!(
                (parsed[0].name, parsed[0].texture, parsed[0].index),
                (&b"new shape"[..], 0x804, -3)
            );
        });
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.alternate_picker_entry = Some(1);
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.view.picker_query = "TextureOne".into();
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        let candidate = view.read_with(cx, |view, _| view.picker_matches()[0].raw);
        assert_eq!(candidate, 0x803);
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.draft_text = format!("{:08X}", candidate);
                view.prepare_alternate_draft(1, sesp_service::AlternateField::Add, cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.alternate_proposal.as_ref().unwrap().field,
                sesp_service::AlternateField::Add
            )
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_alternate_draft(cx)));
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.prepare_alternate_draft(0, sesp_service::AlternateField::Remove, cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.alternate_proposal.as_ref().unwrap().field,
                sesp_service::AlternateField::Remove
            )
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_alternate_draft(cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let source = view.active_draft_source().unwrap();
            let effective = view
                .draft_workspace
                .view_subrecord(&source, 1, view.details.as_ref().unwrap())
                .unwrap();
            let parsed = sesp_service::alternate_textures(&effective.bytes).unwrap();
            assert_eq!(parsed.len(), 1);
            assert_eq!(
                (parsed[0].name, parsed[0].texture, parsed[0].index),
                (&b""[..], 0x803, 0)
            );
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                assert!(view.draft_workspace.undo().unwrap());
                assert!(view.draft_workspace.redo().unwrap());
            })
        });
        assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), source);
        assert_eq!(fs::read(dir.path().join("target.esm")).unwrap(), target);
    }

    #[gpui::test]
    fn model_without_alternate_textures_gains_a_reviewed_list(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
            let mut out = signature.to_vec();
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
            out.extend_from_slice(value);
            out
        }
        fn record(signature: &[u8; 4], id: u32, data: &[u8]) -> Vec<u8> {
            let mut out = signature.to_vec();
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&[0; 8]);
            out.extend_from_slice(data);
            out
        }
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = record(b"TES4", 0, &[]);
        bytes.extend(record(b"ARMA", 0x800, &sub(b"MOD2", b"model.nif\0")));
        bytes.extend(record(b"TXST", 0x801, &sub(b"EDID", b"Fabric\0")));
        fs::write(dir.path().join("source.esp"), &bytes).unwrap();
        let root = dir.path().to_path_buf();
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: vec![],
            plugins: vec![sesp_service::Plugin {
                localized: false,
                name: "source.esp".into(),
                masters: vec![],
            }],
            targets: vec!["source.esp".into()],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: Some(root),
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_selected(cx)));
        cx.run_until_parked();
        let addon = view.read_with(cx, |view, _| {
            view.inspected
                .as_ref()
                .unwrap()
                .types
                .iter()
                .position(|kind| kind.signature == *b"ARMA")
                .unwrap()
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.inspect_record(addon, 0, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.selected_subrecord = Some(0);
                view.alternate_picker_entry = Some(0);
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.view.picker_query = "Fabric".into();
                view.watch_picker(window, cx);
            })
        });
        cx.run_until_parked();
        let raw = view.read_with(cx, |view, _| view.picker_matches()[0].raw);
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.draft_text = format!("{:08X}", raw);
                view.prepare_creation_draft(0, sesp_service::AlternateField::Add, cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.creation_proposal.is_some(), "{:?}", view.inspection);
            assert!(view.draft_workspace.is_empty());
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.apply_creation_draft(cx)));
        cx.run_until_parked();
        for (field, text) in [
            (sesp_service::AlternateField::Name, "shape"),
            (sesp_service::AlternateField::Index, "4"),
        ] {
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.draft_text = text.into();
                    view.prepare_creation_draft(0, field, cx);
                })
            });
            cx.run_until_parked();
            cx.update(|_, cx| view.update(cx, |view, cx| view.apply_creation_draft(cx)));
            cx.run_until_parked();
        }
        let edit = view.read_with(cx, |view, _| {
            let edit = view.draft_workspace.all_edits()[0].clone();
            let sesp_service::draft::SessionEdit::CreateAlternate(created) = &edit else {
                panic!("expected a new texture list");
            };
            let entries = sesp_service::alternate_textures(&created.bytes).unwrap();
            assert_eq!(
                (entries[0].name, entries[0].texture, entries[0].index),
                (&b"shape"[..], 0x801, 4)
            );
            edit
        });
        cx.update(|_, cx| view.update(cx, |view, cx| view.open_draft(edit, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.selected_subrecord, Some(0), "{:?}", view.inspection)
        });
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.prepare_draft_export("source.esp".into(), cx)
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.export_plan.is_some(), "{:?}", view.inspection)
        });
        assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
    }

    #[test]
    fn field_comparison_labels_distinguish_partial_unknown_and_raw_references() {
        use sesp_service::{Decoded, DecodedField, FieldComparison, FieldSide, SchemaValue};
        let fields = FieldComparison {
            signature: *b"CNTO",
            occurrence: 1,
            signatures_match: true,
            source: FieldSide::Decoded(Decoded {
                partial: true,
                fields: vec![
                    DecodedField {
                        name: "Ingredient",
                        value: SchemaValue::FormId(0x800),
                    },
                    DecodedField {
                        name: "Count",
                        value: SchemaValue::Signed(2),
                    },
                ],
            }),
            target: FieldSide::Decoded(Decoded {
                partial: false,
                fields: vec![
                    DecodedField {
                        name: "Ingredient",
                        value: SchemaValue::FormId(0x01000800),
                    },
                    DecodedField {
                        name: "Count",
                        value: SchemaValue::Signed(2),
                    },
                    DecodedField {
                        name: "Extra",
                        value: SchemaValue::Unsigned(1),
                    },
                ],
            }),
        };
        let lines = field_comparison_lines(&fields);
        assert!(lines[0].contains("partial schema"));
        assert!(lines[1].contains("raw file-relative IDs; not resolved"));
        assert!(lines[2].contains("same decoded value"));
        assert!(lines[3].contains("source: — · target: 1"));
        let different = FieldComparison {
            signatures_match: false,
            ..fields
        };
        let lines = field_comparison_lines(&different);
        assert!(lines[1].contains("not compared"));
        assert!(!lines.iter().any(|line| line.contains("same decoded value")));
        let unavailable = FieldComparison {
            signature: *b"UNKN",
            occurrence: 2,
            signatures_match: true,
            source: FieldSide::Unsupported,
            target: FieldSide::Invalid,
        };
        let lines = field_comparison_lines(&unavailable);
        assert!(lines[0].contains("no supported schema"));
        assert!(lines[0].contains("invalid or unsupported"));
        let missing = FieldComparison {
            source: FieldSide::Missing,
            ..unavailable
        };
        assert!(field_comparison_lines(&missing)[0].contains("subrecord absent"));
    }

    #[test]
    fn inspector_summaries_show_known_fields_and_preserve_unknown_data() {
        let alternate = [
            1, 0, 0, 0, 3, 0, 0, 0, b'f', b'o', b'o', 0, 8, 0, 1, 255, 255, 255, 255,
        ];
        let summary = inspector_field_summary(*b"ARMA", *b"MO3S", &alternate, Some(false));
        assert!(summary.contains("foo: 01000800 [-1]"));
        assert!(
            inspector_field_summary(*b"ARMA", *b"MO3S", &alternate[..8], Some(false))
                .contains("Invalid")
        );
        assert_eq!(
            inspector_field_summary(*b"ARMO", *b"FULL", b"Armor\0", Some(false)),
            "Name: Armor"
        );
        assert!(
            inspector_field_summary(*b"ARMO", *b"FULL", b"ABC\0", Some(true)).contains("Localized")
        );
        assert!(
            inspector_field_summary(*b"ARMO", *b"FULL", b"ABC\0", None)
                .contains("localization unknown")
        );
        assert_eq!(
            inspector_field_summary(*b"ARMO", *b"EDID", b"IronArmor\0", Some(false)),
            "EditorID: IronArmor"
        );
        assert!(
            inspector_field_summary(*b"ARMO", *b"EDID", b"bad\xff\0", Some(false))
                .contains("unavailable")
        );
        let mut long = vec![b'a'; 129];
        long.push(0);
        assert!(
            inspector_field_summary(*b"ARMO", *b"EDID", &long, Some(false))
                .ends_with("(truncated)")
        );
        let mut armor = 42i32.to_le_bytes().to_vec();
        armor.extend_from_slice(&2.5f32.to_le_bytes());
        let label = inspector_field_summary(*b"ARMO", *b"DATA", &armor, Some(false));
        assert!(label.contains("Value: 42"));
        assert!(label.contains("Weight: 2.5"));
        assert!(
            inspector_field_summary(*b"ARMO", *b"DATA", &[1], Some(false))
                .contains("Cannot decode")
        );
        assert!(
            inspector_field_summary(*b"ARMO", *b"UNKN", b"opaque", Some(false))
                .contains("Unknown fields")
        );
    }

    #[test]
    fn schema_text_labels_keep_paths_and_bound_display() {
        assert_eq!(
            schema_subrecord_label(*b"TXST", *b"TX00", b"textures\\armor\\iron.dds\0").unwrap(),
            r"Diffuse: textures\armor\iron.dds"
        );
        assert_eq!(
            schema_subrecord_label(*b"TES4", *b"SNAM", b"Hello\nWorld\0").unwrap(),
            r"Description: Hello\nWorld"
        );
        assert!(
            schema_subrecord_label(*b"TES4", *b"CNAM", b"\xff\0")
                .unwrap()
                .contains("see raw bytes")
        );
        let mut long = vec![b'a'; 257];
        long.push(0);
        assert!(
            schema_subrecord_label(*b"TES4", *b"SNAM", &long)
                .unwrap()
                .ends_with("(truncated)")
        );
    }

    #[test]
    fn schema_labels_render_known_partial_unknown_and_invalid_fields() {
        let mut armor = [0; 8];
        armor[..4].copy_from_slice(&250i32.to_le_bytes());
        armor[4..].copy_from_slice(&2.5f32.to_le_bytes());
        assert_eq!(
            schema_subrecord_label(*b"ARMO", *b"DATA", &armor).unwrap(),
            "Value: 250 · Weight: 2.5"
        );
        assert_eq!(
            schema_subrecord_label(*b"ARMO", *b"DNAM", &1250i32.to_le_bytes()).unwrap(),
            "Armor rating: 12.5"
        );
        let mut handling = [0; 100];
        handling[4..8].copy_from_slice(&1.25f32.to_le_bytes());
        handling[8..12].copy_from_slice(&0.75f32.to_le_bytes());
        assert!(
            schema_subrecord_label(*b"WEAP", *b"DNAM", &handling)
                .unwrap()
                .contains("remaining fields not decoded")
        );
        assert!(schema_subrecord_label(*b"TES4", *b"DATA", &armor).is_none());
        assert!(
            schema_subrecord_label(*b"ARMO", *b"DATA", &armor[..7])
                .unwrap()
                .contains("see raw bytes")
        );
    }

    #[test]
    fn schema_labels_show_flag_names_and_unknown_values() {
        assert_eq!(
            schema_subrecord_label(*b"TXST", *b"DNAM", &0x8001u16.to_le_bytes()).unwrap(),
            "Texture flags: 0x8001 (No Specular Map; unknown bits 0x8000)"
        );
        assert_eq!(
            schema_subrecord_label(*b"HDPT", *b"DATA", &[0]).unwrap(),
            "Head part flags: 0x0 (none)"
        );
        assert_eq!(
            schema_subrecord_label(*b"HDPT", *b"PNAM", &3u32.to_le_bytes()).unwrap(),
            "Head part type: Hair (3)"
        );
        assert_eq!(
            schema_subrecord_label(*b"HDPT", *b"PNAM", &9u32.to_le_bytes()).unwrap(),
            "Head part type: Unknown (9)"
        );
    }

    #[test]
    fn schema_label_distinguishes_unresolved_formid_from_other_hex() {
        assert_eq!(
            schema_subrecord_label(*b"COBJ", *b"CNAM", &0x01000800u32.to_le_bytes()).unwrap(),
            "Created object: 01000800 (raw file-relative)"
        );
        assert!(
            schema_subrecord_label(*b"COBJ", *b"CNAM", &[0; 3])
                .unwrap()
                .contains("see raw bytes")
        );
    }

    #[test]
    fn reference_label_explains_slot_without_claiming_target_exists() {
        let plugin = sesp_service::Plugin {
            localized: false,
            name: "Patch.esp".into(),
            masters: vec!["Skyrim.esm".into()],
        };
        assert_eq!(
            reference_context_label(*b"COBJ", *b"CNAM", &0x00000800u32.to_le_bytes(), &plugin)
                .unwrap(),
            "Created object — master slot: Skyrim.esm · object ID: 000800 (target not checked)"
        );
        assert!(
            reference_context_label(*b"COBJ", *b"CNAM", &0x02000800u32.to_le_bytes(), &plugin)
                .unwrap()
                .contains("invalid master slot")
        );
        assert!(
            reference_context_label(*b"COBJ", *b"CNAM", &0u32.to_le_bytes(), &plugin)
                .unwrap()
                .contains("null reference")
        );
        assert!(reference_context_label(*b"ARMO", *b"DATA", &[0; 8], &plugin).is_none());
        assert!(reference_context_label(*b"COBJ", *b"CNAM", &[0; 3], &plugin).is_none());
    }

    #[test]
    fn armor_addon_schema_label_shows_partial_fields() {
        let mut data = [0; 12];
        data[0] = 12;
        data[1] = 13;
        data[2] = 2;
        data[6] = 6;
        data[8..].copy_from_slice(&1.5f32.to_le_bytes());
        let label = schema_subrecord_label(*b"ARMA", *b"DNAM", &data).unwrap();
        assert!(label.contains("Male priority: 12"));
        assert!(label.contains("Female priority: 13"));
        assert!(label.contains("Male weight slider: 0x2 (Enabled)"));
        assert!(label.contains("Detection sound value: 6"));
        assert!(label.contains("Weapon adjust: 1.5"));
        assert!(label.contains("remaining fields not decoded"));
    }

    #[test]
    fn byte_pages_cover_boundaries_and_clamp_outdated_offsets() {
        assert_eq!(byte_page(0, 0), 0..0);
        assert_eq!(byte_page(1, 0), 0..1);
        assert_eq!(byte_page(128, 0), 0..128);
        assert_eq!(byte_page(129, 0), 0..128);
        assert_eq!(byte_page(129, 128), 128..129);
        assert_eq!(byte_page(129, usize::MAX), 128..129);
        assert_eq!(byte_page(300, 129), 128..256);
        assert_eq!(byte_page(300, 256), 256..300);
    }

    #[test]
    fn renders_non_ascii_signatures_without_lossy_conversion() {
        assert_eq!(format_hex_row(16, &[0, 0xff, 0x41]), "0010: 00 FF 41");
        assert_eq!(signature_label(*b"ARMO"), "ARMO");
        assert_eq!(signature_label([0, 0xff, b'A', b' ']), "00 FF 41 20");
    }

    #[test]
    fn discovery_reports_missing_input_and_unreadable_paths() {
        let cancelled = AtomicBool::new(false);
        assert!(discover(None, None, None, &cancelled).0[0].contains("Pass a Data directory"));
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let (lines, plugins, _, _) =
            discover(Some(missing.into_os_string()), None, None, &cancelled);
        assert!(lines[1].contains("Could not inspect directory"));
        assert!(plugins.is_empty());
    }

    #[gpui::test]
    fn renders_large_plugin_list(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let (view, cx) = cx.add_window_view(|_, _| ProofOfConcept {
            lines: (0..2_000)
                .map(|index| format!("plugin{index}.esp: TES4 header"))
                .collect(),
            plugins: (0..2_000)
                .map(|index| sesp_service::Plugin {
                    localized: false,
                    name: format!("plugin{index}.esp"),
                    masters: vec![],
                })
                .collect(),
            targets: vec![],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        });
        cx.run_until_parked();
        view.read_with(cx, |probe, _| assert_eq!(probe.lines.len(), 2_000));
    }

    #[gpui::test]
    fn search_input_updates_the_visible_filenames(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            ProofOfConcept {
                lines: vec![
                    "Directory".into(),
                    "Count".into(),
                    "Order".into(),
                    "Iron.esp: ok".into(),
                    "Steel.esp: ok".into(),
                ],
                plugins: vec![],
                targets: vec![],
                error: None,
                unavailable: 0,
                filter: ListFilter::All,
                query: String::new(),
                search: None,
                _search_subscription: None,
                record_query: String::new(),
                record_search: None,
                _record_search_subscription: None,
                editor_query: String::new(),
                editor_input: None,
                _editor_subscription: None,
                editor_results: None,
                plugin_editor_results: None,
                plugin_form_results: None,
                selection_editor_results: None,
                selection_next_cursor: None,
                selection_status: None,
                view: Default::default(),
                override_request: None,
                override_results: None,
                override_status: None,
                override_comparison: None,
                override_target: None,
                override_compare_hit: None,
                comparison_uses_drafts: true,
                selected_comparison_field: None,
                show_session_values: true,
                draft_workspace: sesp_service::draft::DraftWorkspace::default(),
                draft_input: None,
                _draft_subscription: None,
                draft_text: String::new(),
                draft_proposal: None,
                numeric_proposal: None,
                alternate_proposal: None,
                list_proposal: None,
                alternate_picker_entry: None,
                creation_proposal: None,
                text_draft_input: None,
                _text_draft_subscription: None,
                text_draft_value: String::new(),
                text_proposal: None,
                export_plan: None,
                export_destination: None,
                loading: false,
                saving: false,
                cancelled: Arc::new(AtomicBool::new(false)),
                candidate: None,
                data_root: None,
                inspection: None,
                inspected: None,
                inspected_name: None,
                details: None,
                record_context: None,
                current_location: None,
                reference_history: None,
                selected_subrecord: None,
                byte_offset: 0,
                browser: BrowserView::Plugins,
            }
            .with_search(window, cx)
        });
        let search = view.read_with(cx, |view, _| view.search.clone().unwrap());
        cx.update(|window, cx| search.update(cx, |input, cx| input.set_value("STEEL", window, cx)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert_eq!(view.visible_rows(), [0, 1, 2, 4]));
        let record_search = view.read_with(cx, |view, _| view.record_search.clone().unwrap());
        cx.update(|window, cx| {
            record_search.update(cx, |input, cx| input.set_value("0x123", window, cx))
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.record_query, "0x123");
            assert_eq!(view.visible_rows(), [0, 1, 2, 4]);
        });
        let draft_input = view.read_with(cx, |view, _| view.draft_input.clone().unwrap());
        cx.update(|window, cx| {
            draft_input.update(cx, |input, cx| input.set_value("NewArmor", window, cx))
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert_eq!(view.draft_text, "NewArmor"));
        let text_input = view.read_with(cx, |view, _| view.text_draft_input.clone().unwrap());
        cx.update(|window, cx| {
            text_input.update(cx, |input, cx| input.set_value("first\nsecond", window, cx))
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.text_draft_value, "first\nsecond")
        });
    }

    #[test]
    fn selection_preview_rejects_missing_master_without_changing_targets() {
        let mut view = ProofOfConcept {
            lines: vec![],
            plugins: vec![sesp_service::Plugin {
                localized: false,
                name: "child.esp".into(),
                masters: vec!["missing.esm".into()],
            }],
            targets: vec![],
            error: None,
            unavailable: 0,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        };
        view.toggle("child.esp");
        assert!(view.targets.is_empty());
        assert!(view.error.as_ref().unwrap().contains("missing.esm"));
    }

    #[test]
    fn select_all_is_atomic_and_select_none_clears_selection() {
        let mut view = ProofOfConcept {
            lines: vec![],
            plugins: vec![sesp_service::Plugin {
                localized: false,
                name: "one.esp".into(),
                masters: vec![],
            }],
            targets: vec![],
            error: None,
            unavailable: 1,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        };
        view.select_all();
        assert!(view.targets.is_empty());
        assert!(view.error.is_some());
        view.unavailable = 0;
        view.select_all();
        assert_eq!(view.targets, ["one.esp"]);
        assert!(view.error.is_none());
        view.select_none();
        assert!(view.targets.is_empty());
        view.plugins[0].masters.push("missing.esm".into());
        view.select_all();
        assert!(view.targets.is_empty());
        assert!(view.error.as_ref().unwrap().contains("missing.esm"));
    }

    #[test]
    fn filters_do_not_change_selection_and_distinguish_unreadable_entries() {
        let mut view = ProofOfConcept {
            lines: vec![
                "Directory".into(),
                "Count".into(),
                "Order".into(),
                "active.esp: ok [marked active in plugins.txt]".into(),
                "bad.esp: error".into(),
                "base.esm: ok [not listed in plugins.txt]".into(),
            ],
            plugins: vec![
                sesp_service::Plugin {
                    localized: false,
                    name: "active.esp".into(),
                    masters: vec![],
                },
                sesp_service::Plugin {
                    localized: false,
                    name: "base.esm".into(),
                    masters: vec![],
                },
            ],
            targets: vec!["base.esm".into()],
            error: None,
            unavailable: 1,
            filter: ListFilter::All,
            query: String::new(),
            search: None,
            _search_subscription: None,
            record_query: String::new(),
            record_search: None,
            _record_search_subscription: None,
            editor_query: String::new(),
            editor_input: None,
            _editor_subscription: None,
            editor_results: None,
            plugin_editor_results: None,
            plugin_form_results: None,
            selection_editor_results: None,
            selection_next_cursor: None,
            selection_status: None,
            view: Default::default(),
            override_request: None,
            override_results: None,
            override_status: None,
            override_comparison: None,
            override_target: None,
            override_compare_hit: None,
            comparison_uses_drafts: true,
            selected_comparison_field: None,
            show_session_values: true,
            draft_workspace: sesp_service::draft::DraftWorkspace::default(),
            draft_input: None,
            _draft_subscription: None,
            draft_text: String::new(),
            draft_proposal: None,
            numeric_proposal: None,
            alternate_proposal: None,
            list_proposal: None,
            alternate_picker_entry: None,
            creation_proposal: None,
            text_draft_input: None,
            _text_draft_subscription: None,
            text_draft_value: String::new(),
            text_proposal: None,
            export_plan: None,
            export_destination: None,
            loading: false,
            saving: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            candidate: None,
            data_root: None,
            inspection: None,
            inspected: None,
            inspected_name: None,
            details: None,
            record_context: None,
            current_location: None,
            reference_history: None,
            selected_subrecord: None,
            byte_offset: 0,
            browser: BrowserView::Plugins,
        };
        assert_eq!(view.visible_rows(), [0, 1, 2, 3, 4, 5]);
        view.filter = ListFilter::MarkedActive;
        assert_eq!(view.visible_rows(), [0, 1, 2, 3]);
        view.filter = ListFilter::Unreadable;
        assert_eq!(view.visible_rows(), [0, 1, 2, 4]);
        assert_eq!(view.targets, ["base.esm"]);
        view.filter = ListFilter::All;
        view.query = "BASE".into();
        assert_eq!(view.visible_rows(), [0, 1, 2, 5]);
        view.query = "bad".into();
        assert_eq!(view.visible_rows(), [0, 1, 2, 4]);
        view.filter = ListFilter::MarkedActive;
        assert_eq!(view.visible_rows(), [0, 1, 2]);
        assert_eq!(view.targets, ["base.esm"]);
    }

    #[test]
    fn probe_reports_plugin_headers_and_errors_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        header[8..12].copy_from_slice(&512_u32.to_le_bytes());
        fs::write(dir.path().join("valid.ESP"), header).unwrap();
        fs::write(dir.path().join("broken.esl"), b"bad").unwrap();
        fs::write(dir.path().join("ignored.txt"), header).unwrap();
        fs::create_dir(dir.path().join("folder.esm")).unwrap();
        let (result, _) = probe(dir.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .any(|line| line.contains("valid.ESP: TES4 header, flags 0x200"))
        );
        assert!(result.iter().any(|line| line.starts_with("broken.esl:")));
    }

    #[test]
    fn probe_reports_missing_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            probe(&dir.path().join("missing"), &AtomicBool::new(false))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn cancelled_discovery_does_not_return_partial_results() {
        let dir = tempfile::tempdir().unwrap();
        let cancelled = AtomicBool::new(true);
        let (lines, plugins, _, scanned) = discover(
            Some(dir.path().as_os_str().to_owned()),
            None,
            None,
            &cancelled,
        );
        assert_eq!(lines, ["Plugin discovery cancelled."]);
        assert!(plugins.is_empty());
        assert!(!scanned);
    }

    #[test]
    #[ignore = "manual synthetic performance measurement"]
    fn measure_synthetic_header_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        for index in 0..2_000 {
            fs::write(dir.path().join(format!("plugin{index}.esp")), header).unwrap();
        }
        let started = std::time::Instant::now();
        let (lines, plugins, unavailable, scanned) = discover(
            Some(dir.path().as_os_str().to_owned()),
            None,
            None,
            &AtomicBool::new(false),
        );
        let elapsed = started.elapsed();
        assert_eq!(plugins.len(), 2_000);
        assert!(scanned);
        assert_eq!(lines.len(), 2_003);
        assert_eq!(unavailable, 0);
        eprintln!("Scanned 2,000 synthetic headers: {elapsed:?}");
    }

    #[test]
    fn profile_order_is_case_insensitive_and_unlisted_entries_are_last() {
        let mut entries = vec![
            "z.esp: ok".into(),
            "b.esm: ok".into(),
            "A.esp: ok".into(),
            "c.esl: ok".into(),
        ];
        sort_by_profile(
            &mut entries,
            "\u{feff}# header\nB.ESM\na.ESP\nB.ESM\nmissing.esp\n",
            false,
        );
        assert_eq!(
            entries,
            ["b.esm: ok", "A.esp: ok", "c.esl: ok", "z.esp: ok"]
        );
    }

    #[test]
    fn plugins_list_uses_official_masters_and_strips_activation_markers() {
        let mut entries = vec![
            "b.esp: ok".into(),
            "Skyrim.esm: ok".into(),
            "Update.esm: ok".into(),
            "a.esp: ok".into(),
            "extra.esp: ok".into(),
        ];
        sort_by_profile(&mut entries, "# comment\n*B.ESP\na.esp # inactive\n", true);
        assert_eq!(
            entries,
            [
                "Skyrim.esm: ok",
                "Update.esm: ok",
                "b.esp: ok",
                "a.esp: ok",
                "extra.esp: ok"
            ]
        );
    }

    #[test]
    fn constructs_virtual_plugins_path_only_with_local_app_data() {
        assert!(default_plugins_path(None).is_none());
        assert_eq!(
            default_plugins_path(Some("root".into())).unwrap(),
            Path::new("root")
                .join("Skyrim Special Edition")
                .join("plugins.txt")
        );
    }

    #[test]
    fn shows_list_markers_without_assuming_unlisted_plugins_are_inactive() {
        let mut entries = vec![
            "Active.esp: ok".into(),
            "disabled.esm: ok".into(),
            "Skyrim.esm: ok".into(),
        ];
        annotate_plugin_list(
            &mut entries,
            "\u{feff}# comment\n*active.ESP\ndisabled.esm\n",
        );
        assert_eq!(
            entries,
            [
                "Active.esp: ok [marked active in plugins.txt]",
                "disabled.esm: ok [unmarked in plugins.txt]",
                "Skyrim.esm: ok [not listed in plugins.txt]"
            ]
        );
    }
}
