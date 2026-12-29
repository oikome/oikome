// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The iPhone app end to end in the iOS Simulator, against a real data
// center on this computer:
//
// 1. starts a data center on a fresh folder (./home.mjs) and fills it through
//    the owner's web API: a spending CSV whose chart is published to Home,
//    photos with one taken on this day last year, the Photo memories card
//    reading them, and a note;
// 2. removes the app and the Simulator's keychain so the app starts unpaired,
//    then runs the OikomeUITests/Check test with a device QR: it pairs, sees
//    the chart's newest figure and the plugin's card on Home, last year's photo
//    on Discover, opens a photo and swipes back, finds the note in search and
//    disconnects;
// 3. checks on the home that the phone read and is no longer paired, and on
//    the phone that its recent searches are gone.
//
// Nothing secret is printed or kept: the QR stays in a 0600 file the test
// reads, removed at the end with the data center's folder; xcodebuild.log
// stays beside them.
//
//   SIMULATOR   the Simulator's UDID (default: the booted one)

import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fail, REPO, startHome } from "./home.mjs";

const SIMULATOR = process.env.SIMULATOR ?? "booted";
const BUNDLE = "app.oikome.mobile";
const APP = join(REPO, "apps", "ios");
const PICTURES = join(REPO, "docs", "prototype", "lisbon", "pick");

if (!existsSync(join(APP, "Resources", "web", "index.html"))) {
  fail("the app's web pages are missing (npm run build --workspace @oikome/client --workspace @oikome/ios)");
}

/** Runs a tool with its arguments as given (no shell), collecting what it prints. */
function runTool(command, args, env = {}) {
  return new Promise((done) => {
    const child = spawn(command, args, { cwd: APP, env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    child.stdout.on("data", (chunk) => (out += chunk));
    child.stderr.on("data", (chunk) => (out += chunk));
    child.on("close", (code) => done({ code, out }));
  });
}

const { run, api, stop } = await startHome("app-check");
const folders = { household: join(run, "household"), photos: join(run, "photos"), notes: join(run, "notes") };
const qrFile = join(run, "pairing-qr.txt");
try {
  for (const dir of Object.values(folders)) mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(folders.household, "spending.csv"),
    "date,category,amount\n2026-09-02,Groceries,30.50\n2026-09-14,Books,12.00\n2026-10-03,Groceries,20.00\n",
  );
  const today = new Date();
  const day = (d) => `${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  copyFileSync(join(PICTURES, "2-tram-of-line-28e-on-rua-augusto.jpg"), join(folders.photos, "tram.jpg"));
  copyFileSync(join(PICTURES, "1-lisbon-rooftops-26533054108.jpg"), join(folders.photos, "rooftops.jpg"));
  writeFileSync(
    join(folders.photos, "captions.csv"),
    `file,title,place,taken\ntram.jpg,Tram 28,Lisbon,${today.getFullYear() - 1}-${day(today)}\nrooftops.jpg,Rooftops,Lisbon,2026-05-12\n`,
  );
  writeFileSync(join(folders.notes, "trip.md"), "# Lisbon\n\nWalk down through Alfama before the sunset.\n");

  for (const [name, path] of Object.entries(folders)) await api("view_in_place", { path, name });
  await api("build_analysis", { space: "household", tables: ["spending"] });
  const published = await api("publish_home_chart", { space: "household", table: "spending", id: "default" });
  const chart = published.homeCards.find((c) => c.chart);
  if (!chart) fail("no chart card on Home");
  // A new node installs its own plugins the first time they are listed, as the apps do.
  await api("list_plugins");
  await api("set_plugin_collections", { id: "photo-memories", collections: ["photos"] });
  const cards = published.homeCards.map(({ id, width }) => ({ id, width }));
  cards.splice(cards.findIndex((c) => c.id === chart.id) + 1, 0, { id: "plugin:photo-memories" });
  await api("set_home_cards", { cards });

  await runTool("xcrun", ["simctl", "uninstall", SIMULATOR, BUNDLE]);
  await runTool("xcrun", ["simctl", "keychain", SIMULATOR, "reset"]);
  const pairing = await api("create_device_pairing", {});
  writeFileSync(qrFile, pairing.qr, { mode: 0o600 });

  const booted = JSON.parse((await runTool("xcrun", ["simctl", "list", "devices", "booted", "-j"])).out);
  const udid = SIMULATOR === "booted" ? Object.values(booted.devices).flat()[0]?.udid : SIMULATOR;
  if (!udid) fail("no Simulator is booted");
  const destination = `platform=iOS Simulator,id=${udid}`;
  const derived = resolve(REPO, process.env.CARGO_TARGET_DIR ?? "target", "ios-derived");
  const test = await runTool(
    "xcodebuild",
    ["test", "-project", "Oikome.xcodeproj", "-scheme", "Oikome", "-destination", destination, "-derivedDataPath", derived, "-only-testing:OikomeUITests/Check"],
    { TEST_RUNNER_OIKOME_PAIRING_QR_FILE: qrFile, TEST_RUNNER_OIKOME_FAILURES: run },
  );
  rmSync(qrFile, { force: true });
  writeFileSync(join(run, "xcodebuild.log"), test.out);
  for (const line of test.out.split("\n").filter((l) => / error: |Test Case .*(passed|failed)/.test(l))) console.log(line);

  const container = (await runTool("xcrun", ["simctl", "get_app_container", udid, BUNDLE, "data"])).out.trim();
  const settings = join(container, "Library", "Preferences", `${BUNDLE}.plist`);
  const kept = async () => (await runTool("plutil", ["-extract", "recentSearches", "raw", settings])).code === 0;
  // iOS writes a changed setting to its file some seconds later.
  let searches = await kept();
  for (let i = 0; searches && i < 30; i++) {
    await new Promise((r) => setTimeout(r, 1000));
    searches = await kept();
  }

  const devices = await api("list_devices", {});
  const activity = await api("list_access", { limit: 200 });
  const seen = (method, outcome) => activity.some((a) => a.method === method && a.outcome === outcome && a.who === "device");
  const checks = [
    ["the app's test passed", test.code === 0],
    ["Activity: the phone listed files", seen("device:list_files", "allowed")],
    ["Activity: the phone drew a chart", seen("device:analysis_chart", "allowed")],
    ["Activity: the phone searched", seen("device:search", "allowed")],
    ["Activity: the phone read for the Photo memories card", seen("device:plugin_read", "allowed")],
    ["Activity: the phone disconnected itself", seen("device:disconnect_device", "allowed")],
    ["no device paired at the end", devices.length === 0],
    ["the phone keeps no searches after disconnecting", existsSync(container) && !searches],
  ];
  for (const [name, ok] of checks) console.log(`${ok ? "ok  " : "FAIL"} ${name}`);
  const calls = [...new Set(activity.filter((a) => a.who === "device").map((a) => `${a.method} ${a.outcome}`))];
  writeFileSync(join(run, "device-calls.txt"), `${calls.sort().join("\n")}\n`);
  if (checks.some(([, ok]) => !ok)) process.exitCode = 1;
} finally {
  rmSync(qrFile, { force: true });
  await stop();
  for (const dir of Object.values(folders)) rmSync(dir, { recursive: true, force: true });
}
