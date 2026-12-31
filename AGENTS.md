# Agent instructions for SESPstudio

Do not silently expand scope or make irreversible changes.

## What to read first

Always read README.md and docs/MISTAKES.md. Then read only what the task touches:

| Task | Read |
| --- | --- |
| Change what a record or field can do | docs/SUPPORT_STATUS.md, docs/ARCHITECTURE.md, crates/sesp-definitions/README.md |
| Copy, masters, FormIDs, saving, backups | docs/SUPPORT_STATUS.md, docs/ARCHITECTURE.md, docs/REQUIREMENTS.md |
| Change a screen or a text | docs/UI_DESIGN.md, docs/design-system.html |
| Change AI access | docs/AI_ACCESS.md, docs/ARCHITECTURE.md |
| Add or change tests | docs/TESTING.md, docs/FEATURE_MAP.md |
| Choose or plan work | docs/tickets/, docs/ROADMAP.md, docs/REQUIREMENTS.md |
| Write documentation | docs/README.md |

Look through the file names in docs/adr/ and docs/research/, and open those that fit.

## Development rules

- Rust is the primary implementation language; GPUI is the desktop UI.
- Target Windows and Skyrim SE/AE first. Run through MO2.
- Keep binary parsing, domain rules, application services, GUI and MCP adapters separate. Neither UI nor MCP implements domain rules directly.
- A shared workspace is the source of truth. AI edits are proposed, reviewable and reversible before commit and disk save.
- Preserve unmodified binary records and unknown data. Fail closed when reference coverage is insufficient for safe global transformations.
- Never edit real installed plugins in automated tests or use a user's active mod list as a writable fixture. Use isolated synthetic or authorized disposable copies.
- No silent master removal, ID reuse affecting existing references, ESL flagging, header version upgrades or save overwrite. Report blockers and changes.
- Treat paths and MCP arguments as untrusted. Read/write only explicitly permitted workspace files; require user approval for persistent changes. Keep IPC local and authenticated.
- Use actual game format rules and xEdit as a behavioral reference. Do not translate whole codebases blindly or copy existing UI assets.

## Tests and quality gates

- Extensive unit and integration tests are mandatory; regression tests for every bug fix.
- Maintain line and function coverage strictly above 95% across the workspace and each core crate. Use cargo-nextest and cargo-llvm-cov. Do not exclude production code merely to meet the gate or weaken tests.
- Test errors, boundary conditions, malformed input, collisions, rollback and unknown fields, not just happy paths.
- Use property tests for binary parsing and ID operations, round-trip tests for serialization, and differential tests against xEdit on disposable fixtures.
- Prefer deterministic tests with independent temporary directories; no shared mutable fixture paths.
- Run formatting, Clippy, nextest, doctests and coverage gates before declaring completion. Record Windows/MO2 end-to-end checks separately if unavailable in CI.
- Do not claim tests or coverage pass without results.

### Evidence

- Show the problem first. Run the same steps before and after the fix, and give both results. If that is not possible, say why.
- Match the evidence to the claim. A screenshot shows only how something looks. "Faster" needs measurements before and after.
- Say what was seen and what is only assumed.
- Try every new check in both directions: it fails for the bad case and passes for the good one.
- Keep checking in proportion to the risk. A changed text does not need what a change to saving needs.
- When a feature in docs/FEATURE_MAP.md changes, update its row. After adding, renaming or removing a test, run `python scripts/test_scenarios.py`.

See docs/TESTING.md for commands and scope. Performance is a first-class requirement: benchmark critical changes; avoid eager full decoding and blocking the UI; bound memory/cache growth.

## Branches and pull requests

Work on a branch from `main`, one change for each. `main` accepts only squash-merged pull requests. The title becomes a line in the release notes: write it for users, without ticket numbers. See CONTRIBUTING.md. Never publish a release.

## Documentation

Follow docs/README.md: it says where each kind of information goes. Replace outdated statements instead of adding new ones below them. Our tasks and postponed work go in docs/tickets/, which is private: never commit it or open GitHub issues for our own plans. GitHub Issues are for reports from users. Decisions go in docs/adr/, findings in docs/research/.

## Past mistakes

Read docs/MISTAKES.md before starting work and check its closing list before saying that work is done. Add every new bug that a mistake caused.

## Definition of done

1. Acceptance criteria met and implementation reviewed.
2. Meaningful unit/integration and regression tests as applicable.
3. Quality gates pass; unexecuted platform checks clearly disclosed.
4. No known corruption risks or unexplained performance regressions.
5. Relevant documentation updated as docs/README.md says.
