// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The phone's connection check in the iOS Simulator, against a real data
// center on this computer:
//
// 1. starts `oikome serve` on a fresh data folder under tests/.generated
//    (secrets in its private file, loopback only, its own addresses counted
//    as the internet so the phone connects as from outside);
// 2. through the owner's web API, views a CSV in place, builds its analysis
//    table, publishes the chart to Home and shows a device QR;
// 3. runs the phone's Rust client (crates/oikome-device/examples/phone_check
//    built for aarch64-apple-ios-sim) inside the Simulator with
//    `xcrun simctl spawn`: it pairs over the home's Flight endpoint, then
//    reads the Home chart card over libp2p only;
// 4. checks the home's devices and Activity, and writes result.json.
//
// Nothing secret is printed or kept: the login link and the QR stay in
// files only the processes read, the QR's file is removed once read, and
// the data center's folder is removed at the end; only result.json stays.
//
//   SIMULATOR   the Simulator's UDID (default: the booted one)
//   PHONE_CHECK the phone_check binary (default: <target>/aarch64-apple-ios-sim/debug/examples/phone_check)

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BIN, ENV } from "../../../e2e/node.mjs";

const REPO = fileURLToPath(new URL("../../..", import.meta.url));
const TARGET = resolve(REPO, process.env.CARGO_TARGET_DIR ?? "target");
const PHONE_CHECK =
  process.env.PHONE_CHECK ?? join(TARGET, "aarch64-apple-ios-sim", "debug", "examples", "phone_check");
const SIMULATOR = process.env.SIMULATOR ?? "booted";

const run = join(REPO, "tests", ".generated", "mobile-check", String(Date.now()));
const home = join(run, "home");
const folder = join(run, "household");
const phone = join(run, "phone");
const qrFile = join(run, "pairing-qr.txt");
for (const dir of [home, folder, phone]) mkdirSync(dir, { recursive: true });
writeFileSync(
  join(folder, "spending.csv"),
  "date,category,amount\n2026-09-02,Groceries,30.50\n2026-09-14,Books,12.00\n2026-10-03,Groceries,20.00\n",
);

function fail(message) {
  throw new Error(message);
}

if (!existsSync(BIN)) fail(`${BIN} is missing (cargo node)`);
if (!existsSync(PHONE_CHECK)) fail(`${PHONE_CHECK} is missing (build the phone_check example for aarch64-apple-ios-sim)`);

const server = spawn(
  BIN,
  [
    "--root",
    home,
    "serve",
    "--listen",
    "127.0.0.1:0",
    "--p2p-listen",
    "/ip4/127.0.0.1/tcp/0",
    "--no-mdns",
    "--no-port-mapping",
    "--p2p-local-is-outside",
    "--web",
    "--web-listen",
    "127.0.0.1:0",
  ],
  { stdio: ["ignore", "ignore", "ignore"], env: ENV },
);

try {
  const loginFile = join(home, ".oikome", "web", "login");
  for (let i = 0; !existsSync(loginFile); i++) {
    if (i === 300 || server.exitCode !== null) fail("the data center did not start its web API");
    await new Promise((r) => setTimeout(r, 100));
  }
  const link = readFileSync(loginFile, "utf8").trim();
  const base = new URL(link).origin;
  const login = await fetch(link, { redirect: "manual" });
  if (login.status !== 303) fail(`login answered ${login.status}`);
  const cookie = login.headers.get("set-cookie").split(";")[0];

  async function api(operation, body = {}) {
    const response = await fetch(`${base}/api/${operation}`, {
      method: "POST",
      headers: { origin: base, cookie, "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    const text = await response.text();
    if (!response.ok) fail(`${operation}: ${response.status} ${text}`);
    return text ? JSON.parse(text) : null;
  }

  await api("view_in_place", { path: folder, name: "household" });
  await api("build_analysis", { space: "household", tables: ["spending"] });
  const info = await api("publish_home_chart", { space: "household", table: "spending", id: "default" });
  const card = info.homeCards.find((c) => c.chart);
  if (!card) fail("no chart card on Home");

  const pairing = await api("create_device_pairing", {});
  writeFileSync(qrFile, pairing.qr, { mode: 0o600 });

  const started = Date.now();
  const output = await new Promise((resolveRun, rejectRun) => {
    const phoneRun = spawn("xcrun", ["simctl", "spawn", SIMULATOR, PHONE_CHECK], {
      env: {
        ...process.env,
        SIMCTL_CHILD_OIKOME_PHONE_DIR: phone,
        SIMCTL_CHILD_OIKOME_PAIRING_QR_FILE: qrFile,
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let out = "";
    phoneRun.stdout.on("data", (chunk) => (out += chunk));
    phoneRun.stderr.on("data", (chunk) => (out += chunk));
    const timer = setTimeout(() => {
      phoneRun.kill();
      rejectRun(new Error("the phone check took over two minutes"));
    }, 120_000);
    phoneRun.on("close", () => {
      clearTimeout(timer);
      resolveRun(out);
    });
  });
  const line = output.split("\n").find((l) => l.startsWith("phone-check"));
  if (!line?.startsWith("phone-check: ")) fail(`the phone check failed: ${line ?? output}`);
  const report = JSON.parse(line.slice("phone-check: ".length));

  const shown = await api("device_pairing", { id: pairing.id });
  const devices = await api("list_devices", {});
  const activity = await api("list_access", { did: report.phone, limit: 50 });
  const seen = (method, outcome) =>
    activity.some((a) => a.method === method && a.outcome === outcome && a.who === "device");

  const result = {
    at: new Date(started).toISOString(),
    simulator: SIMULATOR,
    phone: {
      platform: report.platform,
      arch: report.arch,
      listen: report.listen,
    },
    read: report.read,
    flightEndpointUsedForReads: report.flightEndpointUsedForReads,
    offListOperation: report.runSql,
    home: {
      pairedDevice: shown.device?.name ?? null,
      devices: devices.map((d) => d.name),
      activity: activity.map((a) => ({ method: a.method, outcome: a.outcome, who: a.who, name: a.name })),
    },
  };
  writeFileSync(join(run, "result.json"), `${JSON.stringify(result, null, 2)}\n`);

  const checks = [
    ["ran on iOS", report.platform === "ios"],
    ["read a chart card", report.read.card.startsWith("chart:") && report.read.groups > 0],
    ["over libp2p", report.read.path.length > 0],
    ["never through a contact", report.read.path.every((p) => p.transport !== "relay")],
    ["run_sql refused", report.runSql === "device_operation_not_allowed"],
    ["paired on the home", shown.device?.name === "Simulator iPhone" && devices.length === 1],
    ["Activity: node_info", seen("device:node_info", "allowed")],
    ["Activity: analysis_chart", seen("device:analysis_chart", "allowed")],
    ["Activity: run_sql refused", seen("device:run_sql", "denied")],
  ];
  for (const [name, ok] of checks) console.log(`${ok ? "ok  " : "FAIL"} ${name}`);
  console.log(`path: ${report.read.path.map((p) => `${p.transport} ${p.address}${p.dialed ? " (dialed)" : ""}`).join(", ")}`);
  console.log(`result: ${join(run, "result.json")}`);
  if (checks.some(([, ok]) => !ok)) process.exitCode = 1;
} finally {
  rmSync(qrFile, { force: true });
  if (server.exitCode === null) {
    const exited = new Promise((r) => server.once("exit", r));
    server.kill();
    await exited;
  }
  // Only result.json is kept.
  for (const dir of [home, folder, phone]) rmSync(dir, { recursive: true, force: true });
}
