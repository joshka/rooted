#!/usr/bin/env bash
# Start a rooted image with the locked-down settings from docker-compose.yml, wait for its health
# check, and run a real scan. Usage: scripts/smoke-image.sh IMAGE
set -euo pipefail

image=${1:?usage: scripts/smoke-image.sh IMAGE}
name="rooted-smoke-$$"
folder=$(mktemp -d "${TMPDIR:-/tmp}/rooted-smoke.XXXXXX")

cleanup() {
  status=$?
  if [ "$status" -ne 0 ]; then docker logs "$name" || true; fi
  docker rm --force --volumes "$name" >/dev/null || true
  rm -r "$folder"
  exit "$status"
}
trap cleanup EXIT

chmod 755 "$folder"
# Large enough to be listed by name. Smaller files are only counted.
mkdir "$folder/photos"
head -c 2000000 /dev/zero >"$folder/photos/cat.jpg"

docker run --detach --name "$name" --read-only --tmpfs /tmp --cap-drop ALL \
  --security-opt no-new-privileges:true --publish 127.0.0.1::3000 \
  --volume "$folder:/scan:ro" "$image" >/dev/null
url="http://$(docker port "$name" 3000/tcp)"

health=starting
for _ in $(seq 60); do
  health=$(docker inspect --format '{{.State.Health.Status}}' "$name")
  [ "$health" = starting ] || break
  sleep 0.5
done
[ "$health" = healthy ] || { echo "health check: $health" >&2; exit 1; }

grep --quiet '<div id="app">' <<<"$(curl --fail --silent --show-error "$url/")"
curl --fail --silent --show-error --json '{}' "$url/api/scans/run" >/dev/null
for _ in $(seq 60); do
  scans=$(curl --fail --silent --show-error "$url/api/scans")
  if grep --quiet '"status":"completed"' <<<"$scans"; then
    files=$(curl --fail --silent --show-error "$url/api/path?path=/scan/photos")
    grep --quiet 'cat.jpg' <<<"$files"
    echo "$image is healthy and completed a scan"
    exit 0
  fi
  sleep 0.5
done
echo "the scan did not complete: $scans" >&2
exit 1
