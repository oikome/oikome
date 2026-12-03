// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { cpSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "../../..");
cpSync(resolve(root, "apps/web/public/favicon.svg"), resolve(import.meta.dirname, "../public/favicon.svg"));
for (const id of ["spending-by-category", "photo-memories", "flomo"]) {
  // Only what the plugin's page loads; its Rust connector runs on the data center.
  cpSync(resolve(root, `plugins/${id}`), resolve(import.meta.dirname, `../public/plugins/${id}`), {
    recursive: true,
    filter: (source) => !source.split(/[\\/]/).includes("connector"),
  });
}
mkdirSync(resolve(import.meta.dirname, "../public/plugins"), { recursive: true });
cpSync(
  resolve(root, "packages/plugin-sdk/sdk.js"),
  resolve(import.meta.dirname, "../public/plugins/sdk.js"),
);
