# Security Policy

## Supported versions

Oikome is in 0.x. Only the latest release receives security fixes; until the first release, that is the `main` branch.

## Reporting a vulnerability

Please do **not** open a public issue, pull request or discussion for a security problem.

Report it privately: on the repository's **Security** tab, choose **Report a vulnerability**. A problem in Oikome's own plugins or in a community plugin goes to [oikome-plugins](https://github.com/oikome/oikome-plugins) the same way.

Include:
- what an attacker can do, and what they need first (a contact, a share, a plugin, access to the computer);
- the steps to reproduce, with the version or commit;
- a proof of concept, kept to what shows the problem.

**If you used an AI tool** to find or describe the problem, reproduce it yourself on a new data center and include the steps you ran. Keep the report short. We may close a report that hasn't been reproduced, or is hard to follow, without looking further.

## What happens next

We confirm that we have your report, keep you informed while we look into it, and may ask you to check the fix. We aim to release a fix and publish a GitHub security advisory within 90 days of your report; please keep the problem private until then. If a fix needs longer, we tell you why and agree on a date with you.

There is no bug bounty. We credit you in the advisory and the release notes, unless you would rather not be named.

## Safe harbor

If you act in good faith under this policy, we will not take legal action against you for your research. That means: you test against your own data center and your own data; you don't access, change or keep anyone else's data; you don't make a data center or a service unavailable; and you give us time to fix the problem before telling anyone. We keep your report confidential and don't pass on your personal details without your permission.

## In scope

- The data center (`oikome`), its web, desktop and phone apps, the protocols between data centers, the API for AI assistants and the plugin sandbox.
- Oikome's own plugins, in `oikome/oikome-plugins`.
- A plugin that gets past the sandbox or past what its owner allowed: that is a problem in Oikome, whoever wrote the plugin.

Problems in a third-party dependency are welcome too; we will coordinate with its maintainers. For a problem in a community plugin we coordinate with its authors, and we can block it in the catalog for every data center.

## Not in scope

- Attacks that need someone who can already sign in as the owner, or run programs as the owner's user on the computer that runs Oikome: the owner already has all their data.
- A plugin doing what its owner allowed: reading the collections granted to it, reaching the sites it declared once they are allowed. A community plugin that misuses this is reported with the plugin repository's **Report a plugin** form, so it can be removed or blocked.
- Options meant only for development, such as `--allow-http`.
- Builds that are modified or not made from this repository's source.
- Heavy use of resources by someone the owner has already let in, through features that are expected to use them (a large query on a shared collection, a large share).
- The services Oikome connects to (Notion, cloud drives, AI clients): report those to their makers.
- Output from automated scanners with no demonstrated impact.

## How Oikome is meant to protect you

Knowing the design helps tell a bug from intended behavior (details in `docs/architecture.md`):
- The web app listens only on this computer by default, and opens with a one-time sign-in link only the owner can read.
- Data centers talk over encrypted connections, every request is signed, and a peer sees nothing it hasn't been granted (deny by default).
- Contacts and AI assistants read only the collections granted to them, and every read is recorded in Activity.
- Secrets (tokens, passwords) are kept in the operating system's keychain, or in a file only the owner can read where there is none, and are never written to logs. Files on a cloud drive are always encrypted.
- Plugin code runs in a sandbox, with limits on memory and time. It reads only what the owner granted, and is given no files except the one it previews. It reaches the internet only at the HTTPS sites it declares and the owner allows: Oikome makes each request itself, only to public addresses, and adds the plugin's secrets for it, so the plugin never sees them.
- None of these protections can be turned off by a switch, option or environment variable, except `--allow-http`, which is for development only.
