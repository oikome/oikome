// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { auditContrast } from "./contrast.mjs";
import { BIN, ENV } from "./node.mjs";

const WEB_ROOT = fileURLToPath(new URL("../apps/web/dist", import.meta.url));
let root;
let server;
let registry;
let base;
let page;

const loginLink = () => readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim();

async function api(operation, body = {}) {
  return page.evaluate(async ([operation, body]) => {
    const response = await fetch(`/api/${operation}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    return response.json();
  }, [operation, body]);
}

test.describe.configure({ mode: "serial", timeout: 120_000 });

test.beforeAll(async ({ browser }) => {
  expect(existsSync(BIN), `${BIN} (cargo node)`).toBe(true);
  expect(existsSync(join(WEB_ROOT, "index.html")), "build apps/web first (npm run build)").toBe(true);
  const platform = process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : "linux";
  const registryManifest = {
    id: "registry-stable",
    name: "Registry Stable",
    by: "Oikome",
    version: "1.0.0",
    minAppVersion: "0.1.0",
    platforms: { [platform]: "stable" },
    capabilities: { cards: [{ id: "card", name: "Registry Stable", reads: "Anything", shape: "any", width: 4, height: 200, entry: "index.html" }] },
  };
  registry = http.createServer((request, response) => {
    if (request.url !== "/index.json") {
      response.statusCode = 404;
      response.end();
      return;
    }
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({
      schemaVersion: 1,
      categories: [],
      plugins: [{ manifest: registryManifest, download: `${registryBase}/registry-stable.zip`, sha256: "0".repeat(64), bytes: 1 }],
    }));
  });
  await new Promise((resolve) => registry.listen(0, "127.0.0.1", resolve));
  const registryBase = `http://127.0.0.1:${registry.address().port}`;
  root = mkdtempSync(join(tmpdir(), "oikome-plugin-platforms-"));
  server = spawn(BIN, [
    "--root", root, "serve", "--listen", "127.0.0.1:0", "--p2p-listen", "/ip4/127.0.0.1/tcp/0",
    "--no-mdns", "--no-port-mapping", "--web", "--web-listen", "127.0.0.1:0", "--web-root", WEB_ROOT,
  ], {
    stdio: ["ignore", "inherit", "inherit"],
    env: { ...ENV, OIKOME_PLUGIN_REGISTRY_INDEX: `${registryBase}/index.json`, OIKOME_PLUGIN_DOWNLOAD_PREFIX: `${registryBase}/` },
  });
  for (let i = 0; !existsSync(join(root, ".oikome", "web", "login")); i++) {
    if (i === 200 || server.exitCode !== null) throw new Error("the node did not start its web app");
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  base = new URL(loginLink()).origin;
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  page = await context.newPage();
});

test.afterAll(async () => {
  await page?.context().close();
  server?.kill();
  registry?.close();
  if (root) rmSync(root, { recursive: true, force: true });
});

test("a folder plugin shows Beta only on its Plugins entry", async ({}, testInfo) => {
  await page.goto(loginLink());
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("heading", { name: "Save Your Recovery Key" })).toBeVisible({ timeout: 30_000 });
  await page.getByLabel("I've stored it somewhere safe").check();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Get Started" }).click();

  const platform = process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : "linux";
  const packages = mkdtempSync(join(tmpdir(), "oikome-plugin-folders-"));
  try {
    for (const [id, name, support] of [["amber-plugin", "Amber Plugin", "beta"], ["cedar-plugin", "Cedar Plugin", "stable"]]) {
      const folder = join(packages, id);
      mkdirSync(folder);
      writeFileSync(join(folder, "index.html"), "<!doctype html><html><head></head><body>Ready</body></html>");
      writeFileSync(join(folder, "oikome-plugin.json"), JSON.stringify({
        id, name, by: "Test", version: "1.0.0", minAppVersion: "0.1.0", platforms: { [platform]: support },
        reads: { what: "Anything", shape: "any" },
      }));
      const installed = await api("install_plugin", { path: folder });
      expect(installed.id).toBe(id);
    }
    const info = await api("node_info");
    await api("set_home_cards", { cards: [...(info.homeCards ?? []), { id: "plugin:amber-plugin", width: 4 }, { id: "plugin:cedar-plugin", width: 4 }] });

    await page.goto(`${base}/plugins`);
    const amber = page.locator("tbody tr", { hasText: "Amber Plugin" });
    const cedar = page.locator("tbody tr", { hasText: "Cedar Plugin" });
    await expect(amber.locator(".screen-plugin-name__name").getByText("Beta", { exact: true })).toBeVisible();
    await expect(cedar.locator(".screen-plugin-name__name").getByText("Beta", { exact: true })).toHaveCount(0);

    for (const theme of ["ink", "bold"]) {
      await page.evaluate((theme) => localStorage.setItem("oikome.theme", theme), theme);
      await page.reload();
      await expect(amber.locator(".screen-plugin-name__name").getByText("Beta", { exact: true })).toBeVisible();
      expect(await page.evaluate(auditContrast), `${theme} desktop contrast`).toEqual([]);
      await page.screenshot({ path: testInfo.outputPath(`plugins-${theme}-desktop.png`), fullPage: true, animations: "disabled" });
      await page.setViewportSize({ width: 390, height: 844 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
      expect(await page.evaluate(auditContrast), `${theme} phone contrast`).toEqual([]);
      await page.screenshot({ path: testInfo.outputPath(`plugins-${theme}-phone.png`), fullPage: true, animations: "disabled" });
      await page.setViewportSize({ width: 1280, height: 800 });
    }

    await page.goto(`${base}/`);
    await expect(page.getByRole("region", { name: "Amber Plugin" })).toBeVisible();
    await expect(page.getByRole("region", { name: "Cedar Plugin" })).toBeVisible();
    await expect(page.locator(".screen-plugin").getByText("Beta", { exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "Arrange" }).click();
    await page.getByRole("button", { name: "Add a Card" }).click();
    await expect(page.getByRole("dialog", { name: "Add a Card" }).getByText("Beta", { exact: true })).toHaveCount(0);
  } finally {
    rmSync(packages, { recursive: true, force: true });
  }
});
