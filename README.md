<div align="center">

# Oikome

**A decentralized personal data center: your data stays on any storage you control, is shared P2P with the people you trust, and is ready for your agents.**

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://github.com/oikome/oikome/actions/workflows/rust.yml/badge.svg)](https://github.com/oikome/oikome/actions/workflows/rust.yml)
[![Browser tests](https://github.com/oikome/oikome/actions/workflows/browser-e2e.yml/badge.svg)](https://github.com/oikome/oikome/actions/workflows/browser-e2e.yml)

[Roadmap](docs/roadmap.md) · [Product requirements](docs/prd.md) · [Architecture](docs/architecture.md) · [Contributing](#contributing)

![Oikome's Home page: three places (this computer, a NAS and RustFS), a collection shared with one person, recently added notes, a photo from the NAS, and two charts made from the examples' tables](docs/images/home.png)

</div>

Oikome brings what you keep in many places into collections: folders on your disk or NAS, Google Drive and Dropbox, Notion and flomo. You can browse and search them, make charts from the tables in them, let the AI agents you use read only the collections you choose, and share a collection with people you trust, straight from your computer to theirs.

Oikome is decentralized: there is no account to sign up for and no Oikome server in between. Everyone runs their own data center, and data centers connect to each other directly. Your identity is a key made on your computer, and your data stays in ordinary files in folders you choose.

## What you can do

- **Keep your files where they are.** A collection is a folder of photos, notes, PDFs and spreadsheets, viewed where it is rather than imported. Sources keep folders, Notion pages and flomo notes in sync, and collections can live on this computer, a NAS, a cloud drive or object storage.
- **Search by keyword or by meaning.** Full-text and semantic search across your collections. The embedding model runs on your computer.
- **Make charts from your own tables.** CSV, TSV, Parquet, JSON Lines and Excel files become analysis tables. Build line, column, bar, area, pie, treemap and funnel charts with filters, drill-down and period-over-period comparisons, and pin the ones you check often to Home. DuckDB does the work on your computer.
- **Let agents read what you allow.** Connect Claude Code, Codex or another MCP client, and give it the collections it may read. Every read shows up in Activity, and you can take access back at any time.
- **Share with people you trust.** Share a collection with a contact or a group, to view live or to keep a copy, until the date you choose. The invite goes straight to their Oikome, and you can stop sharing at any time.
- **Back up, pair your phone, add plugins.** Incremental backups go to another disk, a NAS or object storage. The iPhone app pairs with your computer by QR code. Plugins add Home cards, sources and file previews, from a [catalog](https://github.com/oikome/oikome-plugins) of Oikome's and community plugins that keep themselves up to date; sources and previews run in a WebAssembly sandbox, and a plugin reaches only the sites you approve.

The app is available in English, German, French, Russian, Japanese, Korean, and Simplified and Traditional Chinese.

## Status

Oikome is in early development (0.x), and things change quickly. The desktop app runs on Apple-silicon Macs. The Windows app builds in CI and is being checked on real computers. The Linux desktop app and Android come later; see the [roadmap](docs/roadmap.md).

## Download

There is no download yet. Until there is, you can build Oikome from source and use it in your browser.

### Build from source

You need [Rust](https://rustup.rs) (stable) and [Node.js](https://nodejs.org) 22. Cargo downloads DuckDB's prebuilt library the first time it builds.

```sh
git clone https://github.com/oikome/oikome.git
cd oikome
npm ci && npm run build      # the web app
cargo node                   # the oikome binary, in target/debug

# macOS: let the binary find the DuckDB library Cargo downloaded
export DYLD_LIBRARY_PATH="$(dirname "$(find "$PWD/target/duckdb-download" -name libduckdb.dylib | head -n 1)")"

target/debug/oikome serve --web --web-root apps/web/dist
```

Then, in another terminal in the same folder (on macOS, after the same `export`), `target/debug/oikome web open` opens Oikome's web app in your browser. Your data center lives in `~/Oikome` unless you pass `--root`, and it starts with a few examples to explore.

## Contributing

Issues and pull requests are welcome: [CONTRIBUTING.md](CONTRIBUTING.md) says how to start, and [SECURITY.md](SECURITY.md) how to report a vulnerability. Coding agents follow [AGENTS.md](AGENTS.md).

## License

Oikome is licensed under the [Apache License 2.0](LICENSE). Third-party notices are in [NOTICE](NOTICE).
