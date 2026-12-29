# Roadmap

Deliver vertical slices with tests, coverage and benchmarks from the first milestone. Do not treat the dates or budgets as estimates of feature parity.

| Milestone | Deliverables | Exit criteria |
|---|---|---|
| 0. Proof of concept | Cargo workspace; GPUI window; launch through MO2; discover virtual Data and profile; read a test plugin; verify output, mapping and rename behavior; baseline IPC | Confirm real Windows/MO2 access and safe disposable write behavior, pick pinned dependencies, document unresolved risks. |
| 1. Plugin discovery and format | Header-only scan, master DAG, checkbox selection, low-level reader/writer scaffolding | Correct required master selection, parse fixture headers/groups/subrecords, malformed input tests, quality gates. |
| 2. Explorer and indexing | Lazy record decode scaffolding, virtualized GPUI tree, FormID/EditorID search, cancellation | Large fixture browsing responsive; no unnecessary full decoding; index correctness and benchmarks. |
| 3. Schema and references | Core Skyrim field schemas, FormKey, resolver and reference visitors, completeness tracking | Typed fields validate against fixtures/xEdit; unknown data preserved and global incomplete operations blocked. |
| 4. Read-only MCP | Shared workspace, local authenticated IPC, rmcp stdio bridge, search/inspect/reference queries | Agent outside MO2 reads the exact current editor session without duplicate engine or file access; session/auth/IPC tests. |
| 5. Editing and copy | Workspace commands, allocation policies, transactional cursor, cross-plugin copies, new plugin, writer, validation, backups | Copy/edit round trips on disposable plugins, collision/exhaustion tests, explicit safe save, no unresolved known corruption risks. |
| 6. AI review | Proposed changes, before/after, review and approval, stale revisions, undo and redo | Rejected plans leave bytes and cursor unchanged; accepted plans only modify workspace until approved save. |
| 7. Clean masters | Reference-aware remove and remap, plan and report | Differential tests against xEdit; correct dependencies and stable identities; refuse incomplete reference graph. |
| 8. ESL support completion | Eligibility check, runtime/header-aware compaction, dependency and asset warnings, light flag | Tested full and light rule paths, dependents mapped for supported scope, explicit blockers for unknown references/external assets. |
| 9. Release hardening | Windows CI, fuzz/round-trip, benchmarks, MO2 smoke test, documentation | All agreed quality gates and target-platform acceptance checks pass; report measurable outcomes, limitations and performance. |

ESL-aware reading and ID allocation start in early milestones; advanced compaction is intentionally staged later. Transaction primitives should precede mutation, even though the complete AI review UI follows. Use xEdit as a test oracle, not a runtime requirement. Add fixture/schema types incrementally; comprehensive master cleaning and compaction are not release-ready merely because selected record editing works.

## Version 0.1 (agreed 2026-12-25)

The outfit MVP is close to done. The user agreed on these steps for the first release:

1. **Logs and developer mode** (implemented, awaits Windows checks): a log file with a size limit, crash details, and a panel with the log, load times and memory use.
2. **Languages** (built 2026-12-26, Korean wording accepted by the user): English and Korean, with one file per language, English as the fallback, a Language setting that follows Windows at first, and a test that compares the files. Record types, field codes, EditorIDs, paths, logs and answers to AI apps stay in English. Status texts must then be logged in English too.
3. **A shared way to describe records** (built 2026-12-26): a new type is mostly data, in the `sesp-definitions` crate. The license was checked and the user chose to port SSEEdit's definitions there under MPL-2.0. A release must include that folder's source and say so. The project's own license is MIT (chosen 2026-12-29). Conditions on form version or on another value are left for step 4.
4. **Show all record types** that SSEEdit knows, with named fields and links, compared with SSEEdit. Read names from string files (built 2026-12-26). Show the names of linked records (built 2026-12-26). Show conditions with their function and values (built 2026-12-26). Group the parts of quests, scenes, packages and races (built 2026-12-26). Group cells and placed objects in the record list as SSEEdit does (built 2026-12-26); dialogue responses under topics are not yet grouped. Built 2026-12-26: names and simple values of all 134 types are shown, without editing. Still open: layouts that depend on the version or on another value; the comparison with SSEEdit.
5. **Edit the common types**, one at a time as the user picks them. Weapons are built (2026-12-26); the user confirmed the edited values in SSEEdit and in the game. Recipes are built (2026-12-26); and the user confirmed a saved recipe in SSEEdit and in the game. Outfits are built (2026-12-26); the user confirmed a changed outfit in SSEEdit and in the game. Head parts are built (2026-12-26); the user confirmed field changes in SSEEdit and in the game. The user also confirmed adding and removing extra parts in SSEEdit and in the game. NPCs come in three stages: name, stats and flags (built 2026-12-26, and confirmed by the user in SSEEdit and in the game), then appearance (built 2026-12-26, confirmed by the user 2026-12-27), then inventory, spells and factions (built 2026-12-27, confirmed by the user in SSEEdit and in the game). Editing names in Korean is part of this: the user saw a UTF-8 name display correctly in the game, and typing it was built on 2026-12-27 and confirmed by the user.

Armor and armor addons: link fields, adding missing links, addon and extra race lists and icon paths were built on 2026-12-27. The user confirmed them in SSEEdit and in game.
6. **Release**: a zip file, a short user guide, known limits and the license files (MIT in `LICENSE`, chosen 2026-12-29).

UI improvements happen along the way. Editing every type, and editing string files, come after 0.1.

## First session prompt

Read AGENTS.md, README.md and all docs. Review the agreed scope and unresolved decisions. Propose a minimal Milestone 0 implementation plan, including Windows/MO2 proof-of-concept steps, Cargo workspace setup, quality gates, and acceptance tests. Do not build the entire editor in one task.

## Status

Milestone 0 has started: a Rust workspace, a read-only TES4 record-header reader, and an experimental GPUI directory probe exist. Synthetic unit tests cover header fields, truncation, invalid signatures and directory probe behavior. The user confirmed that the probe sees virtual Data files and the profile plugin list through MO2. The reader does not validate whole plugins. GPUI 0.2.2 is pinned for the prototype; 0.3.0 failed to compile with installed Rust 1.95 due to an unstable library feature. The workspace coverage gate currently fails; see TESTING.md. No milestone is complete. IPC transport, output behavior, record schema scope and exact engine compatibility require real testing.

The probe reads bounded TES4 payloads and displays master counts via the service layer; the user confirmed master counts, full-list scrolling, selection, select all/none, list filters, filename search and background discovery against their MO2 profile. Names that are not UTF-8 are rejected until their handling is verified. Extended-size subrecords are handled and malformed markers rejected. A selection service computes dependency closure and rejects missing, duplicate and cyclic names. Discovery and profile interpretation now live in the service layer. The UI displays direct reasons a master is required; MO2 verification of that display is pending. The complete selection UI remains unfinished.

The user confirmed the required-by display. No-argument startup checks the Windows registry in the background and asks for confirmation of a single validated game directory before scanning; an explicit Data path still takes precedence. The user reported a different registry installation than the active MO2 profile and confirmed the session-only directory picker works through MO2. An isolated local IPC experiment is tested, but is not integrated: secure discovery and secret delivery remain open.

Read-only structural indexing of a selected plugin is available as a bounded, cancellable preview. It validates record/group boundaries without decoding fields and reports counts; the user confirmed this works through MO2. A new virtualized browser groups indexed records by signature and shows raw file-relative IDs, offsets and flags; MO2 verification of the browser is pending. The initial desktop still lacks the complete editor and has not met the workspace coverage gate.

The user confirmed the record browser. A chosen Data directory is now saved to an app-owned settings file after a successful scan and restored on later no-argument launches. This preference is global across profiles; an explicit Data path overrides it. The user verified the save/relaunch behavior through MO2.

The Data-directory preference was verified across a restart. The user verified the read-only, on-demand EditorID view. A virtualized list of subrecord signatures and sizes is available for individual records; the user verified that list and navigation through MO2. The user verified the raw-byte preview. Pagination now allows browsing the full subrecord in bounded pages; the user verified byte paging through MO2. Exact indexed raw FormID search within the current record type is available; the user verified this search through MO2. The user verified the TES4 HEDR fields. The user verified the TES4 text view. The user verified ARMO DATA value/weight and DNAM armor rating. The user verified WEAP DATA value, weight and damage. WEAP DNAM speed and reach are available read-only, pending MO2 testing; the remaining DNAM structure is not validated. TES4 text encodings beyond ASCII are not guessed.

HEDR layout follows the xEdit [common definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsCommon.pas) and [TES4 record format reference](https://esp-parser.readthedocs.io/en/latest/_modules/esp_parser/records/_tes4.html). No header is modified.

TES4 CNAM, SNAM and MAST names follow the [plugin-header format reference](https://esp-parser.readthedocs.io/en/latest/_modules/esp_parser/records/_tes4.html).

The armor DATA and DNAM layout follows the [xEdit Skyrim definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas).

Weapon DATA follows the [xEdit Skyrim weapon definition](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L10201-L10205).

The WEAP DNAM prefix follows [xEdit’s Skyrim weapon definition](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L10206-L10210).

A compiled-in declarative numeric schema registry now drives the desktop typed views for TES4, ARMO and WEAP, and adds MISC DATA value/weight. Unknown or partial data remains explicitly identified. Schema-driven editing, reference resolution, localized strings and more complex layouts are not implemented; The user verified the schema path and MISC view through MO2. TES4 text and TXST texture paths now use bounded ASCII schemas; The user verified TXST and migrated TES4 text through MO2. The user verified TXST and HDPT flags and the HDPT type enumeration. The user verified COBJ ingredient/output/workbench fields. Reference display now maps known raw file-relative IDs to the source header master slot and local object ID; it does not check target existence, runtime IDs or overrides, and the user verified that mapping through MO2.

TXST texture slot names follow the [xEdit Skyrim TXST definition](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L5046-L5058).

The COBJ definitions follow [xEdit Skyrim constructible object and inventory definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L8007-L8015). This is display only, not reference coverage or FormID resolution.

File-relative master index interpretation follows the [plugin file ordering reference](https://stepmodifications.org/wiki/Guide%3APlugins_Files). The master list is reread on the selected record’s open file and metadata changes during the read are reported; metadata is not a cryptographic snapshot or a substitute for validating target records.

ARMA DNAM now displays priorities, slider flags, detection sound, and weapon adjustment; RNAM and NAM0/NAM1 show raw references and header-slot mappings. The layout follows [xEdit Skyrim ARMA definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L4015-L4048). Other ARMA fields remain raw; MO2 validation of the new views is pending.

Plugin inspection now offers an Inspect action on each explicit or required plugin, retaining the selection and opening one plugin at a time. Automated synthetic tests verify the inspected plugin, record source and required-master behavior; the user verified the new action through MO2. Further record-type schemas are deferred.

A bounded background EditorID substring search is available within the current record type, with cancellation and explicit reporting of skipped records or limits. It searches ASCII only, scans at most 100,000 records and returns at most 10,000 matches. The user verified EditorID search through MO2; the user verified bounded EditorID previews. The user verified plugin-wide EditorID search. The user verified exact plugin-wide raw FormID lookup; the user verified bounded selected-plugin EditorID search. The user verified continuation across plugin batches (up to 32 plugins, 100,000 records and 10,000 matches per batch; explicit selections first). The user verified continuation within a partially searched plugin; changed file metadata invalidates that continuation.

Known schema references can be followed to a uniquely found record in the originating selected or required plugin. The source is rechecked, target indexing runs in the background, and missing, ambiguous, invalid or incompletely searched targets are refused. Overrides and runtime IDs are not resolved. The user verified reference navigation through MO2; the user also verified the one-step return to the source record. The source snapshot retains at most one previous index and record payload and is discarded on selection changes.

The user verified the read-only cross-plugin matching-record browser and raw subrecord comparison. It uses file-relative origin and object ID, reports signature collisions and incomplete searches, retains the source for navigation, and makes no winning-override or semantic-equality claim. It covers at most 2,048 plugins, 10,000 hits and 4,096 compared subrecords.

The user verified the session-only EditorID draft workflow: preview, approve in memory, review, undo/redo, and discard. It revalidates source snapshots and prevents closing or switching directories with draft history. EditorID searches, record inspection and raw-byte comparisons include validated session drafts; original file values can also be viewed. The user verified an EditorID-only exported copy in SSEEdit; no overwrite, collision analysis, external-reference updates or replacement save is implemented.

The user verified schema-driven numeric drafts for existing ARMO/MISC value and weight, WEAP value/weight/damage, and ARMO armor rating, including exported numeric values in SSEEdit. Numeric inputs are finite and nonnegative; armor rating is quantized to hundredths. Unknown fields and unmodified subrecord bytes are preserved. Other types and field editing remain deferred.

The user verified text draft editing and copy export for existing TES4 author/description and TXST texture paths in SSEEdit. Text is bounded to 255 ASCII bytes, descriptions may include line breaks, and texture paths are not validated against assets. Missing text subrecords and master names cannot be edited.

The user verified draft-aware EditorID searches and undo/redo. Drafts are revalidated against their source; changing workspace revision invalidates prior search results, comparison results and continuation cursors. The user verified draft-aware record inspection and comparisons, including toggling back to original values. A new on-demand side-by-side view of supported decoded fields is ready for MO2 testing; unsupported layouts and raw FormIDs remain explicitly identified.

## Current product direction

The agreed outfit-creation MVP and broad long-term SSEEdit compatibility goal are defined in [MVP.md](MVP.md). Where older proposals in this document differ, the MVP direction takes precedence. The UI mockup is a design prototype, not implemented application behavior.

The first GPUI editor redesign slice adds a persistent explorer alongside record browsing and inspection. It lists selected plugins and required masters, record types and raw FormIDs in virtualized lists. Plugin switching still indexes one plugin at a time, and the existing inspector remains in place. This is an incremental implementation, not the completed mockup. MO2 visual and interaction testing is pending.

The user verified the persistent explorer and plugin, type and record navigation. The next inspector slice shows supported decoded fields directly in visible subrecord rows, using validated session draft values or the original view. Unknown and invalid layouts remain identifiable and accessible as raw bytes. This is not yet the complete hierarchical field editor in the mockup and requires MO2 visual testing.

The user verified the decoded subrecord summaries. A new compact field overview now appears next to the explorer when a record is opened, and selecting a row opens the existing detailed editor and raw bytes. The overview offers draft/original switching, matching-record search and draft review. It remains a partial implementation of the approved mockup and needs Windows/MO2 layout and navigation verification.

The user verified the compact field inspector. Outfit model-path drafts now support existing ARMO world model paths and ARMA world and first-person model paths, with existing review and new-copy export. The paths are not checked for asset existence and associated model data is preserved unchanged. MO2 and SSEEdit testing is pending. The layouts follow [xEdit Skyrim definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas).

The user verified model path edits and exported copies in SSEEdit. Existing eight-byte ARMO/ARMA BOD2 fields now display body slots and armor type and allow previewing slot changes through the existing draft and export workflow. BODT body slots and armor type are edited the same way (2026-12-27, user-confirmed). This feature awaits MO2 and SSEEdit validation. Field layouts and default slot labels follow [xEdit Skyrim definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas); slot names can vary by race or mod.

Texture sets (2026-12-27): empty texture slots can be filled and decal data edited. A filled slot is user-confirmed in SSEEdit and in game (2026-12-27).

UI before 0.1 (2026-12-27): the record fields can be filtered by name and value, as in SSEEdit (awaits the user's check on Windows). Link rows open a dropdown of every allowed record, as in SSEEdit (same). The app's commands are in a menu bar, with the frequent ones in a toolbar (same). Undo and redo have shortcuts, and shortcuts can be changed in Settings (same). The record's tabs show their counts (same).

The user verified body-slot edits and exported copies in SSEEdit. A background path check now checks a displayed model or texture path against loose files under the selected Data directory. Archives are not checked, and redirected or inaccessible paths are reported as not checked. Autocomplete and archive checks remain future work; MO2 verification is pending.

The user verified loose-file checks and requested that unsuccessful checks never block editing. Path suggestions now search one typed loose directory on demand, with bounded results and no archive search. Both checks and suggestions remain advisory. MO2 testing is pending.

The user verified loose path suggestions. Armor type on existing ARMO/ARMA BOD2 and selected ARMA DNAM fields can now be edited in session drafts and exported as new copies. Other flag bits and unknown bytes are preserved. This workflow requires MO2 and SSEEdit testing. Field layouts follow [xEdit Skyrim definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas).

The user verified armor-type and armor-addon edits and exported copies in SSEEdit. Non-localized ARMO FULL names can now be viewed and edited in session drafts, with explicit refusal for localized string-table IDs. The localization flag is part of the revalidated plugin context. MO2 and SSEEdit testing is pending. The encoding distinction follows the [plugin format reference](https://baddogskyrim.github.io/BethesdaLibrary/file-formats/plugins/).

The user verified non-localized armor display-name editing and export in SSEEdit. The inspector now offers direct navigation for known references and recognizes ARMO armature, race and template references and ARMA additional races. These links are read-only and check expected target types. MO2 testing is pending. Layouts follow [xEdit Skyrim definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas). Copy-as-new and destination FormID allocation remain unimplemented.

The user verified outfit reference navigation. A first same-plugin copy-as-new workflow now prepares a separate copy of the original plugin with one new ARMO, ARMA or TXST record and a unique EditorID. The source header, count, next object ID, group, source bytes and chosen destination are checked. The copy retains existing references and cannot include active session drafts. It does not yet create an independent plugin or copy across plugins. MO2 and SSEEdit verification is pending.

The user verified same-plugin record copying and export in SSEEdit. The next slice creates a new ordinary or ESL-flagged ESP containing one supported outfit record, retaining the source and its masters in reference-slot order. Unknown subrecords, alternate textures and localized source plugins are refused until their handling is verified. This is not independent plugin creation or copying into an existing destination. MO2 and SSEEdit testing is pending.

The user verified copying a record into a new plugin in SSEEdit. Cross-plugin copying now also validates and preserves ARMO and ARMA alternate-texture arrays; a compact read-only preview shows their first two entries. Linked texture records and assets are not copied, and alternate-texture editing is not yet implemented. The user verified alternate-texture preservation in SSEEdit. The array layout follows [xEdit’s Skyrim definitions](https://raw.githubusercontent.com/TES5Edit/TES5Edit/dev-4.1.6/Core/wbDefinitionsTES5.pas) and [shared alternate-texture definition](https://raw.githubusercontent.com/TES5Edit/TES5Edit/dev-4.1.6/Core/wbDefinitionsCommon.pas).

Texture-set flag editing adds controls for the three known TXST DNAM flags, preserving unknown bits through reviewed, undoable drafts and copy export. This slice awaits manual verification and does not yet provide reference editing or copy into an existing destination.

First reference-editing slice: existing outfit reference fields can be changed using an eight-digit file-relative FormID in an existing source/master slot. Type, unique origin and presence are checked before preview, application and export. Searchable target selection, new master additions and alternate-texture references remain future work. MO2/SSEEdit verification is pending.

The user verified outfit reference edits and exported copies in SSEEdit. A bounded EditorID picker now suggests correctly typed originating records from the source and existing masters and converts them to file-relative slots; selection enters the existing reviewed reference-draft workflow. Display-name/FormID search, new-master additions and alternate-texture link editing remain future work. Manual MO2 verification of the picker is pending.

The user verified the EditorID reference picker. A first cross-plugin copy into an existing destination now produces a separately saved destination copy; it requires the source masters and source plugin as a matching destination master prefix and does not remap references or add masters. Both inputs are rechecked before writing. MO2 and SSEEdit verification of this workflow is pending.

The user verified copying into an existing destination in SSEEdit. That workflow now supports different existing destination master slots by translating all verified references in supported outfit records; the preview lists slot changes. Adding masters and unknown reference layouts remain unsupported. MO2 and SSEEdit verification of translation is pending.

The user verified slot translation in SSEEdit. The existing-destination copy workflow can now propose adding missing masters for destinations with complete supported outfit-record and header coverage; it shifts the destination self slot and translates known references while preserving object IDs. The preview lists additions and slot changes. Unsupported records, header fields, nested groups and invalid dependency order block the operation. MO2 and SSEEdit verification is pending.

The user verified missing-master addition in SSEEdit. Existing alternate-texture entries can now be edited using reviewed session drafts, including 3D names, indices and texture-set references with a picker. The existing subrecord must be nonempty and at most 256 bytes. Adding/removing entries and adding masters through reference edits remain future work. MO2 and SSEEdit verification is pending. The structure follows [xEdit’s alternate-texture definition](https://raw.githubusercontent.com/TES5Edit/TES5Edit/dev-4.1.6/Core/wbDefinitionsCommon.pas).

The user verified alternate-texture field edits and exported copies in SSEEdit. Existing alternate-texture arrays now support reviewed addition and removal, including adding to an empty array; newly chosen texture targets are revalidated even when the final entry count is unchanged. Creating absent subrecords remains unsupported. MO2/SSEEdit verification of structural edits is pending.

The user verified alternate-texture entry addition and removal in SSEEdit. Work on creating a missing alternate-texture subrecord has started in the format and service layers. The draft workflow, export integration, and desktop controls are not implemented, so this capability is not yet available for manual testing.

A missing alternate-texture subrecord can now be created through session drafts, export and desktop controls. Manual Windows/MO2 and SSEEdit verification is pending; showing the drafted list in record comparison remains outstanding.

Object bounds, armor description and keyword add/remove drafts, reference search by name and FormID, and unused master cleanup for fully covered outfit plugins, are implemented with synthetic tests. Manual Windows/MO2 and SSEEdit verification is pending.

Saving over an existing plugin with a verified backup is implemented and awaits Windows, MO2 and SSEEdit verification. Restoring and pruning backups are not implemented.
