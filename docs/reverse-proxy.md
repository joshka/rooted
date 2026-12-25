# Reverse Proxy Examples

Use one of these if you want a reverse proxy to handle login for rooted, or already run one. Without
a proxy, rooted can [sign people in itself](sign-in.md).

| Example                                                       | Who handles login                                                                                |
| ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| [Caddy with Authelia](../examples/caddy-authelia)             | [Authelia](https://www.authelia.com), with its own users                                         |
| [Traefik with oauth2-proxy](../examples/traefik-oauth2-proxy) | [oauth2-proxy](https://oauth2-proxy.github.io/oauth2-proxy/), using your OpenID Connect provider |
| [Nginx](../examples/nginx)                                    | rooted, with a shared password                                                                   |

Each folder is complete. To use one:

1. Copy the folder to your server.
1. Copy `.env.example` to `.env` and fill it in.
1. In `compose.yaml`, change `/home` to the folder to scan.
1. Point DNS for the names at the server, and run `docker compose up -d`.

Caddy and Traefik get certificates from [Let's Encrypt](https://letsencrypt.org), so ports 80 and
443 have to be reachable from the internet. If they are not, set up a DNS challenge or your own
certificates.

- **Caddy with Authelia:** also put your name and password hash in `authelia/users.yml`.
- **Traefik with oauth2-proxy:** everyone your provider lets through can open rooted, unless you add
  limits to oauth2-proxy.
- **Nginx:** put `fullchain.pem` and `privkey.pem` in a `certificates` folder.

## Keep People From Going Around the Proxy

None of the examples publish rooted's port, so it can only be reached through the proxy. Keep it
that way. With `ports: ["3000:3000"]`, anyone on the network could open rooted without signing in,
and Docker opens published ports even when a firewall such as `ufw` blocks them.

Other containers in the same Compose project can also reach rooted directly. Give rooted and the
proxy a network of their own if you add containers you do not trust.

## Settings for Your Own Proxy

- Pass on the original `Host` header. Caddy and Traefik do by default. Nginx needs
  `proxy_set_header Host $http_host;`. Otherwise, rooted may refuse to start a scan, because the
  request seems to come from another site.
- Do not collect responses before passing them on, or live updates arrive late or not at all. Caddy
  and Traefik pass them on as they come, unless you turn on Traefik's `buffering` middleware. Nginx
  needs `proxy_buffering off;` and a long `proxy_read_timeout`.
- Give rooted a name of its own, such as `rooted.example.com`. It does not work below a path, such
  as `example.com/rooted`.

## Identity Headers

rooted ignores headers that say who someone is, such as `Remote-User`, `X-Forwarded-User` and
`X-Auth-Request-User`. It cannot tell whether a header came from your proxy or from someone who
reached rooted another way. It does not need them either, since everyone sees the same thing. The
proxy's job is to refuse requests from people who are not signed in.
