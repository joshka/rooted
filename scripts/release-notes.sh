#!/usr/bin/env bash
# Print the CHANGELOG.md section for a version, such as 0.2.0. Fails if there is none.
set -euo pipefail

version=${1:?usage: scripts/release-notes.sh VERSION}
notes=$(awk -v heading="## [$version]" '
  /^## / { printing = index($0, heading) == 1; next }
  printing
' "$(dirname "$0")/../CHANGELOG.md")
if [ -z "${notes//[[:space:]]/}" ]; then
  echo "CHANGELOG.md has no section for $version" >&2
  exit 1
fi
printf '%s\n' "$notes"
