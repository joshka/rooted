# Deployment

## Container Model

Production uses one container:

- backend binary
- built frontend assets
- SQLite database on a writable mounted volume

Recommended mounts:

- `/data` read-write for SQLite
- `/scan` read-only for the target filesystem root

## Docker Compose Example

See [`docker-compose.yml`](/Users/joshka/local/rooted/docker-compose.yml).

## Reverse Proxy and External Auth

rooted intentionally omits in-app auth. Put it behind a reverse proxy plus an external auth layer.

Common patterns:

- Nginx or Caddy in front of rooted, with Authelia protecting the route
- Traefik forward auth to oauth2-proxy
- reverse-proxy-native OIDC integration

Do not expose the app directly to the internet without protection.

## Environment Variables

- `ROOTED_DATABASE_PATH`
- `ROOTED_SCAN_ROOTS`
- `ROOTED_BIND_ADDR`
- `ROOTED_STATIC_DIR`
- `ROOTED_SCAN_INTERVAL_SECONDS`

## Notes for Networked Devices

If the machine being inspected is itself the container host, mount the target path read-only. If
you need to inspect a mounted network filesystem, ensure the container can see the same mount path.
