// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// A real data center on this computer for the phone's checks: `oikome serve`
// on a fresh folder under tests/.generated (secrets in its private file,
// loopback only, its own addresses counted as the internet so the phone
// connects as from outside), and the owner's web API to fill it.
//
// The login link stays in its file and in this process; nothing secret is
// printed.

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { BIN, ENV } from "../../../e2e/node.mjs";

export const REPO = fileURLToPath(new URL("../../..", import.meta.url));

export function fail(message) {
  throw new Error(message);
}

/** Starts a data center in tests/.generated/<name>/<now>; `stop()` ends it and removes its folder. */
export async function startHome(name) {
  if (!existsSync(BIN)) fail(`${BIN} is missing (cargo node)`);
  const run = join(REPO, "tests", ".generated", name, String(Date.now()));
  const home = join(run, "home");
  mkdirSync(home, { recursive: true });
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
  const stop = async () => {
    if (server.exitCode === null) {
      const exited = new Promise((r) => server.once("exit", r));
      server.kill();
      await exited;
    }
    rmSync(home, { recursive: true, force: true });
  };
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
    const api = async (operation, body = {}) => {
      const response = await fetch(`${base}/api/${operation}`, {
        method: "POST",
        headers: { origin: base, cookie, "content-type": "application/json" },
        body: JSON.stringify(body),
      });
      const text = await response.text();
      if (!response.ok) fail(`${operation}: ${response.status} ${text}`);
      return text ? JSON.parse(text) : null;
    };
    return { run, api, stop };
  } catch (error) {
    await stop();
    throw error;
  }
}
