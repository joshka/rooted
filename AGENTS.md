# Agent Notes

rooted is a Rust backend in `backend/` that scans disks into SQLite, and a Vue frontend in
`frontend/`. [Architecture](docs/architecture.md) explains how they fit together.

- `mise install` gets the tools, `mise tasks` lists the tasks, and `mise run check` runs the checks.
  Run it before opening a PR. Use `mise run smoke` too if the container changes.
- Tool settings live in `.config/`.
- Keep every rule for contributors in this file.

## Task Tracking

- For larger tasks, it is acceptable to create smaller follow-up GitHub issues automatically when
  you uncover adjacent work that should be tracked and addressed later.
- Keep those issues concrete and bounded. Prefer product, operational, or technical follow-up work
  over documenting one-off operator actions.
- If a small follow-up is clear, isolated, and faster to land than to track, it can go into its own
  small change and PR without first opening a GitHub issue.
- Track work in GitHub issues. The pinned roadmap,
  [issue 1](https://github.com/joshka/rooted/issues/1), lists planned work in build order. Add new
  planned work there.

## Issue Workflow

- Before starting work that depends on the current remote state, run
  `jj git fetch --no-pager --remote origin`.
- Start a task in a fresh `jj` change from `main` unless it is clearly a direct follow-up to an open
  PR branch.
- Keep one atomic task per PR unless the changes are inseparable.
- If there is a matching GitHub issue, reference it from the PR body and close it when the PR fully
  completes that work.
- If there is no GitHub issue and the work is substantial or likely to need follow-up discussion, it
  is acceptable to create one.
- If a task is a small, self-contained follow-up, it can go straight to a dedicated PR without first
  creating a GitHub issue.
- Only branch from an open PR when the follow-up is clearly part of that same review thread, such as
  fixing CI or addressing review feedback. Otherwise, start from `main`.
- Use the verification in the PR body to reflect the actual checks run for that task.

## Version Control

- Use `jj` for local history shaping and `gh` for GitHub publishing tasks.
- Standard merge path is GitHub PR flow. For any non-trivial change, push a review branch and open
  or update a PR instead of pushing directly to `main`.
- After pushing or updating a PR branch, watch the GitHub checks through completion and follow up on
  failures instead of assuming the branch is done once it is pushed.
- GitHub PRs are merged with squash using the PR title and description, so write PR metadata as the
  final history entry you want preserved on `main`.
- PR descriptions should summarize the complete work that will land after the squash merge, not just
  the last incremental fix on the branch.
- `jj desc` entries can stay narrower and describe the specific code change in the current working
  copy. If something matters for long-term history, make sure it is also captured in the code, docs,
  or PR body.
- When updating an open PR to fix CI, review feedback, or another follow-up issue, add a short PR
  comment describing the update. Those notes help explain the review flow later even when they do
  not belong in the final squash-merge message.
- Use `joshka/<name>` bookmarks for review branches so the jj and GitHub views stay aligned.
- Keep changes atomic. If a process note or small cleanup does not belong in the current product
  change, put it in a separate change from `main`.
- When a PR fully completes a tracked GitHub issue, include a closing reference such as `Closes #12`
  in the PR body so the issue closes and the roadmap stays current.

## Screenshot Policy

- Do not commit generated screenshots or other large binary artifacts into the repository.
- Capture screenshots locally into ignored paths and upload them to GitHub issues, pull requests, or
  release assets instead.

## Dependencies

- Renovate opens the update PRs, set up in `.github/renovate.json5`. Security fixes do not wait for
  its seven days.
- Give a reason for each advisory ignored in `.config/deny.toml`.

## GitHub Actions

- Every job in `ci.yml` must be in the `needs` of `required`, the one check that gates merging.
- GitHub Actions are locked in `.github/workflows/actions.lock`. After changing any `uses:`, run
  `gh actions-lock` and commit both files. See `docs/github-actions.md`. Never edit or delete the
  lockfile by hand.

## Engineering Guidelines

### Code shape

- Group code by responsibility, not incidental reuse.
- Keep related behavior together so features are understandable without excessive file-hopping.
- Use one level of abstraction per function when practical.
- Prefer local reasoning over indirection.
- Extract helpers only when they reveal a real concept boundary.
- Keep boundaries narrow and explicit.
- Start with concrete code and let abstractions emerge from real pressure.
- Make data flow and state changes visible.
- Separate responsibilities when that improves clarity.
- Let change patterns guide structure.

### Preferences

- Prefer obvious ownership and concept-based names.
- Avoid abstractions thinner than the code they hide.
- Keep public surfaces smaller than private implementation detail.
- Align seams with real variation, not hypothetical variation.
- Do not over-apply DRY.
- Prefer directness over cleverness.
- Preserve the reader's mental stack.
- Optimize for extension at natural boundaries.
- Keep the whole story visible when the work is linear.

### Documentation

- Treat docs as part of the design.
- Document modules, types, functions, and important private helpers.
- Explain purpose, invariants, assumptions, edge cases, and relationships.
- Avoid docs that merely restate names or signatures.

### Languages

- In Rust, prefer concrete structs and enums before traits.
- In TypeScript, keep domain logic visible and avoid giant utility modules or broad global stores.
- In both languages, prefer concept-shaped modules over taxonomy-by-folder for its own sake.

[ADR 1](docs/adrs/0001-concept-shaped-code.md) explains why the code is shaped this way.
