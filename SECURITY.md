# Security Policy

AchievementHub handles links to third-party gaming accounts and, in later milestones, encrypted
provider credentials. Security reports are taken seriously.

## Supported versions

The project is pre-1.0. Security fixes are made on the `main` branch and included in the next
release.

| Version | Supported |
|---------|-----------|
| `main` | Yes |
| < 1.0 tagged pre-releases | Best effort |

## Reporting a vulnerability

**Do not open a public issue.** Report vulnerabilities privately through GitHub:

1. Open the repository's **Security** tab.
2. Select **Report a vulnerability**. This creates a private security advisory that only the
   maintainers can see.

Please include:

* the affected component (API, web UI, Docker setup, a provider adapter);
* steps to reproduce, or a proof of concept;
* the impact as you understand it;
* any suggested fix.

Remove real credentials, tokens and personal data from your report.

## What to expect

* Acknowledgement within **5 working days**.
* An initial assessment and severity rating within **10 working days**.
* Credit in the advisory and the changelog, if you want it.

Please give us reasonable time to release a fix before you disclose the issue publicly.

## Scope

In scope:

* the API, web UI, Docker images and Compose setup in this repository;
* how credentials, tokens and sessions are handled;
* provider adapters (for example a leak of a provider API key).

Out of scope:

* vulnerabilities in the third-party gaming services themselves (report those to their owners);
* attacks that require full control of the host running a self-hosted instance;
* missing hardening headers without a demonstrated impact.

## Security principles

* Gaming account **passwords are never requested or stored**.
* AchievementHub passwords are hashed with Argon2id. Session tokens are random, stored only as
  hashes, and kept in an HttpOnly cookie that browser scripts cannot read.
* Sign-in and registration are rate limited, and security events are recorded in an audit log
  without secrets.
* Credentials stored by AchievementHub are encrypted at rest. Secrets are never sent to the browser
  and never logged.
* Only documented, authorized provider APIs are used (see `docs/PROVIDER_INTEGRATION.md`).
