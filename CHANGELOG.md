# Changelog

All notable changes to Oikome are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Oikome has not been released yet. Everything below is in the `main` branch.

### Added

- Collections of your files, kept in folders you choose: on this computer, a NAS, Google Drive, Dropbox, a cloud drive's sync folder or RustFS, always encrypted on cloud drives. Photos, notes, Markdown, code, tables, PDFs, audio and video open where they are, without being copied.
- Data sources: File Import and RustFS are part of Oikome; Notion pages and databases sync as ordinary files, and flomo exports are read, through plugins.
- Analysis: analysis tables from CSV, TSV, Parquet, JSON Lines and Excel files, and from Iceberg tables and Lance datasets found in a collection; charts with filters, drill-down and comparisons over time, published to Home.
- Home: collections, folders and files pinned as cards that show what they hold now, from their own menus or Add a Card. After the first run, Get Started leads to a folder of your own, a connected agent and its first question about your files, ticking each step as it is done.
- Search: ⌘K finds each group of Settings by name and opens it.
- Organizing: tags and favourites on any file, all tags in one list opened from ⌘K or any tag's page, and filters saved as collections that keep updated or keep only the files they have; AI assistants you allow may organize a collection's tags, favourites and saved filters, with Undo. Tags on RAW files can go to Lightroom's XMP sidecars once you turn that on.
- Status: a bell in the desktop app's top bar shows what needs your attention, such as a source that stopped syncing, storage running low or a backup that failed, and what to do about it; the desktop app tells you of a new problem while its window is in the background.
- Search and AI: full-text search, and semantic search with a model that runs on your computer; AI assistants read the collections you grant them, over MCP.
- Agents: MCP and Skills under one Agents group. Skills keeps your own skills (folders with SKILL.md) apart from collections, each turned on for your agents and shared with the contacts you choose; skills contacts share with you can be got and updated. Any MCP client can list, read and download them, as tools, MCP resources or the MCP Skills extension. An agent whose key was lost gets a new command from Edit, without connecting it again.
- Sharing: contacts and contact groups, invites delivered to a contact's data center, shares you can take back at any time, public shares, lending your computer to contacts, and reaching home from another network without a relay.
- Backups: scheduled, incremental and encrypted, to up to four places.
- Plugins: Home cards, previews that run in a sandbox, data sources and AI client setup; a catalog of official and community plugins, with updates and a way to turn a plugin off.
- Apps: a web app in nine languages, a desktop app for Macs with Apple silicon, and an iPhone app (iOS 18 and later) that pairs on the same Wi-Fi to read your data center: Home as you arranged it, your collections, photos from this week in earlier years and search, in screens made for the iPhone.
- Activity: a record of who read what, and when.

[unreleased]: https://github.com/oikome/oikome/commits/main
