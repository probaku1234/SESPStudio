# Feature map

What the app promises, how to try it, and which test proves it. It covers saving, backups, copying and
approving AI suggestions. Other areas are added when we work on them.

- **What you need first** is the state before the first click. "Changed plugin" means an `.esp` with at least one
  change that is not saved.
- **Test** holds test names, or `none` with the reason. [TEST_SCENARIOS.md](TEST_SCENARIOS.md) lists what each test does.
- `python scripts/test_scenarios.py` reports names that do not exist and features without a test.
- A test here shows that the automated check passes. What was confirmed in the game or in SSEEdit is in
  [SUPPORT_STATUS.md](SUPPORT_STATUS.md).

## Saving

| Feature | Where to find it | What you need first | Expected result | Test |
|---|---|---|---|---|
| Save a change | **Save** in the toolbar, **File** menu, Ctrl+S | Changed plugin | The file has the new value. A backup has exactly the old file | `change_a_weight_save_it_and_restore_the_backup`, `a_changed_plugin_is_saved_with_a_backup` |
| Nothing is written before saving | Any edit or copy | Loaded plugin | The file stays the same until **Save** is confirmed | `change_a_weight_save_it_and_restore_the_backup`, `saving_over_the_original_needs_confirmation_and_clears_its_drafts` |
| Save a new plugin | **Save** | New plugin in the list | The file appears in Data, with no backup because nothing was replaced | `a_new_plugin_lives_in_memory_until_it_is_saved`, `a_new_plugin_can_be_edited_saved_and_removed_from_the_list` |
| A new plugin never replaces a file | **Save** | A file with the same name appeared meanwhile | Refused. That file and the edits are kept | `a_file_that_appears_before_saving_a_new_plugin_is_kept` |
| Save several plugins | **Save**, tick the plugins | Two or more changed plugins | Plugins that others need are saved first. One failure does not stop the others | `several_plugins_are_saved_in_an_order_that_works`, `closing_asks_which_changed_plugins_to_save` |
| A plugin that needs an unsaved plugin | **Save** with only one ticked | Its master is new and not saved | Refused, and names the plugin to save first | `unsaved_plugins_that_need_each_other_are_saved_and_dropped_in_order` |
| The file was changed by another program | **Save** | Changed plugin, and the file differs from when it was read | Refused. The file and the edits are kept | `a_changed_plugin_is_saved_with_a_backup` |
| No place for the backup | **Save** | The backup folder cannot be used | Refused. The file is not touched | `refuses_without_touching_the_plugin`, `saving_over_the_original_needs_confirmation_and_clears_its_drafts` |
| The plugin file is read-only | **Save** | Read-only file | Refused. The file is not touched | `refuses_without_touching_the_plugin` |
| Close with unsaved changes | Close the window | Changed plugin | Asks first. **Cancel** keeps the app open, **Close without saving** leaves the file, **Save and close** writes it | `closing_with_unsaved_changes_asks_first`, `closing_without_saving_leaves_the_file`, `saving_while_closing_writes_the_change` |
| Save a copy elsewhere | **Changes** tab, **Save a copy elsewhere** | Changed plugin | The copy has the change. The plugin in Data does not | `a_changed_copy_is_written_to_another_folder` |
| Discard changes | **Changes** tab, or the right-click menu | Changed plugin | The changes are gone and the file is the same | `changes_are_listed_taken_back_and_discarded` |
| The game's own plugins | Any | `Skyrim.esm` or another game file | Can be read, but not changed or saved | `game_files_are_never_changed_or_written`, `a_plugin_of_the_game_cannot_be_typed_into` |
| A master is missing | **Save** | Changed or new plugin whose master is not in Data | The window names the master. Saving again works. A master that disappears while the window is open is named first, and nothing is written | `a_missing_master_is_named_before_saving`, `a_missing_master_is_named_for_new_plugins_and_plugins_with_copies`, `only_masters_that_are_nowhere_are_missing` |
| A changed link to a missing master | **Save** | A link changed to a record of a master that is not in Data any more | Refused with the reason. The file and the edit are kept | `a_changed_link_to_a_missing_master_is_not_saved` |
| A master is missing for a copy elsewhere | **Changes** tab, **Save a copy elsewhere** | The same | Named before the folder is chosen. When it disappears after that, nothing is written | `a_missing_master_is_named_before_writing_a_copy_elsewhere` |
| The result is above 64 MiB | **Save**, or **Preview** of a copy | A plugin just below 64 MiB | Refused with the reason. The file and the edits are kept. Exactly 64 MiB works | `an_edit_that_makes_a_plugin_too_large_is_not_saved`, `a_copy_that_makes_a_plugin_too_large_is_refused` |
| The saved file is damaged while it is replaced | **Save** | The file differs right after it was written | The message says where the backup is | none: the code does this, but no test makes it happen |

## Backups

| Feature | Where to find it | What you need first | Expected result | Test |
|---|---|---|---|---|
| Backups are kept | `%LOCALAPPDATA%\SESPstudio\backups` | A saved plugin | Every save adds one. None is overwritten, also within the same moment | `backups_are_never_overwritten` |
| Find backups | Right-click the plugin, **Restore a backup** | At least one save | Only backups of this plugin, newest first | `backups_are_found_by_name_newest_first` |
| See what restoring changes | The right side of that window | A backup that differs | Only the values that differ, with now and after | `change_a_weight_save_it_and_restore_the_backup`, `only_the_values_that_differ_are_listed` |
| Restore a backup | **Restore** | A backup that differs | The old content comes back as one unsaved step. Undo brings the edits back. The file changes only when saving | `a_backup_is_restored_as_a_step_that_can_be_undone`, `a_backup_is_restored_from_the_plugin_menu` |
| A backup that cannot be used | **Restore a backup** | A damaged backup, or a missing master | Refused with the reason. Nothing changes | `a_backup_is_restored_as_a_step_that_can_be_undone`, `a_backup_is_restored_from_the_plugin_menu` |
| Restore while the edits are too large to save | **Restore a backup** | Edits that would make the plugin larger than 64 MiB | Works, and replaces those edits | `an_edit_that_makes_a_plugin_too_large_is_not_saved` |
| A backup folder that is a link to another place | **Save** | The folder was replaced by a link | Refused. Nothing is written there | `a_backup_folder_that_leads_elsewhere_is_refused` |

`a_backup_folder_that_leads_elsewhere_is_refused` runs on Linux only, so this is not checked on Windows.

## Copying

| Feature | Where to find it | What you need first | Expected result | Test |
|---|---|---|---|---|
| Copy an outfit into a new plugin | Right-click an armor, **Copy as new record into**, a new plugin, **Also copy linked records** | Armor with an addon and textures | The new armor uses the new addon, and that uses the new textures. The source file is the same | `copy_a_dress_with_what_it_uses_into_a_new_plugin`, `a_whole_outfit_becomes_a_new_plugin_without_its_source` |
| Copy inside one plugin | The same, **This plugin** | Loaded plugin | New FormIDs. The originals keep their links | `copies_inside_one_plugin_link_to_each_other_and_leave_the_originals` |
| Copy into another loaded plugin | The same, another plugin | Two loaded plugins | Needed masters are added. Links in the copies and in the old records still name the same records | `an_existing_plugin_gains_groups_masters_and_translated_links` |
| Copy as override | Right-click, **Copy as override into** | Two loaded plugins, or a new one | The record keeps its FormID identity and EditorID | `an_override_goes_into_a_loaded_plugin`, `overrides_keep_their_identity_in_a_new_plugin` |
| An override that exists already | The same | The destination has this record | Refused. The existing record is not replaced | `overrides_join_an_existing_plugin_once` |
| Names that are taken or not allowed | The names in the copy window | Any copy | Refused, with the reason at the name | `several_records_are_copied_in_their_own_window`, `bad_names_selections_and_destinations_are_refused` |
| Linked records that cannot be copied | **Also copy linked records** | A linked record without an EditorID, or two with one FormID | Listed with the reason and left out | `linked_records_that_cannot_be_copied_are_explained` |
| Fields the app cannot check | Preview of the copy | A record with such a field, for example a script | Refused for another plugin. Named in the preview for the same plugin | `unverified_fields_block_other_plugins_and_are_reported_inside_one` |
| Unsaved changes are copied too | Any copy | Changed source or destination | The copy has the changed values. No edit is lost | `copies_include_edits_and_undo_brings_everything_back`, `a_copy_never_drops_edits_it_does_not_contain` |
| Undo a copy | Undo, or **History** | A copy that is not saved | The copy is gone, and the edits it took in are edits again | `copying_into_an_existing_plugin_is_undone_and_saved_in_the_session`, `copies_include_edits_and_undo_brings_everything_back` |
| Light plugin with no room left | Any copy into it | All FormIDs of a light plugin are used | Refused. No FormID is used twice | `a_light_plugin_with_a_counter_above_its_range_can_be_copied_into` |

## Approving AI suggestions

| Feature | Where to find it | What you need first | Expected result | Test |
|---|---|---|---|---|
| Access is off until allowed | **AI access** in the title bar | App just started | An AI app gets no answer until it is turned on. Then it sees only loaded plugins | `ai_access_is_off_until_allowed_and_only_lists_what_is_loaded` |
| Suggestions wait | **Review suggestions** | AI access on, one suggestion | Nothing changes until **Approve** | `an_ai_app_suggests_and_the_user_decides`, `suggested_changes_wait_until_the_user_approves_them` |
| Approve | **Approve**, **Approve all** | Waiting suggestions | They become unsaved changes that can be undone. The file is the same | `an_ai_app_suggests_and_the_user_decides`, `every_kind_of_value_is_checked_approved_and_undone` |
| Reject or decide later | **Reject**, **Reject all**, **Decide later** | Waiting suggestions | Rejected ones change nothing. The others keep waiting | `a_changed_texture_entry_is_listed_and_suggestions_are_rejected`, `suggested_changes_wait_until_the_user_approves_them` |
| The value changed after the suggestion | **Approve** | The user edited the same value meanwhile | Not applied. The window shows the new situation | `a_value_that_changed_after_the_suggestion_is_not_overwritten` |
| Suggestions that are wrong | Asked by the AI app | AI access on | Refused with what to do instead | `wrong_changes_are_refused_with_what_to_do`, `wrong_copies_are_refused_with_what_to_do` |
| Approve a suggested copy | **Approve** | A waiting copy | The records are added without writing a file, and can be edited and undone | `a_copy_into_a_new_plugin_is_checked_approved_edited_and_undone`, `suggested_copies_are_made_in_order_and_undone` |
| The copy would bring other records than shown | **Approve** | The source changed after the suggestion | Not made. The window shows the new situation | `wrong_copies_are_refused_with_what_to_do` |
| The copy has a new warning | **Approve** | A warning appeared after the suggestion was shown | The user is asked again | none: the app does not do this yet |
| Too many suggestions | Asked by the AI app | The list is full | Refused. Those that wait are kept | `the_inbox_is_limited` |
