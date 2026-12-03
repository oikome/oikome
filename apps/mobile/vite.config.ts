// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { cpSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const pdfDist = fileURLToPath(new URL("../", import.meta.resolve("pdfjs-dist")));
const pdfResources = fileURLToPath(new URL("./dist/pdf/", import.meta.url));

export default defineConfig({
  plugins: [
    {
      name: "pdf-preview-resources",
      closeBundle() {
        for (const directory of ["cmaps", "standard_fonts", "wasm", "image_decoders"]) {
          cpSync(`${pdfDist}/${directory}`, `${pdfResources}/${directory}`, { recursive: true });
        }
      },
    },
  ],
  esbuild: { jsx: "automatic" },
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
});
