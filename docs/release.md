# Release

Pushing a `v*` tag publishes a release. [`release.yml`](../.github/workflows/release.yml) then:

1. Checks that the tag is on `main`, matches the version in `backend/Cargo.toml`, and has notes in
   [`CHANGELOG.md`](../CHANGELOG.md).
1. Builds the image for amd64 and arm64, each on its own hardware. It starts each one with the
   settings from `docker-compose.yml`, waits for the health check and runs a scan.
1. Publishes `ghcr.io/joshka/rooted` with the version and `latest` as tags. A version with a hyphen,
   such as `0.2.0-rc.1`, does not move `latest` and is marked as a prerelease.
1. Creates the GitHub release, with that version's section of the changelog as its notes.

The tags ending in `-amd64` and `-arm64` are the two halves of each version. Leave them in place.

## Making a Release

1. Open a PR that:
   - sets `version` in `backend/Cargo.toml`, and runs `cargo check` to update `Cargo.lock`
   - renames `Unreleased` in `CHANGELOG.md` to `[0.2.0] - 2026-01-31`, with the real version and date,
     and adds a new empty `Unreleased` section above it
1. Check the notes with `scripts/release-notes.sh 0.2.0`, and the image with `just docker-smoke`.
1. Merge the PR once CI passes.
1. Tag the merged commit and push the tag:

   ```sh
   git fetch origin
   git tag v0.2.0 origin/main
   git push origin v0.2.0
   ```

1. Watch the run with `gh run watch`. Then check that the README quick start works.

If a job fails before anything is published, fix the cause on `main`, delete the tag, and tag the new
commit. If only the last job failed, rerun it. Once a version is published, do not reuse it: release
the next one.

## Before the First Public Release

These need the repository owner:

- Make the repository public.
- After the first image is pushed, make the `rooted` package public in its settings on GitHub. Until
  then, `docker pull` needs a login.
- Put a real contact address in [`SECURITY.md`](../SECURITY.md).
- Remove the note in the README that says no release exists yet.
