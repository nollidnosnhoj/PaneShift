# GitHub issue tracker

PaneShift tracks issues and specs in GitHub Issues for `nollidnosnhoj/PaneShift`.
Use `gh` from the repo root and verify the target with `gh repo view --json nameWithOwner`
before publishing. In a fork, explicitly target the intended repository.

## Issue operations

- Publish a ticket or spec with `gh issue create --title "..." --body-file <file>`.
- Fetch a ticket with `gh issue view <number> --json number,title,body,labels,comments`.
- List open issues with `gh issue list --state open` and filter with `--label` as needed.
- Comment with `gh issue comment <number> --body-file <file>`.
- Apply or remove a label with `gh issue edit <number> --add-label <label>` or `--remove-label <label>`. See [Triage labels](triage-labels.md).
- Post the reason before closing with `gh issue close <number>`.
- Link a child with `gh issue create --parent <parent>` or `gh issue edit <parent> --add-sub-issue <child>`. If sub-issues are unavailable, use `Part of #<parent>` in the child body.
- Record a blocker with `gh issue create --blocked-by <blocker>` or `gh issue edit <child> --add-blocked-by <blocker>`. If dependencies are unavailable, use a `Blocked by: #<number>` line in the child body. A ticket is unblocked when all blockers are closed.

## Pull requests

**PRs as a request surface: no.** Triage GitHub issues.

## Wayfinding

- Use an issue labelled `wayfinder:map` for the map and sub-issues for its tickets. If sub-issues are unavailable, list the children in the map's task list and link each child back to the map.
- Label each ticket `wayfinder:<type>` using `research`, `prototype`, `grilling`, or `task`.
- In map order, choose the first open, unassigned ticket with no open blockers. Claim it with `gh issue edit <number> --add-assignee @me`.
- Post the answer on the ticket, close it, and link the decision from `## Decisions so far` on the map.
