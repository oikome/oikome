// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

// The Windows smoke test (#48), run by .github/workflows/windows.yml on
// windows-latest once the NSIS installer is built:
//
//   node e2e/windows-smoke.mjs [path\to\Oikome_x.y.z_x64-setup.exe]
//
// 1. The installer installs silently, for this account only.
// 2. The app starts its data center, which answers with the app's version.
// 3. A second data center on the same data directory is refused.
// 4. The data center outlives a killed app, and the app opened again
//    attaches to it.
// 5. Quitting the app stops the data center it uses: no process is left.
//
// It also installs the DuckDB extensions and reads a Lance table, and
// uninstalls silently at the end. What needs a person at the desktop (the
// notification area, launch at login, SmartScreen, the firewall, updating
// from a release) is in docs/windows-acceptance.md.

import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") {
  console.error("The Windows smoke test runs on Windows only.");
  process.exit(1);
}

const repository = fileURLToPath(new URL("..", import.meta.url));
const version = /^version = "([^"]+)"/m.exec(readFileSync(join(repository, "Cargo.toml"), "utf8"))[1];
const target = process.env.CARGO_TARGET_DIR ?? join(repository, "target");
const bundles = join(target, "release", "bundle", "nsis");
const installer =
  process.argv[2] ??
  join(
    bundles,
    readdirSync(bundles).find((name) => name.endsWith("-setup.exe")) ??
      (() => {
        throw new Error(`no installer in ${bundles}`);
      })(),
  );

const scratch = mkdtempSync(join(tmpdir(), "oikome-smoke-"));
const installDir = join(scratch, "app");
const app = join(installDir, "oikome-desktop.exe");
const node = join(installDir, "oikome.exe");
const dataDir = join(scratch, "data");
const env = { ...process.env, OIKOME_ROOT: dataDir, OIKOME_SECRET_STORE: "file", RUST_LOG: "info" };

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function step(text) {
  console.log(`\n== ${text}`);
}

function check(condition, message) {
  if (!condition) throw new Error(message);
  console.log(`ok: ${message}`);
}

async function until(what, test, seconds = 120) {
  const deadline = Date.now() + seconds * 1000;
  for (;;) {
    const value = await test();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await sleep(250);
  }
}

/** The processes running `image`, by process id. */
function running(image) {
  const out = spawnSync("tasklist", ["/FI", `IMAGENAME eq ${image}`, "/FO", "CSV", "/NH"], {
    encoding: "utf8",
  }).stdout;
  return out
    .split(/\r?\n/)
    .map((line) => line.split('","'))
    .filter((cells) => cells.length > 1 && cells[0].replace(/^"/, "").toLowerCase() === image)
    .map((cells) => Number(cells[1]));
}

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** What the running data center published in its lock file. */
function lock() {
  try {
    return JSON.parse(readFileSync(join(dataDir, ".oikome", "server.lock"), "utf8"));
  } catch {
    return undefined;
  }
}

/** `GET /version`, as the app asks. */
async function reportedVersion(web) {
  try {
    const response = await fetch(`${web}/version`, { signal: AbortSignal.timeout(2000) });
    return response.ok ? (await response.json()).version : undefined;
  } catch {
    return undefined;
  }
}

function openApp(...args) {
  const child = spawn(app, args, { env, detached: true, stdio: "ignore" });
  child.unref();
  return child;
}

function cleanUp() {
  for (const image of ["oikome-desktop.exe", "oikome.exe"]) {
    spawnSync("taskkill", ["/F", "/T", "/IM", image], { stdio: "ignore" });
  }
}

try {
  step(`1. Install ${installer} silently`);
  // NSIS takes the folder as the last argument, unquoted.
  execFileSync(installer, ["/S", `/D=${installDir}`], { stdio: "inherit" });
  for (const file of [app, node, join(installDir, "duckdb.dll"), join(installDir, "web", "index.html")]) {
    check(existsSync(file), `installed ${file}`);
  }

  step("2. The data center and the app report this version");
  const reported = execFileSync(node, ["--version"], { encoding: "utf8", env }).trim();
  check(reported === `oikome ${version}`, `oikome --version says ${reported}`);

  step("DuckDB's extensions install and load, Lance included");
  const extensions = join(scratch, "extensions");
  const installed = execFileSync(node, ["--root", join(scratch, "sql"), "--extension-dir", extensions, "extensions", "install"], {
    encoding: "utf8",
    env,
  });
  console.log(installed.trim());
  for (const name of ["sqlite", "lance", "duckpgq", "iceberg"]) {
    check(installed.split(/\r?\n/).some((line) => line.startsWith(`${name}\t`)), `${name} installed`);
  }
  const read = execFileSync(
    node,
    [
      "--root",
      join(scratch, "sql"),
      "--extension-dir",
      extensions,
      "sql",
      "CREATE SPACE tracker WITH FORMAT = 'lance'; " +
        "CREATE TABLE tracker.sleep (night DATE, hours DOUBLE); " +
        "INSERT INTO tracker.sleep VALUES (DATE '2026-11-01', 7.5), (DATE '2026-11-02', 6.25); " +
        "SELECT sum(hours) AS total FROM tracker.sleep",
    ],
    { encoding: "utf8", env },
  );
  check(read.includes("13.75"), "a Lance table is written and read");

  const first = openApp();
  const started = await until("the data center to publish its web address", async () => {
    const info = lock();
    return info?.web && (await reportedVersion(info.web)) === version ? info : undefined;
  });
  check(started.desktop_shell === true, `the app started the data center (process ${started.pid})`);

  step("3. A second data center on the same data directory is refused");
  const second = spawnSync(
    node,
    [
      "--root",
      dataDir,
      "serve",
      "--listen",
      "127.0.0.1:0",
      "--p2p-listen",
      "/ip4/127.0.0.1/tcp/0",
      "--no-mdns",
      "--no-port-mapping",
      "--web",
      "--web-listen",
      "127.0.0.1:0",
    ],
    { encoding: "utf8", env, timeout: 60_000 },
  );
  check(second.status !== 0 && second.status !== null, `the second one exited (${second.status})`);
  check(`${second.stdout}${second.stderr}`.includes("already running"), "it says Oikome is already running");
  check(lock()?.pid === started.pid, "the first one still holds the directory");

  step("4. The data center outlives a killed app; the app opened again attaches");
  spawnSync("taskkill", ["/F", "/PID", String(first.pid)], { stdio: "inherit" });
  await until("the app to end", () => !alive(first.pid), 30);
  await sleep(1000);
  check(alive(started.pid), "the data center is still running");
  check((await reportedVersion(started.web)) === version, "and still answers");
  const again = openApp();
  // Attaching is a probe of the lock and one request: give it time.
  await sleep(5000);
  check(alive(again.pid), "the app opened again is running");
  check(lock()?.pid === started.pid, "with the same data center");
  check(running("oikome.exe").length === 1, "and no second one");

  step("5. Quitting the app stops the data center: no process is left");
  spawnSync(app, ["--quit"], { env, stdio: "inherit", timeout: 30_000 });
  await until("the app and the data center to end", () => !alive(again.pid) && !alive(started.pid), 60);
  check(!existsSync(join(dataDir, ".oikome", "web", "login")), "the data center stopped cleanly (its login link is gone)");
  check(running("oikome-desktop.exe").length === 0, "no app process is left");
  check(running("oikome.exe").length === 0, "no data center process is left");

  step("Uninstall silently");
  execFileSync(join(installDir, "uninstall.exe"), ["/S"], { stdio: "inherit" });
  // The uninstaller runs a copy of itself and returns at once.
  await until("the files to be removed", () => !existsSync(node) && !existsSync(app), 120);
  check(true, "the app's files are removed");
  console.log("\nThe Windows smoke test passed.");
} catch (error) {
  console.error(`\nThe Windows smoke test failed: ${error.message}`);
  for (const log of [join(process.env.LOCALAPPDATA ?? "", "app.oikome.desktop", "logs", "oikome.log")]) {
    if (existsSync(log)) console.error(`\n${log}:\n${readFileSync(log, "utf8").slice(-8000)}`);
  }
  process.exitCode = 1;
} finally {
  cleanUp();
  rmSync(scratch, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
}
