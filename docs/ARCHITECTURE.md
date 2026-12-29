# Architecture (proposed)

## Shared workspace

MO2 starts sespstudio.exe. The process sees the virtual Data directory and owns the selected plugin session, indices, edit journal and approved save path. Desktop GPUI actions and a local IPC adapter call the same application service. An external stdio MCP bridge (sespstudio-mcp) forwards structured calls to that running session; do not separately load and mutate the same files from a process outside MO2. Prefer authenticated local named pipes or a loopback-only authenticated endpoint; choose after proof of concept.

AI access (2026-12-25): the desktop starts `sesp_ipc::Server` only while the user allows it. It listens on IPv4 loopback with a new random secret and leaves the port and secret in the user's local app data; HMAC-SHA256 challenge-response authenticates both directions, and frames are limited to 1 MiB. `sesp-mcp` builds `sespstudio-mcp`, a stdio server on the official `rmcp` library that supports both MCP generations (initialize handshake and per-request metadata). It passes each question on over a new connection and has no plugin access of its own. Answers come from a copy of what the window shows, on a separate thread. The remaining limit is that any process of the same Windows user can read the secret; see [AI_ACCESS.md](AI_ACCESS.md).

```mermaid
flowchart TD
  AI[External AI / MCP client] --> BR[Local stdio MCP bridge]
  BR --> IPC[Local authenticated IPC]
  subgraph MO2[MO2-launched desktop process]
    UI[GPUI] --> S[Application services]
    IPC --> S
    S --> W[Shared workspace and transactions]
    W --> E[Plugin engine]
    E --> F[Binary reader / writer]
    E --> D[Schema decoder / references]
    F --> V[Virtual Data directory]
  end
```

## Candidate Cargo workspace

```
crates/
  sesp-format/     # headers, groups, records, subrecords, compression, byte I/O
  sesp-definitions/ # record descriptions (data, MPL-2.0)
  sesp-schema/     # decoding, encoding, reference visitors
  sesp-engine/     # plugin state, FormKeys, allocation, master/ESL operations
  sesp-service/    # workspace, commands, plans, transactions, validation, saves
  sesp-desktop/    # GPUI, platform discovery, local endpoint
  sesp-mcp/        # rmcp stdio adapter and local bridge
schemas/skyrim/
tests/fixtures/
benches/
docs/
```

Keep dependency arrows pointing from UI/MCP to services to engine to format/schema; schema may depend on shared format primitives. Avoid cyclic dependencies and an overly granular crate split before need is established.

## Data model and performance

MO2 discovery research: when launched through MO2, Skyrim SE's profile `plugins.txt` can be mapped to the game's local-app-data plugin-list path by USVFS. xEdit enumerates virtual Data files, reads the configured plugin list, and combines its order and activation markers with official masters, Creation Club entries, master classification and dependencies. See [xEdit load-order implementation](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbLoadOrder.pas) and [MO2's Skyrim SE profile mappings](https://github.com/ModOrganizer2/modorganizer-game_skyrimSE/blob/3512bdb0f4b12b3a2215394f6b7b383dd7f6b1c8/src/gameskyrimse.cpp#L272-L282). Verify actual mapping and selected profile when launched through MO2; do not assume the normal on-disk file outside MO2 represents that profile. The current optional `loadorder.txt` argument is only a probe and does not reproduce xEdit's full ordering or runtime indexes.

- Stable FormKey = canonical plugin identity + local object ID. Keep raw file-relative IDs, session/display IDs and FormKey separate. Full/light slot assignment follows game/session rules; never infer load order from numeric prefixes.
- Lightweight index stores signature, offsets, sizes, flags and record identity. Build file/group structure first; decode fields and decompress record contents lazily. EditorID indexing may require reading/decompressing records; build progressively, track completeness and do not silently omit matches.
- File source abstraction: buffered read baseline; benchmark memory mapping via memmap2 under MO2/USVFS. Do not map writable source files or assume rename/replace operations follow MO2 policy.
- Use bounded caches for decoded records/strings; account for memory of mappings and indices; preserve unmodified byte ranges. Dirty records/groups rebuild with correct sizes and metadata. A master remap can dirty many records even when no UI field was edited.
- Use parallel file/header parsing, decompression and reference indexing where independent (Rayon candidate). Merge deterministically; serialize mutations through one workspace revision owner. GPUI thread never blocks on scans, decompression or saves; show progress and support cancellation.
- Maintain reference coverage/status and reverse index. Complete analysis is required before global transformations. Unknown subrecords, conditional unions and embedded references can invalidate completeness; never infer FormIDs by scanning arbitrary 4-byte values.
- Schema-driven definitions with arrays, flags, conditions, versioned layouts and custom callbacks. RON/Serde is a candidate, not a commitment. Preserve field order, unknown spans and binary precision. Validate against xEdit and fixtures.

## FormID services

Allocator: per-plugin legal range policy, occupancy, HEDR cursor, collision search, wrap and explicit exhaustion. Reserve within transaction; reject releases reservation; commit records and cursor together. A 4096-bit (512-byte) bitmap is a candidate for light plugin occupancy. Avoid blindly reusing removed IDs if dependencies or saves may refer to them.

Resolver: file-relative master/self mapping, full/light runtime/session translation, stable identity. Remapper: traverse verified reference fields, record identities and group labels, update master ordering and metadata. Keep identity of overrides intact. Compactor: builds explicit old-to-new mapping for plugin-owned new records only, checks dependent scope and external risks; never auto-compacts just to set a flag.

## Commands, transactions and save

Plan -> validate -> preview -> approve/reject -> commit workspace revision -> explicit save. Plans carry base revision and affected records/files; stale or conflicting plans must be rebuilt. Group dependent changes atomically; individual approval only if the resulting plan remains valid. Undo/redo journals include header/master/allocator changes and indices. Disk save is separate from application of a change. Stage output, reparse and validate, back up original, detect external changes, then replace via verified MO2-compatible behavior. Multi-file failure recovery must be explicit; do not imply atomic cross-file replacement without proof.

## MCP interfaces (candidate names)

Read: get_workspace, list_plugins, get_plugin_info, list_record_types, search_records (paginated), get_record, get_references, list_masters, check_esl_compatibility.
Proposals: create_plugin, update_record, copy_record_as_new, clean_masters, compact_form_ids, set_esl_flag. Each returns a proposed change identifier and structured diff, diagnostics, dependencies and blockers. validate_plugin and get_change_plan support review. Approval and persistent save remain under user control in desktop; MCP cannot bypass the approval boundary. Tool schema should use stable FormKey, bounded parameters and workspace revision. Local session only; no arbitrary filesystem tools, command execution or network service exposure.

## Candidate dependencies and source research

- GPUI (pin compatible version; GPUI Kit optional); rmcp; Tokio for IPC; Rayon; nom or binrw (choose after benchmark); flate2; memmap2; serde/RON; thiserror/tracing.
- xEdit source branch inspected: dev-4.1.6, subject to change. [Core](https://github.com/TES5Edit/TES5Edit/tree/dev-4.1.6/Core) includes wbDefinitionsTES5.pas, wbDefinitionsCommon.pas, wbInterface.pas, wbImplementation.pas, wbLoadOrder.pas. [NewFormID](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbImplementation.pas#L11882-L11974) confirms HEDR cursor, module-specific mask, legal lower range, occupied-ID checks, wrap and exhaustion. Our transactional reservation is a proposed enhancement.
- [xEdit load order/module selection](https://tes5edit.github.io/whatsnew) and [master cleaning](https://tes5edit.github.io/docs/7-mod-cleaning-and-error-checking.html).
- [esplugin](https://github.com/Ortham/esplugin) and [libloadorder](https://github.com/Ortham/libloadorder) may inform parsing/profile behavior, not comprehensive editing solutions. [Mutagen](https://github.com/Mutagen-Modding/Mutagen) is a C# reference.
- [ESL runtime compatibility](https://dyndolod.info/Messages/Invalid-Object-ID); [BEES](https://www.nexusmods.com/skyrimspecialedition/mods/106441). Verify exact allocation constraints in game and xEdit; do not assume header upgrade alone is safe.
- Evaluate licensing before incorporating source: xEdit MPL-2.0; esplugin/libloadorder and Mutagen GPL-3.0 in inspected metadata. Original UI, no borrowed assets. Confirm licenses at the pinned commits.

## Current schema decoder

String files of localized plugins are parsed in `sesp-format` (`strings.rs`), together with a small reader for one uncompressed file of a version 105 archive (`bsa.rs`). `sesp-service/src/string_files.rs` decides which file is used and keeps the tables in memory. The desktop only chooses the language. Archives are opened read-only, and file names are built only from plain plugin names.

The `sesp-definitions` crate holds the compiled-in Skyrim SE/AE record descriptions (`src/skyrim.rs`); `sesp-schema` reads and narrowly edits subrecords as described there. It currently covers TES4/HEDR, ARMO/DATA and DNAM, selected ARMA/DNAM fields and references, WEAP/DATA and the DNAM prefix, MISC/DATA, TES4 header text, TXST texture paths/flags, HDPT flags/type, and selected COBJ ingredient, output and workbench fields. The service exposes the decoded values to the UI. Unknown layouts return no decoded value; partial layouts explicitly say so. Identified COBJ references include raw file-relative IDs and a source-header master-slot mapping. This mapping does not check whether the target exists, resolve overrides or runtime IDs, or imply complete reference coverage. This initial implementation supports editing explicitly approved numeric fields in ARMO/MISC DATA, WEAP DATA and ARMO DNAM, and bounded ASCII text in existing TES4 author/description and TXST texture subrecords. It does not support external schema files, localized string tables, conditional layouts, general arrays, full reference coverage or general-purpose schema serialization. Text decoding is limited to bounded ASCII NUL-terminated strings; unknown flag bits and enum values are exposed numerically. Existing format-layer typed readers remain as independent synthetic test comparisons; the desktop numeric display uses the schema path.

### One description per record type (version 0.1, step 3)

A record type has a name and its subrecords. Each subrecord says what its bytes are
(values at fixed places, text, a string-table string, one link, a list of links,
alternate textures, no links, or unknown), its shown name, the record type its links
must point to, and for each value whether it may be changed. Subrecords that belong
together are a group, which may repeat and may be nested; `arrange` sorts a record's
subrecords into these groups. The decoder, the editing rules, the link search, the
names, the path file kinds and the model/alternate texture pairing all read this one
description. `complete` marks the record types whose links are all described (ARMO,
ARMA, TXST); copying and cleaning refuse anything else.
A `Choice` member means that one of several parts stands there, such as a quest alias
being a reference or a location alias. `arrange` follows the members in the order of the
definition, so a subrecord listed at several places is told apart by where it stands.

The plugin index also keeps where each cell's children group (type 6) starts and ends,
so that `group_labels` can say which cell holds a placed record.

`InspectionSummary::tree` (`sesp-service/src/hierarchy.rs`) follows the file's groups to say which records stand inside which cell and world. It holds positions only, no names; the explorer draws it and reads names (`row_labels`) for the rows that are opened. Frontends do not read group types themselves.

There are two sets of descriptions. The entries in `skyrim.rs` were written for this
project; editing, copying, cleaning and the link search use only them. The entries in
`ported.rs` are converted from SSEEdit by `tools/port.py` and are for showing only:
`shown`, `name` and `title` fall back to them where `skyrim.rs` says nothing. Their
values are locked, they give no link offsets, bytes that do not fit them stay
undecoded, and their decoding is always marked partial, because a layout that depends
on a version describes only its start. `ported.rs` is generated; change the converter,
not the file.

Not yet moved or used: the desktop screens do not show groups yet; keyword editing,
alternate texture editing and a few header and outfit views keep their own code. Sizes
that depend on the form version, and layouts that depend on another value, cannot be
described yet; step 4 needs both.

`sesp-definitions` is under MPL-2.0 (see its README) so that SSEEdit's definitions can
be ported into it. Nothing has been ported yet.

## Limited draft copy export

Approved session EditorID, supported numeric and supported text drafts can be prepared as a bounded in-memory copy of one plugin (64 MiB source limit). The serializer rewrites the selected records, adjusts enclosing group sizes, preserves unrelated record bytes, handles compressed and extended subrecords, and structurally reparses its output. The service stores the source snapshot and checks it byte-for-byte before and after writing a staged file; it verifies staged bytes and publishes with no-clobber semantics only after explicit destination confirmation. The destination must use the same plugin filename and resolve outside the game Data directory. This is not a replacement save, full semantic validation, external reference analysis, or proof of MO2 filesystem behavior. The user verified EditorID and numeric copies in SSEEdit; text output, broad xEdit differential tests and disposable MO2 end-to-end filesystem tests remain outstanding.

## Draft-aware EditorID search

Background EditorID searches use an immutable snapshot of the session EditorID drafts and revision. They revalidate each relevant source record and master list, substitute approved session values when matching, mark drafted matches, and refuse stale drafts rather than silently returning file values. Selected-plugin continuation cursors are bound to the workspace revision; draft changes invalidate cached results. Raw bytes and record comparisons can display validated session overlays.

## Draft-aware inspection and comparison

Record inspection overlays validated session draft bytes on the loaded record and can show original bytes instead. Comparison takes a bounded snapshot of the workspace, rereads each record and validates draft source identities and original bytes before overlaying either side. A workspace revision change invalidates comparison results. Comparisons remain raw byte comparisons, so different master-slot encodings can appear as differences; no semantic conflict analysis is implied. The user verified these views through MO2.

## On-demand decoded field comparison

The comparison retains the validated source record snapshot (at most 16 MiB decoded) and already-retained target snapshot. Selecting a subrecord decodes only that row using the existing schemas and the validated session overlays from the same comparison revision. The UI aligns supported field names and reports absent, unsupported, invalid and partial layouts. Numeric and text decoded values are compared; FormIDs remain raw file-relative values, and signatures that differ are displayed separately. Unknown data and unexamined bytes are not inferred to be semantically equal. This view requires MO2 testing.

## Current product direction

The agreed outfit-creation MVP and broad long-term SSEEdit compatibility goal are defined in [MVP.md](MVP.md). Where older proposals in this document differ, the MVP direction takes precedence. The UI mockup is a design prototype, not implemented application behavior.

Session plugins (2026-12-25): `sesp-service::session` holds the content of plugins that are new or changed in this session, keyed by Data directory and name. `open_plugin` returns that content when there is some, so inspection, search, copying and drafts need no special case; only saving reads the file itself, through `open_plugin_file`. Content changes only through `DraftWorkspace::apply_plan`, which checks that everything a plan was made from is still current and records one undoable step next to the edits. That step keeps the earlier content and the edits it took over, so undo restores both; the steps kept for undo are limited to 512 MiB. Plans are made from the current content plus the edits, passed as `SessionEdits`. `save_plugins` saves several, a new plugin before the ones that need it as a master, and returns one result for each; it uses `save_session_plugin`, which also saves plugins that only have edits. That is the only function that writes such a plugin, with a backup when the file exists, and leaves the session untouched until the write has succeeded.

Open plugins (2026-12-25): the desktop works on one plugin at a time. `views/trees.rs` keeps the index, names and folding of the others that are open in the record list, and swaps them when a record there is clicked. They are read again when their session content changes, or on a click when the file's size or time differs. Their indexes stay in memory until the plugin is deselected or the Data directory changes.

Logs (2026-12-25): `sesp-service::logs` holds the one log of the program: a file that is turned over at 2 MB with three older ones kept, the last 500 entries in memory, and how often and how long each kind of work took. Service functions measure themselves with `logs::timer`, so work for AI apps is measured too. Logging never fails for its caller; when the file cannot be written, writing ends and only memory is used. The desktop starts it, adds the local time and a panic hook, and logs what it shows to the user in one place (`sync_log`). `sesp-ipc` has no log of its own: `Server::start_noting` tells the app about callers that got no answer. The user's folder is written as `~`. Requests are logged by tool, plugin and FormID, never with the access key. Memory use is read with `memory-stats`.

Backups (2026-12-25): `draft_export::backups` lists the files that saving kept, reads and checks one, and compares it with the current content and its edits (`prepare_restore`). `backups::values` lists the values that differ inside a changed record; links are compared by owner and object ID, so another master order is not a change. `backups::unsaved` uses the same comparison to tell which fields of an open record differ from the plugin's file; the desktop reads it once for each record and state of the plugin. `DraftWorkspace::apply_restore` puts it into the session as a plugin step whose edits are replaced instead of included. It never writes a file. The desktop shows local times with `chrono`, which was already part of the build through `gpui-component`.

Questions about records (2026-12-25): `sesp-service::query::Reader` answers from a `View`: the Data directory, the loaded plugin names and a copy of the session edits. A plugin with edits is read as saving would write it, so every kind of edit is covered without rules of its own. Indexes, and names by record type, are kept per plugin until its file, session content or edits change, or it is unloaded. The desktop replaces the `View` when something changes; answers run on up to eight threads and never use the window's thread. Names of record types and fields moved to `sesp-service::labels`, which the window uses too.

Suggested changes (2026-12-25): `query::suggest::Checker` turns a change that names a record, field and value into the same proposals as the editor, and applies it to a `DraftWorkspace::trial`, a copy of the session edits. Checking throws the trial away. Approving makes a new one, compares each result with what the user saw, and `DraftWorkspace::apply_approved` takes its steps over if the session is still at the same revision. `Inbox` holds what waits and what was decided. The thread that answers AI apps can only add to the inbox; approving starts in the window.

Plugins of the game: `game_files::check_can_change` is called by every proposal, by `change_plugin`, which all changes of whole plugins go through, and by every function that prepares or writes a plugin file. The window hides the commands, but does not decide.

Suggested copies (2026-12-25): `query::suggest::Checker::check_copy` uses `prepare_records_copy` and `prepare_records_override`, like the copy window, and drops the plan. `approve_copy` prepares it again and refuses it if the records, names, links or added masters are not what the user saw; other FormIDs are allowed, since an earlier copy can have taken them. The window applies approved suggestions in order: values that follow each other in one go, each copy alone through `DraftWorkspace::apply_plan`, and every step starts from the session that the one before it left.

Reaching the app (2026-12-25): the app holds a shared lock on `running.lock` for as long as it runs, and the helper tries the exclusive one, so a crash needs no cleaning up. The helper opens that file only for reading, because Windows gives packaged apps a private copy of files in local app data that they open for writing. `Server::start` refuses to replace another app that still answers.
