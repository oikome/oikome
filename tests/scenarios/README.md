# Oikome acceptance environment

One command starts one complete acceptance workspace. It uses real Oikome nodes, real files and real API calls, not a mock `NodeClient`, and never reads or changes `~/Oikome`.

```bash
npm run acceptance
```

This opens the main workspace at `http://127.0.0.1:7342` and prints a second peer's loopback address. The full workspace deliberately uses only eight purposeful collections rather than duplicating the ordinary first-run examples:

- `photos`: original photos read from the mounted-NAS-folder test double and shared with the real second node;
- `media`: local audio, video and SVG;
- `notes`: one meaningful Markdown document;
- `content-files`: code, structured files, valid PDF/PSD documents, and deliberately damaged or unsafe negative cases;
- `oikome-docs`: this project's own `AGENTS.md` and design documents under `docs/`, copied at launch and viewed in place, as a knowledge base for AI context and search;
- `readings`: 72 hours of sensor rows written by the real CSV connector;
- `reading-list`: the `books` table within one collection, stored through the drive-sync-folder test double;
- `rustfs-archive`: family archive metadata stored through real RustFS with encryption.

The peer accepts `photos` through the ordinary contact/share flow and reads the same collection live. There are no duplicate startup collections or placeholder PDF/PSD files. Fresh first-run mode creates the four ordinary examples separately through the actual UI.

The mounted folder and sync folder are named as test doubles, not as WebDAV, Google Drive or Dropbox. No real cloud account is configured implicitly and no fake connected state is shown. WebDAV and provider API coverage remains in their dedicated tests and real-account checks.

For a completely fresh first-run experience:

```bash
npm run acceptance -- --first-run
```

This opens Welcome without pre-seeding identity, examples, storage or grants. Configuration and example creation happen through the actual UI. The full and first-run modes use different generated state, and each start recreates only `tests/.generated/acceptance` after checking its marker. Repeating the command while the same mode is running opens the existing nodes instead of resetting them.

Use `--open-peer` to open the second node too, `--port 0` for a random main port, or `--no-open` to skip opening browser windows. Stop with Ctrl+C before changing modes. Node snapshots, identities, generated media, service data and login links stay in the ignored generated directory.

Run the isolated tests with:

```bash
npm run test:acceptance
```

They cover the complete workspace, real first-run setup, clean restarts and refusal to replace an unmarked directory. Tests use temporary directories and remove them afterwards. Build the app and node before running acceptance after changing their code: `npm run build` and `cargo node`.
