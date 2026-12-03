// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { cpSync, mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "../../..");
cpSync(resolve(root, "apps/web/public/favicon.svg"), resolve(import.meta.dirname, "../public/favicon.svg"));
const destination = resolve(import.meta.dirname, "../public/plugins");
rmSync(destination, { recursive: true, force: true });
mkdirSync(destination, { recursive: true });
for (const entry of readdirSync(resolve(root, "plugins"), { withFileTypes: true })) {
  if (!entry.isDirectory()) continue;
  const packageRoot = resolve(root, `plugins/${entry.name}`);
  const manifest = JSON.parse(readFileSync(resolve(packageRoot, "oikome-plugin.json"), "utf8"));
  if (!manifest.platforms?.ios || !manifest.capabilities?.cards?.length) continue;
  // Only what the plugin's page loads; its Rust connector runs on the data center.
  cpSync(packageRoot, resolve(destination, entry.name), {
    recursive: true,
    filter: (source) => !source.split(/[\\/]/).includes("connector"),
  });
}
cpSync(resolve(root, "packages/plugin-sdk/sdk.js"), resolve(destination, "sdk.js"));
