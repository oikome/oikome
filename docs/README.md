# Oikome docs

| File | What it is | Language |
|------|------------|----------|
| [`architecture.md`](architecture.md) | The architecture: what is built, how, and why (Decision Log in §16). The canonical specification | English |
| [`prd.md`](prd.md) | Product requirements for the user-facing apps: who they are for, the pages, plugins, devices, permissions, milestones | English |
| [`content-viewing.md`](content-viewing.md) | The agreed content-viewing direction and delivery plan: light core viewers, safe editing, local opening and optional content plugins | English |
| [`roadmap.md`](roadmap.md) | The consolidated app implementation queue: current facts, PR stages, data-source targets, plugin capabilities, Home composition and network access | English |
| [`data-analysis.md`](data-analysis.md) | The agreed boundary between ordinary content, internal analysis, existing technical datasets and migrations | English |
| [`knowledge-schema.md`](knowledge-schema.md) | Draft: the schema for knowledge an AI can read (chunks, vectors, media evidence, skills) and for analysis tables, with conversions, MCP access and delivery steps | English |
| [`research/knowledge-bases.md`](research/knowledge-bases.md) | Research notes behind the draft: knowledge-base applications, Lance and table formats, embedding models, skills and MCP | English |
| [`prototype/`](prototype/prototype.html) | The design folder: the clickable prototype of the apps (`prototype.html`, nine languages in `i18n/`, photos in `lisbon/`) and the design references (`references/`) | — |
| [`../tests/scenarios/`](../tests/scenarios/README.md) | The complete real-node acceptance workspace and fresh first-run mode, with one-command browser opening and isolated tests | English |

`CONTRIBUTING.md` at the repository root is where contributors start; `AGENTS.md` is the detailed development protocol coding agents and maintainers follow.

When a decision changes one of these, update the others in the same change: the architecture for what the node does, the PRD for what people get, the prototype for how it looks. `node docs/prototype/i18n/check.cjs <lang>` checks a translation against `en.js`.
