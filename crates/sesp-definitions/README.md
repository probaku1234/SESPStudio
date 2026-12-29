# sesp-definitions

What SESPStudio knows about each Skyrim SE record type: its subrecords, their byte
layouts, which values may be edited, which bytes are links, and how they are grouped.
It is data plus the few lookups over it. It reads no files and has no dependencies.

## License

The files in this folder are under the Mozilla Public License 2.0
(<https://mozilla.org/MPL/2.0/>), so that definitions from SSEEdit (xEdit,
<https://github.com/TES5Edit/TES5Edit>, MPL-2.0) can be ported here. Keep the notice at
the top of each source file. Whoever gets a build of SESPStudio must be able to get this
folder's source and be told how. The rest of the project is not affected.

The entries in `src/skyrim.rs` were written for this project and checked against
SSEEdit's Skyrim definitions; editing and link handling rely on them.

`src/ported.rs` is converted from `Core/wbDefinitionsTES5.pas` and
`Core/wbDefinitionsCommon.pas` of SSEEdit, whose authors hold the rights to the
definitions (branch `dev-4.1.6`, commit `08aa6f98890a411cdb3a542ba76a00232fb2c22b`).
It is only used to show records, including how their subrecords are grouped into lists. To make it again, put those two files in a folder and
run, from this folder:

    python3 -I tools/port.py <that folder> <commit> src/ported.rs

The same run writes `src/condition_table.rs`: the condition functions and the names of
the values they take. `src/conditions.rs` reads a condition's bytes with it, following
SSEEdit's rules.

## Adding a type

Add a `Record` to `RECORDS` in `src/skyrim.rs`. Give a subrecord a `Data` value that says
what its bytes are. Set `complete` only when every link in the record is described:
copying and master cleaning rely on it and refuse anything they cannot account for.
