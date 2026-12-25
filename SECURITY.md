# Security Policy

## Supported Versions

The latest release receives security updates on a best-effort basis.

## Reporting a Vulnerability

Do not open a public issue for a suspected vulnerability.
[Report it privately](https://github.com/joshka/rooted/security/advisories/new) instead, with:

- the affected version
- deployment details
- reproduction steps
- any proposed mitigation

## Deployment Expectations

Sign-in is off by default. Turn on [sign-in](docs/sign-in.md), or use a reverse proxy that handles
login, before exposing rooted to any network you do not fully trust.
