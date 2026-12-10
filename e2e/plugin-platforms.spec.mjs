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
let catalog;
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
  // A catalog with one plugin for this system and one only for another;
  // neither is added, so their packages are never fetched.
  let files = {};
  catalog = http.createServer((request, response) => {
    if (!files[request.url]) {
      response.statusCode = 404;
      response.end();
      return;
    }
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify(files[request.url]));
  });
  await new Promise((resolve) => catalog.listen(0, "127.0.0.1", resolve));
  const catalogBase = `http://127.0.0.1:${catalog.address().port}`;
  const other = platform === "linux" ? "windows" : "linux";
  const now = new Date().toISOString();
  const listed = (id, name, platforms) => ({
    id,
    name,
    by: "Oikome",
    description: `${name}, for the platform test.`,
    category: "photos",
    tags: [],
    kinds: ["cards"],
    reads: ["Anything"],
    official: true,
    source: `https://github.com/oikome/oikome-plugins/tree/main/packages/${id}`,
    translations: {},
    listedAt: now,
    updatedAt: now,
    versions: [{
      version: "1.0.0",
      minAppVersion: "0.1.0",
      platforms,
      domains: [],
      notes: "",
      publishedAt: now,
      download: `${catalogBase}/${id}-1.0.0.zip`,
      sha256: "0".repeat(64),
      bytes: 1,
    }],
  });
  files = {
    "/catalog.json": {
      schemaVersion: 2,
      generatedAt: now,
      categories: [{ id: "photos", names: { en: "Photos" } }],
      plugins: [
        listed("catalog-stable", "Catalog Stable", { [platform]: "stable" }),
        listed("other-system", "Other System", { [other]: "stable" }),
      ],
    },
    "/status.json": { deprecated: [], removed: [], blocked: [] },
    "/downloads.json": { downloads: { "catalog-stable": 42 } },
  };
  root = mkdtempSync(join(tmpdir(), "oikome-plugin-platforms-"));
  server = spawn(BIN, [
    "--root", root, "serve", "--listen", "127.0.0.1:0", "--p2p-listen", "/ip4/127.0.0.1/tcp/0",
    "--no-mdns", "--no-port-mapping", "--web", "--web-listen", "127.0.0.1:0", "--web-root", WEB_ROOT,
  ], {
    stdio: ["ignore", "inherit", "inherit"],
    env: { ...ENV, OIKOME_PLUGIN_CATALOG: `${catalogBase}/catalog.json`, OIKOME_PLUGIN_DOWNLOAD_PREFIX: `${catalogBase}/` },
  });
  for (let i = 0; !existsSync(join(root, ".oikome", "web", "login")); i++) {
    if (i === 200 || server.exitCode !== null) throw new Error("the node did not start its web app");
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  base = new URL(loginLink()).origin;
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  page = await context.newPage();
  page.on("pageerror", (e) => console.error(`[page] ${e.message}`));
});

test.afterAll(async () => {
  await page?.context().close();
  server?.kill();
  catalog?.close();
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

test("Browse offers only the catalog's plugins that run on this system", async ({}, testInfo) => {
  expect((await api("check_plugins")).waiting).toBe(0);
  await page.goto(`${base}/plugins?tab=browse`);
  const stable = page.locator(".screen-catalog-card", { hasText: "Catalog Stable" }).first();
  await expect(stable).toContainText("42 downloads");
  await expect(page.locator(".screen-catalog-card", { hasText: "Other System" })).toHaveCount(0);
  for (const theme of ["ink", "bold"]) {
    await page.evaluate((theme) => localStorage.setItem("oikome.theme", theme), theme);
    await page.reload();
    await expect(stable).toBeVisible();
    expect(await page.evaluate(auditContrast), `${theme} Browse desktop contrast`).toEqual([]);
    await page.screenshot({ path: testInfo.outputPath(`browse-${theme}-desktop.png`), fullPage: true, animations: "disabled" });
    await page.setViewportSize({ width: 390, height: 844 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    expect(await page.evaluate(auditContrast), `${theme} Browse phone contrast`).toEqual([]);
    await page.screenshot({ path: testInfo.outputPath(`browse-${theme}-phone.png`), fullPage: true, animations: "disabled" });
    await page.setViewportSize({ width: 1280, height: 800 });
  }
});
