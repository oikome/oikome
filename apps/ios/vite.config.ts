// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { defineConfig } from "vite";

// The pages the iPhone app draws Home's chart and plugin cards with, into the app's resources.
export default defineConfig({
  root: "web",
  base: "./",
  esbuild: { jsx: "automatic" },
  build: {
    outDir: "../Resources/web",
    // Plugin pages are copied in beside these by `prebuild`.
    emptyOutDir: false,
  },
});
