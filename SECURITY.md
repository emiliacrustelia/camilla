# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub's private vulnerability reporting: open the repository's **Security** tab and choose **Report a vulnerability**. Don't open a public issue, pull request or discussion for a security problem.

| Step | When |
|---|---|
| We acknowledge your report | within 7 days |
| Coordinated public disclosure | within 90 days of the report, or earlier once a fix is released |

Advisories, and CVE IDs where they apply, are published through GitHub Security Advisories, with GitHub as the CVE Numbering Authority. Tell us in your report how you'd like to be credited.

## Supported versions

Only the latest minor release gets security fixes. Camilla has no release yet; until 0.1 ships, fixes go to `main`.

| Version | Supported |
|---|---|
| Latest minor release | yes |
| Older releases | no |

## Scope

In scope:

- the `site-editor` editor service and its UI;
- `render-core` (including `render-core.wasm`);
- the built-in modules;
- the site workflow templates and the `site-checks` harness written into site repos;
- the installers.

Out of scope:

- third-party modules, until module publishing and vetting exist (SEC1);
- vulnerabilities in GitHub, GitHub Pages or other services Camilla uses. Report those to the service.
