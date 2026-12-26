# Sign-in

Sign-in is off until you set a password or connect an OpenID Connect (OIDC) provider. If you do
both, the sign-in page offers both. Everyone who signs in sees the same thing: there are no user
accounts.

Every page and API call then needs a session, except `GET /health` and the sign-in pages.

## Shared Password

```yaml
services:
  rooted:
    environment:
      ROOTED_PASSWORD_FILE: /run/secrets/rooted_password
    secrets:
      - rooted_password

secrets:
  rooted_password:
    file: ./rooted_password.txt
```

The file must be readable by the user that rooted runs as, which is 1000 by default. You can also
put the password itself in `ROOTED_PASSWORD`.

Choose a long one. Each wrong password makes the next answer slower, up to 16 seconds, and only four
attempts are checked at a time. This applies to everyone together, so someone who keeps guessing can
keep others from signing in with the password. People who are already signed in are not affected.

## OpenID Connect

At the provider, register a confidential client that uses the authorization code flow, with the
redirect URL `<ROOTED_PUBLIC_URL>/auth/callback`. Then set:

```yaml
    environment:
      ROOTED_PUBLIC_URL: https://rooted.example.com
      ROOTED_OIDC_ISSUER: https://auth.example.com
      ROOTED_OIDC_CLIENT_ID: rooted
      ROOTED_OIDC_CLIENT_SECRET_FILE: /run/secrets/rooted_oidc
      ROOTED_OIDC_ALLOWED_GROUPS: family
```

**If you set no limits, anyone the provider lets through can sign in.** With a public provider, that
could be anyone at all. Use `ROOTED_OIDC_ALLOWED_EMAILS` or `ROOTED_OIDC_ALLOWED_GROUPS`, or
restrict the client at the provider. If you set both, people have to match both. An email address
only counts if the provider says that it is verified.

`ROOTED_OIDC_ISSUER` must be exactly what the provider calls itself, including any slash at the end.
Open `<issuer>/.well-known/openid-configuration` and copy the value of `issuer`.

The rest of rooted keeps working while the provider is down, including scheduled scans and existing
sessions.

### Authelia

Tested with [Authelia](https://www.authelia.com) 4.39. Add a client to
`identity_providers.oidc.clients` in its configuration:

```yaml
- client_id: rooted
  client_name: rooted
  # The hash of the secret, from: authelia crypto hash generate pbkdf2 --variant sha512
  client_secret: '$pbkdf2-sha512$...'
  redirect_uris:
    - https://rooted.example.com/auth/callback
  scopes: [openid, email, groups, profile]
  authorization_policy: two_factor
  require_pkce: true
  pkce_challenge_method: S256
```

Set `ROOTED_OIDC_ISSUER` to Authelia's address, such as `https://auth.example.com`.

### Keycloak

Tested with [Keycloak](https://www.keycloak.org) 26.4. In your realm:

1. Create an OpenID Connect client with the ID `rooted`. Turn on **Client authentication**, and
   leave only **Standard flow** on.
1. Set **Valid redirect URIs** to `https://rooted.example.com/auth/callback`.
1. Copy the secret from the **Credentials** tab.
1. To limit by group, open the client's dedicated scope and add a **Group Membership** mapper. Name
   its claim `groups`, and turn off **Full group path**, or else write groups as `/family`.

Set `ROOTED_OIDC_ISSUER` to the realm's address, such as `https://id.example.com/realms/home`. To
limit by email, users need **Email verified** turned on.

### A Provider With a Private Certificate

If the provider's certificate comes from your own authority, mount that authority's certificate and
point `SSL_CERT_FILE` at it:

```yaml
    environment:
      SSL_CERT_FILE: /etc/rooted-ca.crt
    volumes:
      - ./ca.crt:/etc/rooted-ca.crt:ro
```

When running rooted directly on macOS or Windows, trust the authority in the system instead.

## Settings

| Setting                                              | Purpose                                               |
| ---------------------------------------------------- | ----------------------------------------------------- |
| `ROOTED_PASSWORD`                                    | Shared password                                       |
| `ROOTED_PUBLIC_URL`                                  | Address people use, without a path. Needed for OIDC   |
| `ROOTED_OIDC_ISSUER`                                 | The provider's address                                |
| `ROOTED_OIDC_CLIENT_ID`, `ROOTED_OIDC_CLIENT_SECRET` | Client details from the provider                      |
| `ROOTED_OIDC_ALLOWED_EMAILS`                         | Email addresses that may sign in, separated by commas |
| `ROOTED_OIDC_ALLOWED_GROUPS`                         | Groups that may sign in, separated by commas          |

`ROOTED_PASSWORD` and `ROOTED_OIDC_CLIENT_SECRET` can be read from a file instead, by adding `_FILE`
to the name. An empty or incomplete setting stops rooted from starting, rather than leaving it open.

## Sessions

A session lasts 30 days with the password and one day with OIDC, where signing in again usually
takes no typing. Someone removed at the provider can therefore stay signed in for up to a day.

- Changing the password signs out everyone who used it. Changing the issuer, client ID or allowed
  lists signs out everyone who used OIDC.
- To sign everyone out, delete `session.key`, which is beside the database in `/data`, and restart.
- **Sign out** ends the session in that browser. It does not sign you out of the provider. Sessions
  are not recorded on the server, so a copied cookie keeps working until it expires.

## Identity Headers From a Proxy

rooted ignores headers such as `Remote-User` and `X-Forwarded-User`. Anyone who can reach rooted
without going through the proxy could send them and be believed. A proxy that handles login should
instead refuse requests that are not signed in.
