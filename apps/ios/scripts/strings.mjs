// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

// The words of the iPhone app. The apps' catalogs (packages/screens/src/i18n)
// are built into Resources/web/strings.js, which the app runs with
// JavaScriptCore, so every sentence is worded as the web app words it,
// plurals and grammar included. InfoPlist.xcstrings carries the system's
// prompts (camera, local network) in each language, which also tells iOS
// which languages the app has.

import { build } from "esbuild";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const app = resolve(import.meta.dirname, "..");
const i18n = resolve(app, "../../packages/screens/src/i18n");
// Each catalog's variable and the language code iOS names its localization by.
const LANGUAGES = { en: "en", enGB: "en-GB", de: "de", fr: "fr", ja: "ja", ko: "ko", ru: "ru", zhHans: "zh-Hans", zhHant: "zh-Hant" };
const PROMPTS = { NSCameraUsageDescription: "cameraUse", NSLocalNetworkUsageDescription: "localNetworkUse" };

const bundle = await build({
  stdin: {
    contents: Object.entries(LANGUAGES).map(([v, code]) => `export { ${v} } from "./${code}";`).join("\n"),
    resolveDir: i18n,
    loader: "ts",
  },
  bundle: true,
  format: "iife",
  globalName: "oikomeStrings",
  platform: "neutral",
  target: "safari18",
  charset: "utf8",
  minify: true,
  write: false,
  logLevel: "error",
});
const script = bundle.outputFiles[0].text;
mkdirSync(resolve(app, "Resources/web"), { recursive: true });
writeFileSync(resolve(app, "Resources/web/strings.js"), script);

const catalogs = new Function(`${script}; return oikomeStrings;`)();
// The Swift code names its words by key, with no type to catch a wrong one.
for (const file of readdirSync(resolve(app, "Oikome")).filter((name) => name.endsWith(".swift"))) {
  for (const [, key] of readFileSync(resolve(app, "Oikome", file), "utf8").matchAll(/\bt\(\s*"([^"\\]+)"/g)) {
    const missing = Object.keys(LANGUAGES).filter((v) => key.split(".").reduce((at, part) => at?.[part], catalogs[v]) === undefined);
    if (missing.length > 0) throw new Error(`${file}: no words for ${key} in ${missing.map((v) => LANGUAGES[v]).join(", ")}`);
  }
}

const strings = {};
for (const [key, word] of Object.entries(PROMPTS)) {
  const localizations = {};
  for (const [v, code] of Object.entries(LANGUAGES)) {
    const value = catalogs[v].ios[word];
    if (typeof value !== "string" || !value) throw new Error(`${code} has no ios.${word}`);
    localizations[code] = { stringUnit: { state: "translated", value } };
  }
  strings[key] = { extractionState: "manual", localizations };
}
writeFileSync(
  resolve(app, "Oikome/InfoPlist.xcstrings"),
  `${JSON.stringify({ sourceLanguage: "en", strings, version: "1.0" }, null, 2)}\n`,
);
console.log(`strings.js (${(script.length / 1024).toFixed(0)} KB) and InfoPlist.xcstrings, ${Object.keys(LANGUAGES).length} languages`);
