# Outfit creation MVP

SESPstudio aims for broad Skyrim SSEEdit record and feature compatibility. Outfit creation is the first complete workflow. SSEEdit is a behavioral reference, and the UI should retain its familiar plugin tree and hierarchical field inspector while using an original presentation.

## Progress snapshot — 2026-12-24

The outfit-creation MVP is **in progress**. Individual workflows have been verified, but the complete create-edit-clean-save workflow and its MCP integration have not been demonstrated end to end. The items below summarize current state; the detailed support and test records remain in [SUPPORT_STATUS.md](SUPPORT_STATUS.md) and [TESTING.md](TESTING.md).

| Delivery step | Status | Evidence and remaining work |
| --- | --- | --- |
| 1. UI mockup | Reviewed | The user approved the mockup. The GPUI application now follows its layout; see UI_DESIGN.md for the differences. The user verified the new layout on 2026-12-24. |
| 2. Explorer and inspector | Partially implemented | Plugin selection, required masters, a persistent explorer, record navigation and a compact inspector have been user-verified. The record now shows as an SSEEdit-style field tree with resizable panels, and the explorer shows each record's in-game name (awaiting manual verification); text, numbers, file paths and single references are now typed or picked directly in their row with path completion and file symbols, other fields use the panel below it, and there are Referenced by, Changes and History tabs (awaiting manual verification). |
| 3. Outfit fields and editing assistance | Partially implemented | Selected ARMO, ARMA and TXST fields, paths, body slots, references and alternate-texture entries can be edited as reviewed drafts, and a missing alternate-texture list can be created from a model field (manual verification pending). Object bounds (ARMO, TXST), the non-localized armor description and adding or removing armor keywords are implemented and await manual verification. The user verified many edits and exports in SSEEdit, including adding and removing entries in existing alternate-texture arrays. Screenshot field coverage is incomplete; record comparison does not yet show a newly drafted list. Loose-file checks and path suggestions are advisory and do not search archives. The reference picker searches EditorIDs, FormIDs and, outside localized plugins, armor and race names (awaiting manual verification). Records without an existing keyword list cannot gain one, and the last keyword cannot be removed. |
| 4. Copying, plugin creation and masters | Partially implemented | The user verified copying supported records into new and existing plugins, reference-slot translation, and adding missing masters in SSEEdit. Operations are limited to supported layouts and produce separate output; Unused masters can be checked and removed in a separate copy when every record has verified reference coverage (awaiting manual verification). Several records can be copied at once with the links between them kept (awaiting manual verification); linked armor addons and texture sets of the same plugin can be added automatically, and records can be copied as overrides (both awaiting manual verification). New and changed plugins stay in the plugin list, editable and undoable, until they are saved. |
| 5. Save and MCP proposals | Partially implemented | Reviewed session drafts, undo/redo, source revalidation and validated new-copy export exist. One window saves all changed plugins, replacing files after a verified backup (awaiting manual verification). Backups can be compared and restored from the plugin menu (awaiting manual verification). An AI app can search and read the loaded plugins, with unsaved changes, through a local MCP helper. The user verified the connection with MO2 and Claude Desktop; searching and reading work there with the real Skyrim.esm. It can suggest changes of values, which the user approves or rejects in a review window; the user verified this on Windows, except saving such a change. It can also suggest copies of records into loaded or new plugins. On 2026-12-25 the user approved a suggested new light plugin with an armor, its addon and its texture set, saved it through MO2, and SSEEdit found no errors in it and showed the links, and the user confirmed that it works in the game. Plugins of the game cannot be changed by anyone. |
| 6. End-to-end acceptance | Outstanding | The user verified multiple individual MO2 and SSEEdit workflows. The complete outfit workflow still needs validation in MO2, SSEEdit and Skyrim using disposable data. |

**Current development slice:** version 0.1, see [ROADMAP.md](ROADMAP.md): logs and developer mode are implemented and await a check on Windows. Before that: the restore window lists which values change, after the end-to-end tests of the window, and clearer messages when the AI helper cannot reach the app. The messages, restoring backups, replacing existing files from the save window and closing with unsaved changes, copying into existing plugins without writing a file until saving, saving over the original with a backup, unused master cleanup, reference search by name and FormID, and object bounds, armor description and keyword editing await manual verification. Session drafts, undo/redo, export and desktop controls are implemented with synthetic tests. It is ready for manual Windows/MO2 and SSEEdit testing.

**Quality gates:** on Linux (Rust 1.97), 385 nextest tests passed with two skipped, and formatting, Clippy and doctests passed. Coverage is 95.58% of lines and 95.19% of functions, which meets the workspace gate; the proposed gates for single crates are not all met. Windows build, manifest check, MO2 and SSEEdit checks for this change have not been run. See [TESTING.md](TESTING.md) for details.

After the outfit MVP, the long-term goal remains broad SSEEdit record and feature support; the MVP does not imply coverage of all record types, conflict resolution or ESL compaction.

## Workflow

Launch through MO2, select visible plugins and required masters, load records, copy ARMO, ARMA and TXST records as new into an existing or new plugin, edit fields and links, review changes, analyze and clean unused masters, and explicitly save. Users may copy incrementally and keep the original plugin as a master while references still require it. Verify output in SSEEdit and Skyrim on disposable fixtures.

## Field scope

The screenshots establish the MVP baseline. ARMO includes record header, EDID, OBND, FULL, model paths and alternate textures, BOD2, RNAM, keywords, DESC, armature references, DATA and DNAM. ARMA includes header, EDID, BOD2, RNAM, DNAM, male and female world and first-person models, alternate textures with shape name, TXST reference and index, and additional races. TXST includes header, EDID, OBND, texture paths and flags. TES4 supports plugin metadata and masters. RACE and KYWD require reference lookup. Confirm exact variants and format rules against xEdit before implementation. Preserve unknown data and expose unsupported fields clearly.

## Copy, masters and output

Support new records in existing destinations and new ESP and ESL-flagged ESP destinations. Assign valid collision-free IDs, add required masters, preserve references and remap them when the user chooses copied records. Master cleaning requires complete reference coverage for the affected plugin, reports blockers, previews changes and never silently removes dependencies. ESL conversion and compaction of existing plugins remain separate future features. Explicit save must validate output and handle backups and external changes safely. Asset paths do not copy meshes or textures.

## MCP

MCP is part of the MVP. Read-only inspection and bounded edit proposals use the same workspace as the desktop. Proposed changes require user review and approval before application, and disk saving remains explicit. The connection is described in [AI_ACCESS.md](AI_ACCESS.md). Proposals of values, copies and new plugins exist with review.

## Delivery and acceptance

1. Review the interactive UI mockup with the user.
2. Implement a persistent plugin tree and field inspector on shared services.
3. Implement and test the screenshot fields and reference-aware editing.
4. Implement safe plugin creation, copying, ID allocation and master handling.
5. Implement validated save and MCP proposals.
6. Verify the full workflow through MO2, SSEEdit and Skyrim on authorized disposable data.

Extensive tests, coverage gates and performance checks in TESTING.md apply throughout. No milestone is complete merely because a mockup exists. Full record compatibility, full conflict resolution, mesh editing and ESL compaction are longer-term goals.

## Editing assistance

The MVP includes path autocomplete and validation for outfit model and texture fields, searchable reference selection by EditorID, name or FormID, body-slot controls, and field-specific validation. Users may enter a path before the asset exists. Asset checks must distinguish found, not found in the locations checked, and not checked, including when archive or MO2 visibility is incomplete. Suggestions and scans must remain responsive. Batch replacement and automatic repairs can follow the MVP.
