//! The open plugin's file header, shown like a record when the plugin is selected.
use super::kit::*;
use crate::language::tr;
use crate::*;

/// Data directory and plugin name.
type FileKey = (std::path::PathBuf, String);

/// Size and checksum of the plugin whose header is open.
pub(crate) struct FileInfo {
    key: FileKey,
    /// `None` while the file is being read.
    pub(crate) info: Option<Result<sesp_service::PluginFileInfo, String>>,
    stop: Arc<AtomicBool>,
}

/// 1234567 as 1,234,567.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

impl ProofOfConcept {
    fn header_kind(&self) -> Option<usize> {
        let types = &self.inspected.as_ref()?.types;
        types.iter().position(|kind| kind.signature == *b"TES4")
    }

    /// Whether the open record is the plugin's own header.
    pub(crate) fn header_is_open(&self) -> bool {
        self.details.is_some()
            && self
                .header_kind()
                .and_then(|kind| self.inspected.as_ref()?.types[kind].records.first())
                .is_some_and(|location| self.current_location.as_ref() == Some(location))
    }

    /// Open a plugin and then show its header.
    pub(crate) fn open_plugin(&mut self, name: String, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.view.header_wanted = Some(name.clone());
        self.view.record_wanted = None;
        self.inspect_named(name, cx);
    }

    /// Show the header once the plugin that was opened for it is read.
    pub(crate) fn sync_wanted_header(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if let Some(name) = self.view.header_wanted.take()
            && self.inspected_name.as_ref() == Some(&name)
        {
            // The same record again when it is still there, or else the header.
            let record = self.view.record_wanted.take();
            match record.and_then(|(signature, id)| self.find_record(signature, id)) {
                Some((kind, row)) => self.inspect_record(kind, row, cx),
                None => self.show_plugin_header(cx),
            }
        } else if let Some(tab) = self.view.tab_wanted.take()
            && self.details.is_some()
        {
            self.browser = tab;
        }
    }

    fn find_record(&self, signature: [u8; 4], raw_form_id: u32) -> Option<(usize, usize)> {
        let types = &self.inspected.as_ref()?.types;
        let kind = types.iter().position(|kind| kind.signature == signature)?;
        let mut records = types[kind].records.iter();
        let row = records.position(|record| record.raw_form_id == raw_form_id)?;
        Some((kind, row))
    }

    fn show_plugin_header(&mut self, cx: &mut Context<Self>) {
        if let Some(kind) = self.header_kind() {
            self.inspect_record(kind, 0, cx);
        }
    }

    /// A click on a plugin row shows its header; a double click folds or unfolds it.
    pub(crate) fn click_plugin_row(&mut self, name: String, clicks: usize, cx: &mut Context<Self>) {
        let loaded = self.inspected.is_some() && self.inspected_name.as_ref() == Some(&name);
        if clicks > 1 {
            // The first click may only just have opened the plugin.
            if loaded && self.view.plugin_was_open {
                self.view.folded_plugin = !self.view.folded_plugin;
            }
            return;
        }
        self.view.tree_kept |= loaded;
        let loaded = loaded || self.switch_tree(&name, cx);
        self.view.plugin_was_open = loaded;
        if loaded {
            self.show_plugin_header(cx);
        } else {
            self.open_plugin(name, cx);
        }
    }

    /// The arrow folds or unfolds an open plugin, and opens any other one.
    pub(crate) fn click_plugin_arrow(&mut self, name: String, cx: &mut Context<Self>) {
        if self.inspected.is_some() && self.inspected_name.as_ref() == Some(&name) {
            self.view.folded_plugin = !self.view.folded_plugin;
        } else if !self.toggle_other(&name) {
            self.open_plugin(name, cx);
        }
    }

    /// Read the file's size and checksum while its header is open.
    pub(crate) fn sync_file_info(&mut self, cx: &mut Context<Self>) {
        let key = match (&self.data_root, &self.inspected_name) {
            (Some(root), Some(name)) if self.header_is_open() => Some((root.clone(), name.clone())),
            _ => None,
        };
        if self.view.file_info.as_ref().map(|file| &file.key) == key.as_ref() {
            return;
        }
        if let Some(old) = self.view.file_info.take() {
            old.stop.store(true, Ordering::Relaxed);
        }
        let Some(key) = key else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.view.file_info = Some(FileInfo {
            key: key.clone(),
            info: None,
            stop: Arc::clone(&stop),
        });
        let cancel = Arc::clone(&stop);
        let task = cx
            .background_executor()
            .spawn(async move { sesp_service::plugin_file_info(&key.0, &key.1, &cancel) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(file) = &mut this.view.file_info
                    && Arc::ptr_eq(&file.stop, &stop)
                {
                    file.info = Some(result.map_err(crate::language::reason));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_plugin_unsaved(&self) -> Option<sesp_service::SessionState> {
        self.inspected_name
            .as_ref()
            .and_then(|name| self.unsaved_state(name))
    }

    pub(crate) fn file_info_text(&self) -> String {
        match self.view.file_info.as_ref().map(|file| &file.info) {
            Some(Some(Ok(info))) => {
                tr!(
                    "CRC32 {crc32} · {a} bytes",
                    crc32 = format!("{:08X}", info.crc32),
                    a = grouped(info.size)
                )
            }
            Some(Some(Err(error))) => tr!(
                "CRC32 not available: {error}",
                error = crate::language::reason(error)
            ),
            _ => tr!("CRC32 …").into(),
        }
    }

    /// The heading above the header's fields.
    pub(crate) fn plugin_head(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(title(self.inspected_name.clone().unwrap_or_default()))
            .child(note(tr!("File header · {a}", a = self.file_info_text())))
            .children(self.open_plugin_unsaved().map(|state| {
                note(match state {
                    sesp_service::SessionState::New => {
                        tr!("This plugin is only in the list so far. No file is written until you save it.")
                    }
                    sesp_service::SessionState::Changed => {
                        tr!("This plugin has changes that are not in its file yet.")
                    }
                })
                .text_color(rgb(WARN))
            }))
            .child(
                bar()
                    .children(self.open_plugin_unsaved().map(|_| {
                        primary("header-save-plugin")
                            .child(tr!("Save plugin"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(name) = this.inspected_name.clone() {
                                    this.open_save(Some(&name), false, window, cx);
                                }
                                cx.notify();
                            }))
                    }))
                    .child(
                        btn("plugin-actions")
                            .child(tr!("Actions ▾"))
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                                if let Some(name) = this.inspected_name.clone() {
                                    this.open_plugin_menu(name, event.position(), window);
                                }
                                cx.notify();
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_are_grouped_by_thousands() {
        assert_eq!(super::grouped(0), "0");
        assert_eq!(super::grouped(999), "999");
        assert_eq!(super::grouped(1_000), "1,000");
        assert_eq!(super::grouped(249_753_351), "249,753,351");
    }
}
