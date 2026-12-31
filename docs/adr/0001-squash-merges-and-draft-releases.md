# 0001. Squash every pull request and publish releases by hand

- Status: Accepted
- Date: 2026-12-31
- GitHub issue: none

## Context

Release notes should be a list of changes that users understand. GitHub makes that list from the titles of
merged pull requests. A release must also be tested through MO2, which GitHub cannot do.

## Decision

`main` is the only permanent branch and takes only squash-merged pull requests. A workflow started by hand
builds a draft release from `main`; the owner tests the zip and publishes it.

## Alternatives

- **Merge commits or rebasing:** the notes would be the same, but `main` would also hold every small step.
- **A `develop` branch:** one more branch to keep in step, with no use while there is one version.
- **A release for every merge or pushed tag:** it would be public, or its tag would be, before the MO2 test.

## Consequences

The title of a pull request matters, and one pull request should hold one change. The small commits stay
visible only in the pull request. After a merge, a local branch must be deleted with `git branch -D`.
