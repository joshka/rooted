# Agent Notes

## Task Tracking

- For larger tasks, it is acceptable to create smaller follow-up GitHub issues automatically when
  you uncover adjacent work that should be tracked and addressed later.
- Keep those issues concrete and bounded. Prefer product, operational, or technical follow-up work
  over documenting one-off operator actions.
- If a small follow-up is clear, isolated, and faster to land than to track, it can go into its
  own small change and PR without first opening a GitHub issue.
- GitHub issues synced into Linear may still need manual assignment to the `Rooted` project.

## Linear Workflow

- Before starting work that depends on the current remote state, run `jj git fetch --no-pager
  --remote origin`.
- Start a Linear task in a fresh `jj` change from `main` unless it is clearly a direct follow-up to
  an open PR branch.
- Keep one atomic task per PR unless the changes are inseparable.
- If there is a matching GitHub issue, reference it from the PR body and close it when the PR fully
  completes that work.
- If there is no GitHub issue and the work is substantial or likely to need follow-up discussion, it
  is acceptable to create one.
- If a task is a small, self-contained follow-up, it can go straight to a dedicated PR without first
  creating a GitHub issue.
- Only branch from an open PR when the follow-up is clearly part of that same review thread, such as
  fixing CI or addressing review feedback. Otherwise, start from `main`.
- When synced GitHub issues appear in Linear without the `Rooted` project, assign the project
  manually.
- Use the verification in the PR body to reflect the actual checks run for that Linear task.

## Version Control

- Use `jj` for local history shaping and `gh` for GitHub publishing tasks.
- Standard merge path is GitHub PR flow. For any non-trivial change, push a review branch and open
  or update a PR instead of pushing directly to `main`.
- After pushing or updating a PR branch, watch the GitHub checks through completion and follow up on
  failures instead of assuming the branch is done once it is pushed.
- GitHub PRs are merged with squash using the PR title and description, so write PR metadata as the
  final history entry you want preserved on `main`.
- PR descriptions should summarize the complete work that will land after the squash merge, not
  just the last incremental fix on the branch.
- `jj desc` entries can stay narrower and describe the specific code change in the current working
  copy. If something matters for long-term history, make sure it is also captured in the code, docs,
  or PR body.
- When updating an open PR to fix CI, review feedback, or another follow-up issue, add a short PR
  comment describing the update. Those notes help explain the review flow later even when they do
  not belong in the final squash-merge message.
- Use `joshka/<name>` bookmarks for review branches so the jj and GitHub views stay aligned.
- Keep changes atomic. If a process note or small cleanup does not belong in the current product
  change, put it in a separate change from `main`.
- When a PR fully completes a tracked GitHub issue, include a closing reference such as `Closes
  #12` in the PR body so GitHub and Linear stay in sync.

## Screenshot Policy

- Do not commit generated screenshots or other large binary artifacts into the repository.
- Capture screenshots locally into ignored paths and upload them to GitHub issues, pull requests,
  or release assets instead.
