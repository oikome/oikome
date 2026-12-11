// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  timeout: 60_000,
  // CI runs a debug node on a shared runner, where reading folders, making
  // thumbnails and loading DuckDB's extensions take longer than expect's
  // default 5 seconds.
  expect: { timeout: process.env.CI ? 15_000 : 5_000 },
  use: { baseURL: "http://127.0.0.1:4173", ...devices["Desktop Chrome"] },
  webServer: {
    command: "node serve.mjs",
    url: "http://127.0.0.1:4173",
    reuseExistingServer: !process.env.CI,
  },
});
