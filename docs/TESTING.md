# Testing and performance

## Mandatory standards

Extensive unit and integration tests; regression tests for all fixes. Use cargo-nextest and cargo-llvm-cov. Coverage strictly above 95% for line and function coverage (function and per-core-crate gates are proposed additional safeguards from planning); enforce the workspace threshold and each core crate. A high percentage does not guarantee format correctness. Do not weaken tests, remove assertions, or exclude production code to satisfy coverage. GUI, OS-specific and integration code must be tested using appropriate harnesses; track any unavoidable platform limitations explicitly rather than silently lowering the goal.

## Commands

Install the tools once, then run the checks:

```sh
rustup component add llvm-tools-preview
cargo install cargo-nextest --locked
cargo install cargo-llvm-cov --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo nextest run --workspace --all-features
cargo test --workspace --doc --all-features
cargo llvm-cov nextest --workspace --all-features --fail-under-lines 95.01 --fail-under-functions 95.01
cargo llvm-cov nextest --workspace --all-features --html
./scripts/check-windows-manifest.ps1
```

The manifest check runs after building `sesp-desktop` on Windows and requires the Windows SDK manifest tool. It checks the built executable for the Common Controls v6 activation required by the GPUI Windows backend.

95.01 is a practical minimum strictly greater than 95.00. Check crate-level gates via per-package coverage runs or aggregate JSON by package; workspace aggregate alone is insufficient. Nextest does not run doctests; use separate command. If coverage of doctests is required, merge coverage according to [nextest docs](https://nexte.st/docs/integrations/test-coverage/) and [llvm-cov](https://github.com/taiki-e/cargo-llvm-cov). Validate feature combinations rather than blindly enabling incompatible features.

## Automatic checks on GitHub

`.github/workflows/checks.yml` runs for every pull request, for every change to `main`, and before a release is built. On Windows: Clippy, all tests with coverage, and doc tests.
On Linux, because it is quicker: formatting, and the script below. It shows every failing test, not only the first.

It does not check coverage for each crate, or the test that opens the real window. It cannot check anything in the game, in SSEEdit
or through MO2.

`.github/workflows/release.yml` builds the release zip and checks the program's manifest. It also runs, without making a release,
for a pull request that changes the packaging. [CONTRIBUTING.md](../CONTRIBUTING.md#make-a-release) says how to use it.

`rust-toolchain.toml` fixes the Rust version for GitHub and for every PC. When changing it, run Clippy first and change the version in README.md.

## Which tests cover what

[FEATURE_MAP.md](FEATURE_MAP.md) says what a feature should do and names the tests that prove it.
[TEST_SCENARIOS.md](TEST_SCENARIOS.md) lists every test, and the steps and checks of the user stories. A script makes that list from the test code:

```sh
python scripts/test_scenarios.py          # write the list, and check the feature map
python scripts/test_scenarios.py --check  # write nothing, and fail when the list is out of date
python scripts/test_scenarios_test.py     # test the script itself
```

It fails when the feature map names a test that does not exist. It only reports features without a test and tests
that never run on Windows. It cannot tell whether a named test really proves the feature: read the test before adding it to the map.

## Required test matrix

| Layer | Scenarios |
|---|---|
| Binary parser | Header/size/offset overflow, truncation, nested GRUP, XXXX extended sizes, compressed corruption/size limits, unknown records, versions, strings and flags. |
| Writer | Unmodified byte-identical round trip when supported; changed record semantic round trip; metadata, order, compression, unknown bytes, validation and failure recovery. |
| Schema | Types, arrays, nested unions, localized strings, version conditions, unknown fields, reference visitor coverage. |
| FormID allocator | Legacy/extended/full boundaries, cursor stale/out of range, collision, wrap, exhaustion, reserved/null IDs, overrides, batch unique IDs, transaction rollback, concurrent proposals. |
| Resolver/remapper | Full/light identity, relative master indices, missing/cyclic dependencies, override identity, group labels, nested references, stale revision and unknown-field blockers. |
| Copy/create | Within/cross plugin copies, independent identity, add required masters, reference translation, new plugin metadata and failure rollback. |
| Clean masters | Unused vs used, transitive dependencies, self/master index changes, nested links, unchanged stable identity, unknown-reference refusal. |
| ESL | Eligible vs incompatible, traditional/extended runtime and header cases, local ID capacity, existing light plugins, new records vs overrides, dependent reference rewrites, external risks, flag validation. |
| Service | Stale plans, dependent selection, commit/reject/undo/redo, cancellation, multi-file save failure, file changed externally, explicit backup and save permission. |
| MCP/IPC | Schema validation, paginated output, invalid IDs/paths, unavailable session, auth, concurrent proposals, approval gate, no unapproved persistent writes. |
| GPUI/MO2 | Selection closure, missing masters, filtering, large lists, cancellation, review diff, save target; actual Windows MO2 profile fixture with read/write/rename tests in disposable output. |

Use proptest for ID rules, inverse mappings and binary structures; cargo-fuzz for malformed parser input with bounds on sizes/decompression; Criterion for performance. Differential tests compare equivalent workflows with pinned xEdit on authorized disposable plugins, comparing semantic fields, master order, identities and references rather than assuming identical bytes for modified records. Keep golden fixtures synthetic or authorized; do not commit game assets.

## Performance plan

Provisional budgets, not measured promises:

| Metric | Target |
|---|---|
| Application launch | < 2 s |
| Selection window, 2,000 visible plugins | < 3 s |
| Indexed FormID lookup | < 10 ms |
| Indexed EditorID query | < 100 ms |
| Cached record selection | < 50 ms |
| Scrolling | 60 FPS+ |
| Index-only memory | < 100 MB per 1M records, excluding mappings, decoded cache and other memory |
| Long-running jobs | UI remains responsive; display progress and cancellation |

Benchmark cold/warm startup, header scans, index creation, search, decode, reference scanning, clean masters/compaction, save and scrolling. Track wall/CPU time, peak RSS/working set, allocations, and p50/p95 latency; distinguish mapped file pages from heap. Compare buffered I/O and memory mapping under actual MO2; virtualized UI needs a Windows benchmark. Workloads: one armor mod with masters, Skyrim + official DLC (authorized local read-only/copies), synthetic 500+ and 2,000+ plugin sets. Baseline on recorded hardware, profile hot paths, report regressions and revisit provisional budgets when real data arrives.

Measured values are in [research/performance.md](research/performance.md). Benchmarks are in the `benches` folder of each crate:
`cargo bench -p sesp-service --bench query`.

## End-to-end tests of the window

`crates/sesp-desktop/src/views/tests/e2e.rs` has user stories, such as changing a weight, saving it and restoring the backup. They run with the other tests, in a simulated window that opens nothing on the screen. Each story starts the app like the real program, with its own Data folder and settings, and uses only the mouse and the keyboard. Results are checked in the files.

A step finds what it clicks by name: `app.click("save-all")`, `app.click("record Outfit.esp Dress")`, `app.edit("Weight", "2.5")`. It fails when that is not on the screen or is outside the window, and a covered button does not get the click. Names come from the IDs of elements made with `kit::named`, `btn`, `primary` or `menu_item`; other elements get one with `debug_selector(|| on_screen(...))`. GPUI keeps names of elements that are gone, so `ON_SCREEN` holds those of the current frame.

These tests do not show whether the window looks right. Native file dialogs for folders cannot be simulated in GPUI 0.2.2.

`tests/real_app.rs` starts the real program, sees through the AI connection that it runs, ends it and sees that it is gone. It opens a window, so it only runs on request: `cargo test -p sesp-desktop --test real_app -- --ignored`.

## Languages

Tests check that every sentence marked in the code is in each language file with the same places; a locale picks its language; shown texts are logged in English; a user story switches to Korean and back through Settings. Each test has its own language, so tests do not disturb each other, and they run in English unless they choose otherwise.

## Checks on real plugins

Changes to reading or to record descriptions are also tried on a copy of `Skyrim.esm`, outside the test suite:
count what could not be read, named or grouped. Results that will be needed again go to `research/`. Never
commit game files.

## Checks by hand

Tests cannot show whether a plugin works in the game, in SSEEdit or through MO2. When such a check is done,
put the result and its date into [SUPPORT_STATUS.md](SUPPORT_STATUS.md). Test counts and coverage belong in the commit message or pull request.

## Building and measuring on Linux

The app is made for Windows, but the tests also run on Linux. The desktop crate has needed a local, uncommitted
patch to `xattr` 0.2.3 there. When `cargo llvm-cov` does not find its tools, set `LLVM_COV` and `LLVM_PROFDATA`.
