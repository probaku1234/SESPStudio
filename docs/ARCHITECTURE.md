# Architecture

How the code is built up. Rules for working on it are in [AGENTS.md](../AGENTS.md), and what works
today is in [SUPPORT_STATUS.md](SUPPORT_STATUS.md).

Diagrams of all crates, and one for each, are described in [architecture/source/](architecture/source/). Update them when the
parts of a crate or the arrows between them change. [archify](https://github.com/tt-a1i/archify) makes the pages to look at. They
are large, so git ignores them:

```sh
archify render architecture docs/architecture/source/index.json docs/architecture/index.html --repo-root .
```

`code-atlas.config.json` is for archify's code analysis, which shows every file and dependency.

## One shared workspace

MO2 starts the desktop app. That process sees the virtual Data directory and holds the loaded plugins,
the unsaved changes and their history. The window and the AI connection use the same services. A program
outside MO2 never loads or changes the files itself.

```mermaid
flowchart TD
  AI[External AI / MCP client] --> BR[Local stdio MCP bridge]
  BR --> IPC[Local authenticated IPC]
  subgraph MO2[MO2-launched desktop process]
    UI[GPUI] --> S[Application services]
    IPC --> S
    S --> W[Session: plugins, edits, history]
    W --> F[Binary reader / writer]
    W --> D[Schema decoder / references]
    F --> V[Virtual Data directory]
  end
```

## Crates

| Crate | Does |
| --- | --- |
| `sesp-format` | Headers, groups, records, subrecords, compression, rewriting, string files, archives |
| `sesp-definitions` | Descriptions of record types. Data only, under MPL-2.0 |
| `sesp-schema` | Decodes and encodes subrecords with those descriptions, and finds their links |
| `sesp-service` | Plugin list, session, edits, copying, masters, saving, backups, search, questions of AI apps, logs |
| `sesp-ipc` | Local, authenticated connection between the app and the helper |
| `sesp-mcp` | The helper `sespstudio-mcp`: an MCP server that passes questions on |
| `sesp-desktop` | The GPUI window |

Dependencies point from the window and the helper toward the services, and from there to schema and format.
`sesp-mcp` knows only `sesp-ipc`. There are no cycles.

## Principles

- File-relative FormIDs, load-order FormIDs and the identity of a record (owning plugin and object ID) are
  three different things. Never infer load order from the first digits.
- Read a plugin's structure first. Decode fields and unpack records only when they are needed.
- The window's thread never waits for reading, unpacking or saving. Long work shows progress and can be stopped.
- Unchanged records keep their bytes. Unknown data, field order and unknown flag bits are kept.
- Never look for FormIDs by scanning bytes. A link counts only when the description says that it is one.
- A change of a whole plugin needs all of its links to be known, and is refused otherwise.
- Every limit that cuts a result short is shown to the user.
- Do not map writable source files into memory, and do not assume how MO2 handles renames.

## Record descriptions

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

Sizes that depend on the record version, and layouts that depend on another value, cannot be described yet.
Keyword lists, alternate textures and a few header and outfit views have their own code.
Where the descriptions come from is in the [README of the crate](../crates/sesp-definitions/README.md).

## String files

String files of localized plugins are parsed in `sesp-format` (`strings.rs`), together with a small reader for one uncompressed file of a version 105 archive (`bsa.rs`). `sesp-service/src/string_files.rs` decides which file is used and keeps the tables in memory. The desktop only chooses the language. Archives are opened read-only, and file names are built only from plain plugin names.

## From a change to a saved file

Prepare, check, preview, apply to the session, save. A plan or edit remembers what it was made from. When that
has changed, it is refused and has to be made again. Changes that belong together are applied together. Applying never writes a file.

### Edits

`DraftWorkspace` holds the unsaved edits and the history, under one revision number. Every edit keeps the
original bytes and is checked against the file when it is applied, shown and saved. Search, the record view and the comparison
read a snapshot of the edits. A new revision makes their results outdated.

### Session plugins

`sesp-service::session` holds the content of plugins that are new or changed in this session, keyed by Data directory and name. `open_plugin` returns that content when there is some, so inspection, search, copying and drafts need no special case; only saving reads the file itself, through `open_plugin_file`. Content changes only through `DraftWorkspace::apply_plan`, which checks that everything a plan was made from is still current and records one undoable step next to the edits. That step keeps the earlier content and the edits it took over, so undo restores both; the steps kept for undo are limited to 512 MiB. Plans are made from the current content plus the edits, passed as `SessionEdits`. `save_plugins` saves several, a new plugin before the ones that need it as a master, and returns one result for each; it uses `save_session_plugin`, which also saves plugins that only have edits. That is the only function that writes such a plugin, with a backup when the file exists, and leaves the session untouched until the write has succeeded.

### Copies and new FormIDs

A copy takes the destination's next object ID from its header, checks which IDs are used, stays inside the range of a
light plugin, and reports when none is left. IDs are reserved in the plan and take effect with it. Links are translated into the
destination's master slots, and needed masters are added.

### Saving

The sources are checked, and the old file is backed up and the backup read again. The new file is then written
beside the old one and checked, the sources are checked once more, and the new file is renamed into place. Several plugins are saved one after the other, not as one step.

**Save a copy elsewhere** writes a plugin that only has edits to a folder outside Data, and never replaces a file.

### Backups

`draft_export::backups` lists the files that saving kept, reads and checks one, and compares it with the current content and its edits (`prepare_restore`). `backups::values` lists the values that differ inside a changed record; links are compared by owner and object ID, so another master order is not a change. `backups::unsaved` uses the same comparison to tell which fields of an open record differ from the plugin's file; the desktop reads it once for each record and state of the plugin. `DraftWorkspace::apply_restore` puts it into the session as a plugin step whose edits are replaced instead of included. It never writes a file. The desktop shows local times with `chrono`, which was already part of the build through `gpui-component`.

### Plugins of the game

`game_files::check_can_change` is called by every proposal, by `change_plugin`, which all changes of whole plugins go through, and by every function that prepares or writes a plugin file. The window hides the commands, but does not decide.

## Several open plugins

The desktop works on one plugin at a time. `views/trees.rs` keeps the index, names and folding of the others that are open in the record list, and swaps them when a record there is clicked. They are read again when their session content changes, or on a click when the file's size or time differs. Their indexes stay in memory until the plugin is deselected or the Data directory changes.

## AI access

The desktop starts `sesp_ipc::Server` only while the user allows it. It listens on IPv4 loopback with a new random secret and leaves the port and secret in the user's local app data; HMAC-SHA256 challenge-response authenticates both directions, and frames are limited to 1 MiB. `sesp-mcp` builds `sespstudio-mcp`, a stdio server on the official `rmcp` library that supports both MCP generations (initialize handshake and per-request metadata). It passes each question on over a new connection and has no plugin access of its own. Answers come from a copy of what the window shows, on a separate thread. The remaining limit is that any process of the same Windows user can read the secret; see [AI_ACCESS.md](AI_ACCESS.md).

### Questions about records

`sesp-service::query::Reader` answers from a `View`: the Data directory, the loaded plugin names and a copy of the session edits. A plugin with edits is read as saving would write it, so every kind of edit is covered without rules of its own. Indexes, and names by record type, are kept per plugin until its file, session content or edits change, or it is unloaded. The desktop replaces the `View` when something changes; answers run on up to eight threads and never use the window's thread. Names of record types and fields are in `sesp-service::labels`, which the window uses too.

### Suggested changes

`query::suggest::Checker` turns a change that names a record, field and value into the same proposals as the editor, and applies it to a `DraftWorkspace::trial`, a copy of the session edits. Checking throws the trial away. Approving makes a new one, compares each result with what the user saw, and `DraftWorkspace::apply_approved` takes its steps over if the session is still at the same revision. `Inbox` holds what waits and what was decided. The thread that answers AI apps can only add to the inbox; approving starts in the window.

### Suggested copies

`query::suggest::Checker::check_copy` uses `prepare_records_copy` and `prepare_records_override`, like the copy window, and drops the plan. `approve_copy` prepares it again and refuses it if the records, names, links or added masters are not what the user saw; other FormIDs are allowed, since an earlier copy can have taken them. The window applies approved suggestions in order: values that follow each other in one go, each copy alone through `DraftWorkspace::apply_plan`, and every step starts from the session that the one before it left.

### Reaching the app

The app holds a shared lock on `running.lock` for as long as it runs, and the helper tries the exclusive one, so a crash needs no cleaning up. The helper opens that file only for reading, because Windows gives packaged apps a private copy of files in local app data that they open for writing. `Server::start` refuses to replace another app that still answers.

## Logs

`sesp-service::logs` holds the one log of the program: a file that is turned over at 2 MB with three older ones kept, the last 500 entries in memory, and how often and how long each kind of work took. Service functions measure themselves with `logs::timer`, so work for AI apps is measured too. Logging never fails for its caller; when the file cannot be written, writing ends and only memory is used. The desktop starts it, adds the local time and a panic hook, and logs what it shows to the user in one place (`sync_log`). `sesp-ipc` has no log of its own: `Server::start_noting` tells the app about callers that got no answer. The user's folder is written as `~`. Requests are logged by tool, plugin and FormID, never with the access key. Memory use is read with `memory-stats`.

## Comparing records

The comparison keeps the opened record and one other. Subrecords are matched by signature and position, and their
fields are decoded one row at a time. FormIDs are compared as stored, so different master slots can
show as differences. Missing, unknown, invalid and partly known layouts are named as such.
