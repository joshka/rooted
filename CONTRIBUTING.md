# Contributing

Thanks for contributing to rooted.

## Development Workflow

1. Install Rust 1.92+, Node 24+, and npm 11+.
1. Copy `.env.example` to `.env` if you want explicit local configuration.
1. Run `npm install` in [`frontend`](/Users/joshka/local/rooted/frontend).
1. Run `cargo test --workspace`.
1. Run `npm test` in [`frontend`](/Users/joshka/local/rooted/frontend).

## Repository Conventions

- Prefer `jj` for version control operations.
- Set the working-copy description before editing:

```bash
jj desc --no-pager --message $'Describe the change\n\nExplain the intent and context.'
```

- Keep Markdown wrapped at 100 columns.
- Run `cargo fmt --all` before opening a PR.
- Keep docs and behavior changes in the same diff.

## Pull Requests

1. Explain the user-visible impact and any migration or deployment changes.
1. Include screenshots for UI changes when practical.
1. Call out known limitations, follow-up work, and risks.

## Architecture Notes

Read the following before making structural changes:

- [Architecture](/Users/joshka/local/rooted/docs/architecture.md)
- [Development](/Users/joshka/local/rooted/docs/development.md)
- [Engineering Guidelines](/Users/joshka/local/rooted/docs/engineering-guidelines.md)
