# Documentation rules

Where each kind of information lives, and how to keep it correct. These rules apply to
people and AI agents alike.

## Where things go

| Question | Place |
|---|---|
| What is the app for, and how do I build it? | [README.md](../README.md) |
| What must it do, and what is out of scope? | [REQUIREMENTS.md](REQUIREMENTS.md), [MVP.md](MVP.md) for the outfit workflow |
| What goes into the next release, and in what order? | [ROADMAP.md](ROADMAP.md) |
| What works today, what does not, and what has been confirmed? | [SUPPORT_STATUS.md](SUPPORT_STATUS.md) |
| How is the code built up? | [ARCHITECTURE.md](ARCHITECTURE.md), and [architecture/source/](architecture/source/) for diagrams; ARCHITECTURE.md says how to make the pages |
| How do screens look and behave? | [UI_DESIGN.md](UI_DESIGN.md), [design-system.html](design-system.html) for colors and sizes |
| How do I test, and which gates must pass? | [TESTING.md](TESTING.md) |
| What should a feature do, how do I try it, and which test proves it? | [FEATURE_MAP.md](FEATURE_MAP.md) |
| What does each test do? | [TEST_SCENARIOS.md](TEST_SCENARIOS.md), made by a script: do not edit it |
| How are changes merged, and how is a release made? | [CONTRIBUTING.md](../CONTRIBUTING.md) |
| How does AI access work? | [AI_ACCESS.md](AI_ACCESS.md) |
| Which mistakes must not happen again? | [MISTAKES.md](MISTAKES.md) |
| Why was it decided this way? | [adr/](adr/), one file per decision |
| What did we find out about the file format, SSEEdit or the game? | [research/](research/), one file per question |
| What do we have to do, and what is postponed? | `docs/tickets/`, private and not in git |
| What did users report or ask for? | [GitHub Issues](https://github.com/probaku1234/SESPStudio/issues) |

Add a new file only when none of these places fits, and add it to this table.

## Rules

1. **One home for each fact.** Write it in one place and link to it from the others.
2. **Replace, do not append.** A document says what is true now. Change the old sentence
   instead of adding a newer one below it. Git keeps the history.
3. **Update in the same change.** When behavior, limits, structure or a screen changes, its
   document changes in the same commit or pull request. A fix that changes none of these
   needs no document, except for rule 7.
4. **Tasks go in tickets.** No to-do lists, "next step" notes or progress logs in
   other documents. ROADMAP.md says what belongs to a release and in what order.
5. **Test results go with the change.** Put test counts, coverage and what was not tried in
   the commit message or pull request. TESTING.md only says how to test.
6. **Say how it was confirmed.** Use one of these for each statement about support, with
   the date: *in game*, *in SSEEdit*, *on Windows*, *automated tests only*,
   *not checked*. A later check replaces the earlier wording.
7. **Record mistakes.** A bug that a mistake caused goes into MISTAKES.md in the same change
   as its fix and regression test.

## Decisions (ADR)

Write one when a choice is hard to undo, when a real alternative was turned down, or when
someone will later ask why. Licenses, file formats, crate boundaries and dependencies
usually qualify. A button's place does not.

- Copy [adr/TEMPLATE.md](adr/TEMPLATE.md) to `adr/0001-short-title.md`, with the next free number.
- An AI agent may write one as *Proposed*. The project owner accepts it.
- Do not rewrite an accepted decision. Write a new one, and set the old one to
  *Superseded by* with a link.

## Research

Write one when finding the answer took real work and it will be needed again.

- Copy [research/TEMPLATE.md](research/TEMPLATE.md) to `research/short-title.md`.
- Separate what was seen from what is assumed, and name the source: the xEdit file and
  branch, the plugin and record, or the test.
- Do not include game files, other authors' mods or personal paths.

## Tickets

Our own tasks are files in `docs/tickets/`. Git ignores that folder, because this repository is public. So
tickets exist only on the owner's PC, and git does not back them up.

- One task for each file. Copy `tickets/TEMPLATE.md` to `tickets/0001-short-title.md`, with the next free
  number. Numbers are not used again.
- The status is *open*, *in progress*, *deferred* or *done*. A deferred ticket says why, and what would bring it back.
- When the work is finished, set it to *done*, add the result, and move the file to `tickets/done/`.
- Do not link to tickets from files that are committed, and do not copy private details into them.
- A decision or finding made in a ticket moves to `adr/` or `research/` before the ticket is done.

## GitHub Issues

Issues are for bug reports and requests from users. [CONTRIBUTING.md](../CONTRIBUTING.md) says what a report needs.

- When we take one on, make a ticket that names the issue number.
- Name the issue in the commit that fixes it: `Fixes #12`.
- Do not open issues for our own plans.

## Style

- English, short sentences, plain words. Use the names that the app shows.
- Documents directly in `docs/` have names like `UI_DESIGN.md`. Files in `adr/` and `research/` have
  names like `short-title.md`.
- No dates in headings. Put a date in the text only where it matters, such as in rule 6.
- Use relative links between documents.
