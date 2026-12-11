# Contributing to Oikome

Thank you for helping. Oikome is a decentralized personal data center: your data stays in ordinary files in folders you choose, on storage you control. This page is what you need to contribute. Coding agents follow [`AGENTS.md`](AGENTS.md), the same rules in more detail.

## Before you start

- **Talk to us first about anything larger than a fix.** Open an issue and say what you want to change and why. Larger work is agreed as a stage before it is built, and each stage starts with its PRD; [`docs/roadmap.md`](docs/roadmap.md) says what is planned and in which order.
- **Looking for somewhere to start?** Issues labelled [`good first issue`](https://github.com/oikome/oikome/labels/good%20first%20issue) and [`help wanted`](https://github.com/oikome/oikome/labels/help%20wanted) are a good place.
- **Plugins are not in this repository.** Oikome's own plugins and community plugins are in [oikome-plugins](https://github.com/oikome/oikome-plugins); its [CONTRIBUTING.md](https://github.com/oikome/oikome-plugins/blob/main/CONTRIBUTING.md) says how to write and submit one.
- **Security problems** go through [`SECURITY.md`](SECURITY.md), never a public issue.
- Be kind and constructive, in issues, reviews and everywhere else.

## Reporting a bug

Search the issues first, then use the [bug report form](https://github.com/oikome/oikome/issues/new?template=bug_report.yml). It asks for the version or commit, your system, the steps that show the problem, and what you expected and saw instead. Take your own paths, names and tokens out of any log you paste.

## What we are unlikely to merge

- Anything that sends the owner's data to a service by default, or needs one to work. Data leaves the owner's computers only where the owner chose to send it.
- A switch that turns off a protection: TLS, request signing, deny by default, the plugin sandbox, Activity logging, encryption on cloud drives (`docs/architecture.md` §17.3).
- Our own query operators. Computation is the engines' job (DuckDB, DataFusion, SQLite); we choose and configure them.
- A new kind of data source in the core. File Import and RustFS are part of Oikome; every other source is a plugin.
- Dependencies without a permissive license (`deny.toml`).
- Large changes nobody agreed on first, and sweeping renames or reformatting.

## Using AI tools

You may use AI tools; this repository is set up for coding agents (`AGENTS.md`). Whatever you use, you are responsible for what you submit:
- read and understand every line, and run the checks below yourself;
- say in the pull request what you used AI for;
- don't let an agent open issues or pull requests that no person has reviewed.

We may close a pull request or issue that reads as unreviewed AI output without going through it.

## Setting up

You need Rust (stable; `rust-toolchain.toml` picks the components) and Node.js 22. The steps to build and run Oikome are in the README's [Build from source](README.md#build-from-source).

The first build downloads two things, once: DuckDB's prebuilt library, and Oikome's own plugins from the plugin repository's release, each checked against the SHA-256 in `crates/oikome-api/built-in-plugins.json`. To build offline, or to try a plugin you are changing, set `OIKOME_BUILT_IN_PLUGINS` to a folder with the packages (such as the plugin repository's `dist/`).

To try things in a data center with examples and a real peer, run `npm run acceptance`. It works in `tests/.generated/`, never in `~/Oikome`.

## Checks

Use these exact forms, so that every run shares one set of compiled dependencies:

| Command | What it does |
|---|---|
| `cargo node` | builds `oikome` |
| `cargo t --test api` (or `node`, `server`) | runs one test file |
| `cargo t --lib -- <name>` | runs unit tests by name |
| `cargo lint` | clippy on every target, warnings as errors |
| `cargo fmt --all -- --check` | formatting |
| `npm run typecheck` | TypeScript |
| `npm --workspace packages/screens run check-i18n` | every app language has every string |
| `cd e2e && npx playwright test web-app.spec.mjs` | the web app's browser tests |
| `npm run test:acceptance` | the acceptance scenario in a browser |

Don't use `cargo test -p <crate>`: it resolves features differently, rebuilds everything (about 30 minutes) and doubles `target/`. Tests against a real account (Notion) run only when their environment variables are set. Nothing is mocked: the app's tests run against a real local data center.

## Making a change

- **English** for code, comments, documentation and commit messages. The app is in nine languages (`packages/screens/src/i18n/`), and a new string goes into all of them; British English (`en-GB`) needs only the strings that differ from American English.
- **Documentation goes with the code.** A change in behavior updates the parts of `docs/prd.md` and `docs/architecture.md` it affects; if you are not sure which, ask in the pull request. A change people will notice adds a line under Unreleased in [`CHANGELOG.md`](CHANGELOG.md), written for them.
- **License header.** Every new source file starts with the repository's Apache-2.0 header.
- **Dependencies.** Permissive licenses only, recorded in `NOTICE` and checked by `cargo deny check licenses`. Check a new package on its official registry before adding it.
- **Security basics.** Never commit credentials or personal paths; bind SQL parameters; keep file paths inside their folder; a new API call is for the owner only unless there is a reason.

## Commits and pull requests

- Few commits, each one line in [Conventional Commits](https://www.conventionalcommits.org/) form, such as `feat(sources): add a Notion data source`, with no body and no trailers.
- Open the pull request from your fork against `main`. Its title is a Conventional Commits line; its body follows the [template](.github/PULL_REQUEST_TEMPLATE.md) (Summary, Related issue, Documentation impact, Validation, Checklist). Under Validation, say what you ran and what you didn't.
- CI runs formatting, clippy, the tests and the license check, the browser tests (`browser-e2e`) and, when the core changes, three Docker data centers (`docker-e2e`).

## License

By contributing, you agree that your contributions are licensed under the Apache License 2.0, like the rest of the repository.
