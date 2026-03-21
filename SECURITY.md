# Security Policy

## Supported Versions

The latest release receives security updates on a best-effort basis.

## Reporting a Vulnerability

Do not open public issues for suspected vulnerabilities. Email `security@example.com` with:

- the affected version
- deployment details
- reproduction steps
- any proposed mitigation

## Deployment Expectations

rooted does not include in-app authentication. Deploy it behind a reverse proxy and external
authentication layer before exposing it to any network you do not fully trust.
