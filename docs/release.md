# Release

## Pre-release Checklist

1. Run `cargo fmt --all`.
1. Run `cargo test --workspace`.
1. Run `npm test` in [`frontend`](/Users/joshka/local/rooted/frontend).
1. Run `npm run build` in [`frontend`](/Users/joshka/local/rooted/frontend).
1. Build the Docker image.
1. Update [`CHANGELOG.md`](/Users/joshka/local/rooted/CHANGELOG.md).

## Release Steps

1. Tag the release.
1. Publish release notes summarizing the MVP scope and caveats.
1. Attach screenshots once UI images are available.
1. Push the container image if you maintain a registry.

## MVP Caveats to Call Out

- no in-app auth
- no cancellation
- partial results are scan-based rather than watch-based
- issue reporting is lightweight
