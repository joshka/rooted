# Contributing

Thanks for contributing to rooted.

## Development Workflow

1. Install [mise](https://mise.jdx.dev), then run `mise trust && mise install` to get Rust, Node and
   the other tools.
1. Run `mise run check` before opening a PR. `mise tasks` lists smaller tasks.

[Development](docs/development.md) has more, such as how to run the app.

## Repository Conventions

- Prefer `jj` for version control operations.
- Set the working-copy description before editing:

```bash
jj desc --no-pager --message $'Describe the change\n\nExplain the intent and context.'
```

- Keep Markdown wrapped at 100 columns.
- Run `mise run fmt` before opening a PR.
- Keep docs and behavior changes in the same diff.

## Pull Requests

1. Explain the user-visible impact and any migration or deployment changes.
1. Include screenshots for UI changes when practical.
1. Call out known limitations, follow-up work, and risks.

## Architecture Notes

Read the following before making structural changes:

- [Architecture](docs/architecture.md)
- [Development](docs/development.md)
- [Engineering Guidelines](AGENTS.md#engineering-guidelines)
