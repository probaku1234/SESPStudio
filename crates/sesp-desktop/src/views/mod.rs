//! Screens of the desktop workbench, laid out after `mockups/outfit-editor.html`.
mod ai_access;
mod changes;
mod copy;
pub(crate) mod developer;
mod editor;
pub(crate) mod field_filter;
mod field_tree;
mod ingredients;
mod inspector;
mod keywords;
pub(crate) mod kit;
mod labels;
mod masters;
pub(crate) mod menu_bar;
mod pending;
pub(crate) mod picker;
mod plugin_header;
mod plugins;
mod record_menu;
pub(crate) mod referrers;
mod restore;
mod results;
mod review;
mod row_edit;
pub(crate) mod runs;
mod save;
mod search;
pub(crate) mod shell;
pub(crate) mod shortcuts;
mod suggestions;
#[cfg(test)]
mod tests;
mod tree;
mod trees;
mod unsaved;
mod widths;

#[cfg(test)]
pub(crate) use copy::CopyPlace;
pub(crate) use editor::VALUE_INPUTS;
pub(crate) use tree::ViewState;

use crate::language::mark;

pub(crate) const GAME_FILE_NOTE: &str = mark!(
    "This plugin belongs to the game, so it cannot be changed. To change a record, right-click it and copy it as an override into your own plugin."
);

pub(crate) const LOCALIZED_NAMES_NOTE: &str = mark!(
    "Some names are in string files that were not found, so they were not searched; use EditorID or FormID."
);
