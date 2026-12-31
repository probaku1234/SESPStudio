# Requirements

## Confirmed direction

- Name: SESPstudio. Repository: sespstudio.
- Rust native desktop app with GPUI; Windows-first, Skyrim SE/AE.
- Purpose: commonly used editing tasks first, starting with outfits ([MVP.md](MVP.md)), and broad SSEEdit compatibility in the long term. AI can assist real modding via MCP.
- MO2 launch workflow, plugin selection by checkbox, familiar record browsing and editing.
- Extensive unit/integration tests and coverage strictly above 95%; cargo-nextest plus coverage instrumentation.
- Performance is a foundational requirement.
- AI changes must be visible before being applied.

## Functional scope

| ID | Requirement | Acceptance criteria |
|---|---|---|
| F01 | MO2 startup | Launch executable through MO2; discover plugins visible in its virtual Data directory and current profile order; show active and inactive visible plugins. |
| F02 | Selection | Search/filter plugins, select all/none, select targets by checkbox, recursively include required masters, distinguish explicit/dependency selections, reject missing masters and cycles. Selection never changes MO2 activation/order. |
| F03 | Parse | Read ESP, ESM and ESL (including ESL-flagged ESP); identify headers, groups, records, subrecords, compression, flags and dependencies. Unsupported data remains intact. |
| F04 | Browse | Tree/list grouped by plugin and record type; find FormID, EditorID, filename; reveal linked records, headers and typed fields. |
| F05 | Edit and save | Edit supported fields with validation, preserve unrecognized bytes, stage changes, validate and save explicitly to an identified destination; offer backup; reload output. |
| F06 | Copy as new | Duplicate a record within or across plugins; allocate a new collision-free destination FormID, allow EditorID selection, add required masters and remap references, update group/header metadata; distinguish from override. |
| F07 | Create plugin | Create a valid target plugin for copies, with selected supported extension/flags and required masters. |
| F08 | FormID management | Resolve internal file-relative IDs and load-order display IDs including ESL; maintain stable internal identities and a next-object-ID cursor; handle collisions, exhaustion, transaction rollback and batch allocations. |
| F09 | Clean masters | Find genuinely unused masters, show plan, remove only confirmed unused entries and remap all affected references; retain transitive requirements; block if uncertain. Never simply delete MAST entries. |
| F10 | ESL | Inspect existing light plugins; check eligibility; support traditional and extended rules when compatible; compact new records and remap references; report dependents and external asset/save risks; set ESL flag as a distinct validated operation. |
| F11 | AI/MCP | Expose structured read and proposed mutation tools; share loaded workspace with desktop; stage changes and show before/after diffs, new records, dependencies, remapped IDs, warnings. Approve/reject before applying and explicitly save. |
| F12 | Recovery | Undo/redo and transaction rollback; optimistic revision checks; backups; do not overwrite externally changed files. |
| F13 | Performance | Indexed lookup, lazy decoding, virtualized tree/table, bounded cache, responsive background processing, repeatable benchmarks; see [TESTING.md](TESTING.md). |

## Links must be known first

An operation that needs every link of a plugin, such as removing masters or changing FormIDs, must
refuse to run until all links of the affected plugins are known. Showing a record type does not mean that its links are known.

## ESL / allocation details

- File extension alone is not sufficient to determine light status; use flags and Skyrim rules.
- Object ID allocation starts from HEDR Next Object ID, checks actual occupied and reserved IDs, wraps within the legal range or reports exhaustion.
- Respect traditional light allocation range 0x800..=0xFFF and, where allowed, extended 0x001..=0xFFF. Validate header version, runtime profile and master conditions. Do not treat extended rules as universally available.
- Allocate for the destination plugin rather than copying source FormIDs. Overrides retain their source identity and are not new IDs.
- Compaction changes IDs; identify dependent plugins, FaceGen, voices, external configurations and existing saves. Do not claim arbitrary external references have been repaired. Require a deliberate confirmation and refuse unsafe or incomplete plans.

## Non-goals for initial release

Version 0.1 shows every record type that SSEEdit knows, edits the common ones, and has English and Korean texts; see [ROADMAP.md](ROADMAP.md). Not planned for it: full xEdit feature parity, conflict-resolution UI, ITM/UDR auto-cleaning, LOD generation, Pascal scripting, other Bethesda games, Skyrim VR, save editing, remote distribution, and automatic rewriting of external assets. No integrated LLM provider is required: MCP clients provide AI.

## Open decisions

- Which Skyrim runtime versions are supported
- The performance budgets in [TESTING.md](TESTING.md), which are not yet checked against real use
- Saved plugin selections, and changing many records at once
- A dark theme
