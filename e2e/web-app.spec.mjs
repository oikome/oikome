// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

// The web app (M1c exit criteria), in Chromium against a real local node:
// `oikome serve --web --web-root apps/web/dist` on an empty data directory.
// First run (a name already filled in, the recovery key, the examples it
// leaves), the examples opened as photos, notes and a table, a collection of
// one's own, a share with a contact (a second data center, in a browser of
// its own) who adds the invite, reads the collection and leaves it after
// the share is stopped, the contact's reads and refusal in Activity, and
// every screen at desktop
// and phone width without sideways scrolling and with readable text (WCAG
// AA). No fake data: everything goes through the node.

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import dgram from "node:dgram";
import {
  appendFileSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import http from "node:http";
import { homedir, tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { auditContrast } from "./contrast.mjs";
import { createBucket, startRustfs } from "./rustfs.mjs";
import { BIN, ENV, TARGET, oikome } from "./node.mjs";

const WEB_ROOT = fileURLToPath(new URL("../apps/web/dist", import.meta.url));

test.describe.configure({ mode: "serial", timeout: 120_000 });

let owner;
let contact;
let server;
let contactServer;
let catalogServer;
let catalogRoot;
let base;
let context;
let page;
let contactContext;
/** Bob's page, on his own data center, from the share test on. */
let bob;
let bobBase;

const loginLink = () => readFileSync(join(owner, ".oikome", "web", "login"), "utf8").trim();

/** Start the data center at `root` with its web app; resolves once it can be logged in to. */
async function serveWeb(root, env = ENV, extra = []) {
  const child = spawn(
    BIN,
    [
      "--root",
      root,
      "serve",
      "--listen",
      "127.0.0.1:0",
      "--p2p-listen",
      "/ip4/127.0.0.1/tcp/0",
      "--no-mdns",
      // Never the router of the computer the tests run on.
      "--no-port-mapping",
      ...extra,
      "--web",
      "--web-listen",
      "127.0.0.1:0",
      "--web-root",
      WEB_ROOT,
    ],
    { stdio: ["ignore", "inherit", "inherit"], env },
  );
  for (let i = 0; !existsSync(join(root, ".oikome", "web", "login")); i++) {
    if (i === 200 || child.exitCode !== null) throw new Error("the node did not start its web app");
    await new Promise((r) => setTimeout(r, 100));
  }
  return child;
}

/**
 * How far the page scrolls sideways, and the innermost elements sticking out
 * past its right edge, so a failure says which.
 */
const sideways = () =>
  page.evaluate(() => {
    const vw = window.innerWidth;
    const over = document.documentElement.scrollWidth - vw;
    const out = (e) => e.getBoundingClientRect().right > vw + 0.5;
    const culprits =
      over <= 0
        ? []
        : [...document.querySelectorAll("body *")]
            .filter((e) => out(e) && ![...e.children].some(out))
            .slice(0, 4)
            .map((e) => `${e.tagName.toLowerCase()}.${String(e.className).split(" ")[0]} "${(e.textContent ?? "").trim().slice(0, 40)}"`);
    return { over, culprits: culprits.join(", ") };
  });

/** Call the node's API from the page, as the app does. */
const api = (op, body = {}) =>
  page.evaluate(
    async ([op, body]) => {
      const res = await fetch(`/api/${op}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      });
      return res.json();
    },
    [op, body],
  );

/** A real file collection with one analysis table and fourteen rows. */
async function chartWorkspace(name) {
  const root = mkdtempSync(join(tmpdir(), `oikome-${name}-`));
  const csv = join(root, "spending.csv");
  const rows = ["date,category,amount,title"];
  for (let day = 1; day <= 14; day++) {
    rows.push(`2026-01-${String(day).padStart(2, "0")},${day % 2 ? "Eating out" : "Groceries"},${day * 2}.50,Lunch ${day}`);
  }
  writeFileSync(csv, rows.join("\n") + "\n");
  await api("view_in_place", { path: root, name });
  await api("build_analysis", { space: name, tables: ["spending"] });
  return { name, root, csv };
}

async function removeChartWorkspace(workspace) {
  const info = await api("node_info");
  const cards = (info.homeCards ?? []).filter((card) => card.chart?.space !== workspace.name);
  if (cards.length !== (info.homeCards ?? []).length) await api("set_home_cards", { cards });
  await api("drop_space", { space: workspace.name });
  rmSync(workspace.root, { recursive: true, force: true });
}

const chartCard = (info, name, view) => info.homeCards?.find((card) => card.chart?.space === name && (!view || card.chart.view === view));

/**
 * The package of one of Oikome's own plugins this build comes with: build.rs
 * keeps it under the target directory, or takes it from OIKOME_BUILT_IN_PLUGINS.
 */
function builtInPackage(id) {
  for (const dir of [process.env.OIKOME_BUILT_IN_PLUGINS, join(TARGET, "built-in-plugins")]) {
    if (!dir || !existsSync(dir)) continue;
    const found = readdirSync(dir).filter((name) => name.startsWith(`${id}-`) && name.endsWith(".zip")).sort().pop();
    if (found) return join(dir, found);
  }
  throw new Error(`no ${id} package: build Oikome first, which downloads it`);
}

/**
 * A real local HTTP plugin catalog with one community package, with no mocks
 * in the app: Photo memories' files under another name.
 */
async function serveCatalog() {
  catalogRoot = mkdtempSync(join(tmpdir(), "oikome-catalog-"));
  const packageDir = join(catalogRoot, "package");
  mkdirSync(packageDir);
  execFileSync("python3", [
    "-I",
    "-c",
    "import sys,zipfile\nzipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])",
    builtInPackage("photo-memories"),
    packageDir,
  ]);
  const { translations: _, homeByDefault: __, ...photos } = JSON.parse(readFileSync(join(packageDir, "oikome-plugin.json"), "utf8"));
  const manifest = { ...photos, id: "trip-photos", name: "Trip Photos", by: "Test", version: "1.0.0" };
  writeFileSync(join(packageDir, "oikome-plugin.json"), JSON.stringify(manifest));
  const archive = join(catalogRoot, "trip-photos-1.0.0.zip");
  execFileSync("python3", [
    "-I",
    "-c",
    "import pathlib,sys,zipfile\nwith zipfile.ZipFile(sys.argv[2], 'w', zipfile.ZIP_DEFLATED) as z:\n  for p in pathlib.Path(sys.argv[1]).iterdir(): z.write(p, p.name)",
    packageDir,
    archive,
  ]);
  const bytes = readFileSync(archive);
  let files = {};
  const server = http.createServer((request, response) => {
    if (files[request.url]) {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify(files[request.url]));
    } else if (request.url === "/trip-photos-1.0.0.zip") {
      response.end(bytes);
    } else {
      response.statusCode = 404;
      response.end();
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const catalogBase = `http://127.0.0.1:${server.address().port}`;
  const now = new Date().toISOString();
  files = {
    "/catalog.json": {
      schemaVersion: 2,
      generatedAt: now,
      categories: [{ id: "photos", names: { en: "Photos" } }],
      plugins: [{
        id: manifest.id,
        name: manifest.name,
        by: manifest.by,
        description: manifest.description,
        category: "photos",
        tags: [],
        kinds: ["cards"],
        reads: [manifest.capabilities.cards[0].reads],
        official: false,
        source: "https://github.com/oikome/oikome-plugins/tree/main/packages/trip-photos",
        translations: {},
        listedAt: now,
        updatedAt: now,
        versions: [{
          version: manifest.version,
          minAppVersion: manifest.minAppVersion,
          platforms: manifest.platforms,
          domains: [],
          notes: "The first version.",
          publishedAt: now,
          download: `${catalogBase}/trip-photos-1.0.0.zip`,
          sha256: createHash("sha256").update(bytes).digest("hex"),
          bytes: bytes.length,
        }],
      }],
    },
    "/status.json": { deprecated: [], removed: [], blocked: [] },
    "/downloads.json": { downloads: { "trip-photos": 1280 } },
  };
  return server;
}

test.beforeAll(async ({ browser }) => {
  expect(existsSync(BIN), `${BIN} (cargo build -p oikome-server)`).toBe(true);
  expect(existsSync(join(WEB_ROOT, "index.html")), "build apps/web first (npm run build)").toBe(true);
  owner = mkdtempSync(join(tmpdir(), "oikome-app-"));
  contact = mkdtempSync(join(tmpdir(), "oikome-app-contact-"));
  let openerEnv = ENV;
  if (process.platform !== "win32") {
    const openerBin = join(owner, "opener-bin");
    mkdirSync(openerBin);
    const opener = join(openerBin, process.platform === "darwin" ? "open" : "xdg-open");
    writeFileSync(opener, `#!/bin/sh\nprintf '%s|%s\\n' "$#" "$*" > "${join(owner, "open-with.log")}"\n`, { mode: 0o755 });
    openerEnv = { ...ENV, PATH: `${openerBin}:${ENV.PATH ?? ""}` };
  }
  catalogServer = await serveCatalog();
  const catalogBase = `http://127.0.0.1:${catalogServer.address().port}`;
  openerEnv = {
    ...openerEnv,
    OIKOME_PLUGIN_CATALOG: `${catalogBase}/catalog.json`,
    OIKOME_PLUGIN_DOWNLOAD_PREFIX: `${catalogBase}/`,
  };
  server = await serveWeb(owner, openerEnv);
  base = new URL(loginLink()).origin;
  context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: base });
  page = await context.newPage();
  page.on("pageerror", (e) => console.error(`[page] ${e.message}`));
});

test.afterAll(async () => {
  await context?.close();
  await contactContext?.close();
  server?.kill();
  contactServer?.kill();
  catalogServer?.close();
  for (const dir of [owner, contact, catalogRoot]) if (dir) rmSync(dir, { recursive: true, force: true });
});

test("first run: name the data center and save its recovery key", async () => {
  await page.goto(loginLink());
  await expect(page.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
  // The language comes first, as the examples are written in it: English
  // here, like this browser; another one redraws the page at once.
  const language = page.getByLabel("Language");
  await expect(language).toHaveValue("en");
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await language.selectOption("de");
  await expect(page.locator("html")).toHaveAttribute("lang", "de");
  await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("Welcome to Oikome");
  await page.getByLabel("Sprache").selectOption("en");
  await expect(page.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
  // A lazy Continue is a fine answer: the name is filled in already.
  // The storage choices also mention a user name: the field is "Name" exactly.
  const name = page.getByLabel("Name", { exact: true });
  await expect(name).toHaveValue("My data center");
  // Where collections are kept is chosen already: Local, on this computer.
  await expect(page.getByRole("radio", { name: /^Local/ })).toBeChecked();
  // Other places can be added beside it; the dialog starts at its kinds, a
  // folder the owner picks.
  await page.getByRole("button", { name: /^Add another place/ }).click();
  const another = page.getByRole("dialog", { name: "Add Storage" });
  await expect(another.getByRole("radio", { name: /^Folder/ })).toBeChecked();
  await expect(another).toContainText("No folder chosen yet");
  await expect(another.getByRole("button", { name: "Choose…" })).toBeVisible();
  await another.getByRole("button", { name: "Cancel" }).click();
  await name.fill("Home");
  await page.getByRole("button", { name: "Continue" }).click();

  // Continue names the data center, prepares where collections go and adds
  // the examples: real work, which on a shared CI runner, beside the
  // acceptance workspace being seeded, takes longer than expect's 5 seconds.
  await expect(page.getByRole("heading", { name: "Save Your Recovery Key" })).toBeVisible({
    timeout: 30_000,
  });
  const key = page.locator(".oik-copy__value").first();
  await expect(key).toHaveText(/^([0-9A-Z]{4}-){13}[0-9A-Z]{4}$/);
  // One crimson action at a time: Download until the key is stored, then Continue.
  await expect(page.getByRole("button", { name: "Download Key File" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Continue" })).toHaveCount(0);
  await page.getByLabel("I've stored it somewhere safe").check();
  await page.getByRole("button", { name: "Continue" }).click();

  await expect(page.getByRole("heading", { name: "You're All Set" })).toBeVisible();
  await page.getByRole("button", { name: "Get Started" }).click();
  await expect(page).toHaveURL(`${base}/`);
  await expect(
    page.getByRole("heading", { name: /^Good (morning|afternoon|evening)$/, level: 1 }),
  ).toBeVisible();
  const activity = page.getByRole("region", { name: "Recent Activity" });
  await expect(activity).toContainText("You set up this data center");
  await expect(activity).toContainText("You added the examples");
  // The data center starts with the examples, once: they show on Home,
  // with two of their charts. A debug node on a shared CI runner is still
  // making the photos' thumbnails while Home reads them, so give it time.
  const reading = { timeout: 30_000 };
  await expect(page.getByText(/^(getting-started|brand-deals|tiktok-analytics|photo-library) · /).first()).toBeVisible(reading);
  await expect(page.locator("section.screen-home-chart[aria-label='Followers']")).toBeVisible(reading);
  await expect(page.locator("section.screen-home-chart[aria-label='Revenue by month']")).toBeVisible(reading);
  await expect(page.getByText("Back up your recovery key")).toHaveCount(0);
  await expect(page.locator(".screen-node__name")).toHaveText("Home");
});

test("Get Started on Home ticks each step as it is done, and goes when closed", async () => {
  await page.goto(`${base}/`);
  const start = page.getByRole("region", { name: "Get Started" });
  await expect(start).toContainText("Get started · 0 of 3");
  // The next step has the one primary button; asking waits for an agent.
  await expect(start.getByRole("button", { name: "Add Files" })).toHaveClass(/oik-button--primary/);
  await expect(start.getByRole("button", { name: "Connect MCP Client" })).not.toHaveClass(/oik-button--primary/);
  await expect(start.getByRole("button", { name: "Copy the Question" })).toBeDisabled();

  // A folder of one's own ticks the first; the examples don't.
  const folder = join(owner, "start-notes");
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "Plan.md"), "Visit Kashgar in spring.\n");
  await api("view_in_place", { path: folder, name: "start-notes" });
  await page.reload();
  await expect(start).toContainText("Get started · 1 of 3");
  await expect(start.getByRole("button", { name: "Add Files" })).toHaveCount(0);
  await expect(start.getByRole("button", { name: "Connect MCP Client" })).toHaveClass(/oik-button--primary/);

  // An agent with its key is connected, before its command is run; the
  // question names what it may read.
  const connected = await api("connect_assistant", { name: "Starter", app: "other", collections: ["start-notes"] });
  try {
    await page.reload();
    await expect(start).toContainText("Get started · 2 of 3");
    const question = "Summarize what’s in my start-notes collection in Oikome.";
    await expect(start).toContainText(`Try: “${question}”`);
    await start.getByRole("button", { name: "Copy the Question" }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Question copied.");
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(question);

    // Its first search ticks the last, read again when the window comes back.
    const searched = await mcp(`${base}/mcp`, connected.token, "tools/call", {
      name: "search",
      arguments: { query: "Kashgar" },
    });
    expect(searched.status).toBe(200);
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(start).toContainText("You’re set up.");
    await start.getByRole("button", { name: "Done" }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Get Started is off Home.");
    await expect(start).toHaveCount(0);
    expect((await api("node_info")).homeCards.some((card) => card.id === "start")).toBe(false);
  } finally {
    await api("remove_assistant", { id: connected.assistant.id });
    await api("drop_space", { space: "start-notes" });
    rmSync(folder, { recursive: true, force: true });
    // Home as the first run left it, for the tests that read it next.
    await page.goto(`${base}/`);
  }
});

test("Settings leaves RAW XMP sidecars off until turned on and saves the choice", async () => {
  await page.goto(`${base}/settings`);
  const sidecars = page.getByRole("region", { name: "RAW XMP sidecars" });
  await expect(sidecars).toContainText("the RAW file itself never changes.");
  const toggle = sidecars.getByRole("switch", {
    name: "Write tags to XMP sidecars beside RAW files",
  });
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(toggle).toBeChecked();
  await expect.poll(async () => (await api("xmp_sidecars")).enabled).toBe(true);
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await expect.poll(async () => (await api("xmp_sidecars")).enabled).toBe(false);
  await page.goto(`${base}/`);
});

test("the examples open as photos, notes and tables; a collection of one's own", async () => {
  // Home counts what the four folders keep: their 48 files.
  await expect(page.locator(".screen-figure", { hasText: "Things kept" }).locator(".screen-figure__value")).toHaveText("48");
  // Four folders, one story.
  await page.getByRole("link", { name: "Collections" }).first().click();
  await expect(page.locator(".screen-cover")).toHaveCount(4);
  await expect(page.locator(".screen-cover .oik-tag")).toHaveCount(0);
  // A folder viewed where it is looks like one, and says where it is first.
  const libraryCover = page.locator(".screen-cover", { hasText: "photo-library" });
  await expect(libraryCover.locator(".screen-cover__chip")).toHaveText("Folder");
  await expect(libraryCover.locator(".screen-cover__meta")).toHaveText(/^Local · 15 photos/);
  // A folder shows what it holds itself first: the guide, its articles
  // rather than the pictures in their folder, counted with them as files.
  const guideCover = page.locator(".screen-cover", { hasText: "getting-started" });
  await expect(guideCover.locator(".screen-paper")).toBeVisible();
  await expect(guideCover.locator(".screen-cover__meta")).toHaveText(/^Local · 19 files/);

  await page.getByRole("link", { name: /^photo-library/ }).click();
  await expect(page).toHaveURL(/\/collections\/photo-library$/);
  // As in a file manager: its folders, then its files, a tile each, a photo
  // showing itself (real images, decoded).
  await expect(page.locator(".screen-subfolders .screen-cover__title")).toHaveText(["Inspiration", "Landscape", "Portrait"]);
  const photos = page.locator(".screen-ftile img");
  await expect(photos).toHaveCount(2);
  await expect
    .poll(() => photos.evaluateAll((imgs) => imgs.every((img) => img.naturalWidth > 0)))
    .toBe(true);
  // Opened under its file name.
  await page.locator("a.screen-ftile", { hasText: "duku-highway.jpg" }).click();
  const duku = page.getByRole("dialog", { name: "duku-highway.jpg" });
  await expect(duku).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(duku).toHaveCount(0);

  // A year of numbers: CSV files read where they are, their analysis
  // tables made already.
  await page.locator(".screen-back").click();
  await page.getByRole("link", { name: /^tiktok-analytics/ }).click();
  await expect(page.locator(".screen-ftile__name")).toHaveText(["daily.csv", "revenue.csv", "shop.csv", "videos.csv"]);
  await page.getByRole("radio", { name: "Analysis", exact: true }).click();
  await expect(page.getByText("tiktok-analytics.daily", { exact: true })).toBeVisible();

  // Brand deals: a note links to a logo and a PDF beside it, each opened
  // where it is.
  await page.goto(`${base}/collections/brand-deals`);
  await expect(page.locator(".screen-subfolders .screen-cover__title")).toHaveText(["Briefs"]);
  await page.goto(`${base}/collections/brand-deals?table=files&item=${encodeURIComponent("Deal checklist.md")}`);
  const checklist = page.getByRole("dialog", { name: "Deal checklist.md" });
  // The block with its date at the top is read for the date, not shown.
  await expect(checklist.getByRole("heading", { name: "Deal checklist", exact: true })).toBeVisible();
  await expect(checklist).not.toContainText("date: 2026-11-25");
  await checklist.getByRole("link", { name: "logo", exact: true }).click();
  const logo = page.getByRole("dialog", { name: "Logo.svg" }).getByRole("img", { name: "Logo" });
  await expect.poll(() => logo.evaluate((element) => element.naturalWidth)).toBe(512);
  await page.goBack();
  await checklist.getByRole("link", { name: "media kit" }).click();
  await expect(page.getByRole("dialog", { name: "Media kit 2026.pdf" })).toBeVisible();

  // The guide reads in order.
  await page.goto(`${base}/collections`);
  await page.getByRole("link", { name: /^getting-started/ }).click();
  await expect(page.locator(".screen-ftile__text")).toHaveCount(5);
  await expect(page.locator(".screen-ftile__text").first()).toContainText("Oikome brings the files on your computer together");

  await page.locator(".screen-back").click();
  // One's own: made here, kept on this computer, filled through the node.
  await page.getByRole("button", { name: "New Collection" }).first().click();
  await expect(page.getByRole("dialog").getByText("Local", { exact: true })).toBeVisible();
  await page.getByLabel("Name").fill("notes");
  await page.getByRole("button", { name: "Create" }).click();
  await expect(page).toHaveURL(/\/collections\/notes$/);
  await expect(page.getByRole("heading", { name: "No Data Yet" })).toBeVisible();
  await api("run_sql", {
    sql:
      "CREATE TABLE notes.memos (id BIGINT NOT NULL, body VARCHAR); " +
      "INSERT INTO notes.memos VALUES (1, 'buy milk'), (2, 'call mum')",
  });
  await page.reload();
  const rows = page.getByRole("table", { name: "memos" });
  await expect(rows.getByRole("cell", { name: "buy milk" })).toBeVisible();
  await expect(rows.getByRole("cell", { name: "call mum" })).toBeVisible();
  // Two rows fit on one page: no pager.
  await expect(page.getByText("Rows 1–2")).toHaveCount(0);
});

test("the examples are files: edit one, read it again, and it shows", async () => {
  // Like a notes app's vault: plain files in the data folder, read where
  // they are.
  expect(existsSync(join(owner, "Examples", "photo-library", "Landscape", "captions.csv"))).toBe(true);
  expect(existsSync(join(owner, "Examples", "tiktok-analytics", "daily.csv"))).toBe(true);

  // A note added to the guide's folder shows once the folder is read again.
  writeFileSync(join(owner, "Examples", "getting-started", "8 Ferry.md"), "Take the ferry to Cacilhas at sunset.\n");
  await page.goto(`${base}/collections/getting-started`);
  await expect(page.locator(".screen-facts")).toContainText("Examples/getting-started");
  await page.getByRole("button", { name: "Read Again" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Read getting-started again.");
  await expect(page.getByText("Take the ferry to Cacilhas at sunset.")).toBeVisible();
});

test("a source reads a file into a table, again when asked; paused, removed and added back", async () => {
  // A bank's export, read into a collection of its own; kept for the tests
  // after this one.
  const spendingCsv = join(owner, "bank", "spending.csv");
  mkdirSync(join(owner, "bank"), { recursive: true });
  writeFileSync(
    spendingCsv,
    "title,date,category,amount\nMetro to the airport,2025-11-09,Transport,1.85\nPastel de nata,2025-11-08,Food,1.40\n",
  );
  await api("create_space", { name: "spending", kind: "transactional" });
  const read = async () => (await api("list_sources")).find((source) => source.name === "spending")?.pulledAtMs ?? 0;
  expect((await api("add_source", { kind: "csv", path: spendingCsv, space: "spending" })).name).toBe("spending");
  await expect.poll(read, { timeout: 15_000 }).toBeGreaterThan(0);
  await page.goto(`${base}/collections/spending`);
  const spending = page.getByRole("table", { name: "spending" });
  await expect(spending.getByRole("cell", { name: "Metro to the airport" })).toBeVisible();
  await expect(spending.getByRole("cell", { name: "1.85", exact: true })).toBeVisible();
  // Days are shown as they were written, in any time zone.
  await expect(spending.getByRole("cell", { name: "Nov 9, 2025" }).first()).toBeVisible();

  appendFileSync(spendingCsv, "Coffee at the airport,2025-11-09,Food,2.50\n");
  await page.goto(`${base}/sources`);
  const sources = page.getByRole("table", { name: "Sources" });
  await expect(sources.locator("tbody tr")).toHaveCount(1);
  await expect(sources.getByText("Up to date").first()).toBeVisible();
  await page.getByRole("button", { name: "Sync now: spending.csv" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Read spending.csv again.");
  await page.goto(`${base}/collections/spending`);
  await expect(page.locator(".screen-facts")).toContainText("bank/spending.csv");
  const sourcePath = page.locator(".screen-facts__from a");
  await expect(sourcePath).toHaveCSS("border-bottom-style", "solid");
  await expect(sourcePath).toHaveCSS("white-space", "nowrap");
  const sourceTail = sourcePath.locator(".screen-path-value__tail");
  await expect(sourceTail).toHaveText("bank/spending.csv");
  await expect.poll(() => sourceTail.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
  await expect(sourcePath.locator("span[title]")).toHaveAttribute("title", realpathSync(spendingCsv));
  await expect(
    page.getByRole("table", { name: "spending" }).getByRole("cell", { name: "Coffee at the airport" }),
  ).toBeVisible();

  // Paused, a source stays listed; removed (after a question), its
  // collection stays, and adding the file again puts it back there.
  await page.goto(`${base}/sources`);
  const row = sources.locator("tbody tr").filter({ hasText: "spending" });
  const more = () => page.getByRole("button", { name: "More actions for spending.csv" }).click();
  await more();
  await page.getByRole("menuitem", { name: "Pause" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Paused spending.csv.");
  await expect(row).toContainText("Paused");
  await more();
  await page.getByRole("menuitem", { name: "Resume" }).click();
  await expect(row).toContainText("Up to date");
  await more();
  await page.getByRole("menuitem", { name: "Remove Source…" }).click();
  await page.getByRole("dialog", { name: "Remove spending.csv?" }).getByRole("button", { name: "Remove" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Removed spending.csv.");
  await expect(sources.locator("tbody tr")).toHaveCount(0);
  const back = await api("add_source", { kind: "csv", path: spendingCsv, space: "spending" });
  expect(back.name).toBe("spending");

  // Its page: what it did lately, how often it reads, paused with a switch,
  // and removed from there too.
  await page.reload();
  await more();
  await page.getByRole("menuitem", { name: "Open Details" }).click();
  await expect(page).toHaveURL(`${base}/sources/spending`);
  await expect(page.getByRole("heading", { name: "spending.csv", level: 1 })).toBeVisible();
  await expect(page.getByRole("region", { name: "Recent syncs" })).toContainText("Done");
  const pause = page.getByRole("switch", { name: "Pause this source" });
  await pause.click();
  await expect(pause).toHaveAttribute("aria-checked", "true");
  await expect(page.locator(".screen-facts")).toContainText("Paused");
  await pause.click();
  await expect(page.locator(".screen-facts")).toContainText("Up to date");
  const hourly = page.getByRole("radiogroup", { name: "Check for new" }).getByRole("radio", { name: "Hourly" });
  await hourly.click();
  await expect(hourly).toHaveAttribute("aria-checked", "true");
  await page.getByRole("button", { name: "Remove Source" }).click();
  await page.getByRole("dialog", { name: "Remove spending.csv?" }).getByRole("button", { name: "Remove" }).click();
  await expect(page).toHaveURL(`${base}/sources`);
  await expect(sources.locator("tbody tr")).toHaveCount(0);
  await api("add_source", { kind: "csv", path: spendingCsv, space: "spending" });
});

test("a CSV source becomes its file in a file collection, with an analysis table", async () => {
  const dir = mkdtempSync(join(homedir(), "oikome-convert-"));
  try {
    const csv = join(dir, "meter.csv");
    writeFileSync(csv, "day,kwh,room\n2026-11-01,4.2,Kitchen\n2026-11-02,3.8,Office\n");
    await api("create_space", { name: "meter-readings", kind: "transactional" });
    // A file joins a collection that exists; it does not become one.
    const home = join(dir, "home");
    mkdirSync(home);
    await api("view_in_place", { path: home, name: "meter-home" });
    const added = await api("add_source", { kind: "csv", path: csv, space: "meter-readings", name: "meter-import" });
    await page.goto(`${base}/sources/${added.name}`);
    await page.getByRole("button", { name: "Convert to File…" }).click();
    const dialog = page.getByRole("dialog", { name: "Convert to File" });
    // The collection it wrote stays, and says so.
    await expect(dialog).toContainText("meter-readings stays as it is");
    await expect(dialog.getByLabel("Add To").locator("option", { hasText: "New Collection" })).toHaveCount(0);
    await expect(dialog.getByRole("button", { name: "Convert", exact: true })).toBeDisabled();
    await dialog.getByLabel("Add To").selectOption("meter-home");
    await dialog.getByRole("button", { name: "Convert", exact: true }).click();
    await expect(page).toHaveURL(`${base}/collections/meter-home`);
    await expect(page.locator(".oik-toasts")).toContainText("meter.csv is now in meter-home.");
    await expect(page.getByText("meter.csv", { exact: true }).first()).toBeVisible();
    expect((await api("list_sources")).some((source) => source.name === "meter-import")).toBe(false);
    await page.getByRole("radio", { name: "Analysis", exact: true }).click();
    await expect(page.getByText("meter-home.meter", { exact: true })).toBeVisible();
    await api("drop_space", { space: "meter-home" });
    // The collection the source wrote stays until removed; removed here so
    // the tests after this one start from the same collections.
    await api("drop_space", { space: "meter-readings" });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("File Import and RustFS come with Oikome, and File Import puts a folder into a chosen collection", async () => {
  const dir = mkdtempSync(join(homedir(), "oikome-source-target-"));
  const vault = join(dir, "vault");
  mkdirSync(vault);
  try {
    await api("create_space", { name: "file-library", kind: "analytical" });
    writeFileSync(join(vault, "trip.md"), "# Lisbon, slowly\n\nTake the tram to Graça.\n");
    await page.goto(`${base}/sources`);
    // The page offers Oikome's own two, then what installed plugins add.
    for (const name of ["File Import", "RustFS"]) {
      await expect(page.locator(".screen-source__name").getByText(name, { exact: true })).toBeVisible();
    }
    await expect(page.locator(".screen-source__name").getByText("CSV file", { exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "Add Source" }).click();
    const choose = page.getByRole("dialog", { name: "Add Source" });
    await choose.getByRole("radio", { name: /^File Import/ }).check();
    await choose.getByRole("button", { name: "Continue", exact: true }).click();
    const add = page.getByRole("dialog", { name: "File Import" });
    await add.getByLabel("Add To").selectOption("file-library");
    await add.getByLabel("What to Add").selectOption({ label: "A whole folder" });
    await add.getByRole("button", { name: "Choose Folder…" }).click();
    await page.locator(".screen-browser__folder", { hasText: dir.split(/[\\/]/).pop() }).click();
    await page.getByRole("button", { name: "vault", exact: true }).click();
    await page.getByRole("button", { name: "Choose This Folder", exact: true }).click();
    await add.getByRole("button", { name: "Add Files", exact: true }).click();
    await expect(page).toHaveURL(/\/collections\/file-library$/);
    await expect(page.locator("a.screen-ftile", { hasText: "trip.md" })).toBeVisible();
    await api("drop_space", { space: "file-library" });

    // RustFS adds a folder of a bucket; with none connected it says where to add one.
    await page.goto(`${base}/sources`);
    await page.locator(".screen-source-kind", { hasText: "RustFS" }).click();
    const bucket = page.getByRole("dialog", { name: "RustFS" });
    await expect(bucket.getByText("RustFS is not connected.")).toBeVisible();
    await expect(bucket.getByRole("button", { name: "Add Files", exact: true })).toBeDisabled();
    await page.keyboard.press("Escape");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the flomo package configures its source and Home card separately", async () => {
  const dir = mkdtempSync(join(homedir(), "oikome-flomo-"));
  const file = join(dir, "memos.html");
  writeFileSync(
    file,
    '<html><body><div class="memo"><div class="time">2026-11-16 09:30:00</div><div class="content"><p>A note from flomo, kept long enough to read as a note in the collection.</p></div></div></body></html>',
  );
  try {
    await api("create_space", { name: "imported-memos", kind: "transactional" });
    await api("install_plugin", { builtIn: "flomo" });
    await page.goto(`${base}/sources`);
    await expect(page.locator(".screen-source-kind", { hasText: "flomo HTML export" })).toBeVisible();
    await page.locator(".screen-source-kind", { hasText: "flomo HTML export" }).click();
    const add = page.getByRole("dialog", { name: "flomo HTML export" });
    await add.getByLabel("Target collection").selectOption("imported-memos");
    await add.getByRole("button", { name: "Choose File…" }).click();
    await page.locator(".screen-browser__folder", { hasText: dir.split(/[\\/]/).pop() }).click();
    await page.getByRole("button", { name: "memos.html", exact: true }).click();
    await add.getByRole("button", { name: "Add", exact: true }).click();
    await expect(add).toHaveCount(0);
    expect((await api("list_tables", { space: "imported-memos" })).find((table) => table.name === "memos").rows).toBe(1);

    await page.goto(`${base}/`);
    await page.getByRole("button", { name: "Arrange" }).click();
    await page.getByRole("button", { name: "Add a Card" }).click();
    const choices = page.getByRole("dialog", { name: "Add a Card" });
    await choices.locator("li", { hasText: "Recent flomo notes" }).getByRole("button", { name: "Add" }).click();
    const grant = page.getByRole("dialog", { name: "Recent flomo notes" });
    await grant.getByRole("checkbox", { name: "imported-memos" }).check();
    await grant.getByRole("button", { name: "Add", exact: true }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await page.getByRole("region", { name: "Recent flomo notes" }).scrollIntoViewIfNeeded();
    const card = page.frameLocator('iframe[title="Recent flomo notes"]');
    await expect(card.getByText("A note from flomo", { exact: false })).toBeVisible();
    const { homeCards } = await api("node_info");
    await api("set_home_cards", { cards: homeCards.filter((card) => card.id !== "plugin:flomo:recent-notes") });
    await api("drop_space", { space: "imported-memos" });
    await api("remove_plugin", { id: "flomo" });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collections are shown as in a file manager: as covers or a list, in the order picked, kept", async () => {
  await page.goto(`${base}/collections`);
  const tools = page.locator(".screen-cols-tools");
  // The newest first, as covers, until the owner picks otherwise.
  await expect(tools.getByRole("button", { name: "Last Changed" })).toBeVisible();
  await tools.getByRole("radio", { name: "List" }).click();
  const list = page.locator(".screen-rows-table").first();
  await expect(list.getByRole("columnheader", { name: /Last Changed/ })).toHaveAttribute("aria-sort", "descending");
  await expect(list.getByRole("row", { name: /spending/ })).toContainText("Local");
  // By name from A, and again the other way round.
  const names = () => list.locator(".screen-rows-table__link").allTextContents();
  await list.getByRole("button", { name: "Name" }).click();
  await expect(list.getByRole("columnheader", { name: /Name/ })).toHaveAttribute("aria-sort", "ascending");
  const fromA = await names();
  expect(fromA).toEqual([...fromA].sort((a, b) => a.localeCompare(b, "en", { numeric: true, sensitivity: "base" })));
  await list.getByRole("button", { name: "Name" }).click();
  await expect.poll(names).toEqual([...fromA].reverse());
  // Folders viewed in place, and only them: the examples.
  await tools.getByRole("radio", { name: "Folders" }).click();
  await expect(list.locator(".screen-rows-table__link")).toHaveText([
    "tiktok-analytics",
    "photo-library",
    "getting-started",
    "brand-deals",
  ]);
  await tools.getByRole("radio", { name: "All" }).click();
  // A row opens its collection.
  await list.getByRole("row", { name: /spending/ }).getByRole("cell").nth(2).click();
  await expect(page).toHaveURL(/\/collections\/spending$/);
  // Kept in this browser: a list, by name, Z first.
  await page.goto(`${base}/collections`);
  await expect(tools.getByRole("radio", { name: "List" })).toHaveAttribute("aria-checked", "true");
  await expect(list.getByRole("columnheader", { name: /Name/ })).toHaveAttribute("aria-sort", "descending");
  // The sort button picks the same orders.
  await tools.getByRole("button", { name: "Name" }).click();
  await expect(page.getByRole("menuitemradio", { name: "Name" })).toHaveAttribute("aria-checked", "true");
  await page.getByRole("menuitemradio", { name: "Last Changed" }).click();
  await expect(list.getByRole("columnheader", { name: /Last Changed/ })).toHaveAttribute("aria-sort", "descending");
  await tools.getByRole("radio", { name: "Covers" }).click();
  await expect(page.locator(".screen-cover").first()).toBeVisible();
});

test("⌘K searches what the collections hold, and a hit opens that one on its own", async () => {
  await page.goto(`${base}/`);
  const palette = page.getByRole("dialog", { name: "Search" });
  const box = palette.getByRole("combobox", { name: "Search" });
  // ⌘K is listened for once the app's frame is on the page.
  await expect(page.getByRole("button", { name: /Search everything/ })).toBeVisible();
  await page.keyboard.press("Meta+k");
  await expect(palette).toBeVisible();

  // A photo by its caption, accents aside, shown with its picture.
  await box.fill("musee");
  const orsay = palette.getByRole("group", { name: "Photos" }).getByRole("option", { name: /Backlit near the Musée d'Orsay/ });
  await expect(orsay.locator("mark")).toHaveText("Musée");
  await expect(orsay).toHaveAttribute("href", /\/collections\/photo-library\?table=files&item=/);
  await expect.poll(() => orsay.locator("img").evaluate((img) => img.naturalWidth)).toBeGreaterThan(0);
  await orsay.click();
  await expect(page).toHaveURL(/\/collections\/photo-library\?table=[^&]+&item=/);
  const photo = page.getByRole("dialog", { name: "backlit-in-paris.jpg" });
  await expect(photo.getByRole("img", { name: "Backlit near the Musée d'Orsay" })).toBeVisible();
  await expect(photo).not.toContainText("Kept on");
  await photo.getByRole("button", { name: "Info" }).click();
  await expect(photo).toContainText("Kept on");
  // Its address opens it again; closing it leaves its collection.
  await page.reload();
  await expect(photo).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(photo).toHaveCount(0);
  await expect(page).toHaveURL(/\/collections\/photo-library(\?folder=Portrait)?$/);

  // Searching in one collection: its notes only, the note in full.
  await page.goto(`${base}/collections/getting-started`);
  await page.getByRole("button", { name: "Search in here" }).click();
  await expect(palette.getByText("in getting-started", { exact: true })).toBeVisible();
  await box.fill("welcome");
  const notes = palette.getByRole("group", { name: "Notes" });
  await expect(notes.getByRole("option").first()).toContainText("Welcome");
  await expect(palette.getByRole("group", { name: "Pages" })).toHaveCount(0);
  await notes.getByRole("option").first().click();
  const note = page.getByRole("dialog", { name: "1 Welcome.md" });
  await expect(note).toContainText("Oikome brings the files on your computer together");
  await note.getByRole("button", { name: "Close" }).click();
  await expect(note).toHaveCount(0);
  await expect(page).toHaveURL(/\/collections\/getting-started$/);

  // A row of a table, field by field; the column it matched in is named.
  await page.keyboard.press("Meta+k");
  await box.fill("airport");
  const metro = palette.getByRole("group", { name: "Rows" }).getByRole("option", { name: /Metro to the airport/ });
  await expect(metro).toContainText("spending");
  await metro.click();
  const row = page.getByRole("dialog", { name: "Row" });
  await expect(row).toContainText("Metro to the airport");
  await expect(row).toContainText("1.85");
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/\/collections\/spending$/);

  // A table with no key opens its collection; nothing found says so.
  await page.keyboard.press("Meta+k");
  await box.fill("milk");
  await palette.getByRole("group", { name: "Rows" }).getByRole("option", { name: /buy milk/ }).click();
  await expect(page).toHaveURL(/\/collections\/notes$/);
  await page.keyboard.press("Meta+k");
  await box.fill("zzqxv");
  await expect(palette.getByText("Nothing matches “zzqxv”.")).toBeVisible();

  // A setting found by its name comes before what the collections hold,
  // and Enter opens Settings at its group, kept there as the page loads.
  await box.fill("backup");
  await expect(palette.getByRole("group").first()).toHaveAccessibleName("Settings");
  await expect(palette.getByRole("group", { name: "Settings" }).getByRole("option", { name: /^Backup\b/ })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await box.press("Enter");
  await expect(page).toHaveURL(`${base}/settings?section=backup`);
  await expect(page.locator("#settings-backup")).toBeInViewport();
});

test("files carry tags and favorites, gather on tag pages, and filters use both", async () => {
  await page.goto(`${base}/collections/getting-started`);
  const welcome = page.locator("a.screen-ftile", { hasText: "1 Welcome.md" });
  await welcome.hover();
  await page.getByRole("checkbox", { name: "Select 1 Welcome.md" }).check();
  const selection = page.getByRole("toolbar", { name: "Actions for selected files" });
  await expect(selection).toContainText("1 file selected");
  await selection.getByRole("button", { name: "Tags", exact: true }).click();

  const editor = page.getByRole("dialog", { name: "Edit tags for 1 file" });
  await editor.getByLabel("Add a tag").fill("Trip");
  await editor.getByRole("button", { name: "Add", exact: true }).click();
  await expect(editor.getByRole("checkbox", { name: "Trip" })).toBeChecked();
  await editor.getByRole("button", { name: "Save" }).click();
  await expect(editor).toHaveCount(0);
  // Shown by name, without a leading #.
  await expect(welcome.locator(".oik-tag")).toHaveText(["Trip"]);

  await selection.getByRole("button", { name: "Favorite", exact: true }).click();
  await expect(welcome.locator(".screen-favorite--on")).toBeVisible();

  await page.locator(".screen-folder-bar").getByRole("button", { name: "Filter", exact: true }).click();
  let filter = page.getByRole("dialog", { name: "Filter files" });
  await filter.getByRole("checkbox", { name: "Favorites only" }).check();
  await filter.getByRole("button", { name: "Done" }).click();
  await expect(page.locator(".screen-folder-bar").getByRole("button", { name: "Filter (1)" })).toBeVisible();
  await expect(welcome).toBeVisible();
  await expect(page.locator("a.screen-ftile", { hasText: "2 Your files.md" })).toHaveCount(0);
  await page.locator(".screen-folder-bar").getByRole("button", { name: "Clear filters" }).click();

  await page.locator(".screen-folder-bar").getByRole("button", { name: "Filter", exact: true }).click();
  filter = page.getByRole("dialog", { name: "Filter files" });
  await filter.getByRole("checkbox", { name: "Trip", exact: true }).check();
  await filter.getByRole("button", { name: "Done" }).click();
  await expect(welcome).toBeVisible();
  await expect(page.locator("a.screen-ftile", { hasText: "2 Your files.md" })).toHaveCount(0);
  await page.locator(".screen-folder-bar").getByRole("button", { name: "Clear filters" }).click();

  // Collections shows no tags; the list of every tag is a page ⌘K opens.
  await page.goto(`${base}/collections`);
  await expect(page.getByRole("heading", { name: "Collections", exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "Tags" })).toHaveCount(0);
  await expect(page.getByRole("link", { name: "Trip", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /Search everything/ })).toBeVisible();
  await page.keyboard.press("Meta+k");
  const palette = page.getByRole("dialog", { name: "Search" });
  await palette.getByRole("combobox", { name: "Search" }).fill("tags");
  await palette.getByRole("group", { name: "Pages" }).getByRole("option", { name: /^Tags\b/ }).click();
  await expect(page).toHaveURL(/\/collections\/tags\/$/);
  await expect(page.getByRole("heading", { name: "Tags", exact: true })).toBeVisible();
  const tagRow = page.locator("tr", { has: page.getByRole("link", { name: "Trip", exact: true }) });
  await expect(tagRow.locator("td.oik-num")).toHaveText(["1", "1"]);
  await tagRow.getByRole("link", { name: "Trip", exact: true }).click();
  await expect(page).toHaveURL(/\/collections\/tags\/Trip$/);
  await expect(page.getByRole("heading", { name: "Trip", exact: true })).toBeVisible();
  // The trail above names the list it was opened from.
  await expect(page.locator(".screen-crumb .screen-back")).toHaveText("Tags");
  await page.locator("a.screen-ftile", { hasText: "1 Welcome.md" }).click();

  const viewer = page.getByRole("dialog", { name: "1 Welcome.md" });
  await viewer.getByRole("button", { name: "Info" }).click();
  await expect(viewer.getByRole("link", { name: "Trip", exact: true })).toBeVisible();
  // Its tags are edited from the file's own menu too, as in Finder.
  await viewer.getByRole("button", { name: "More actions for 1 Welcome.md" }).click();
  await page.getByRole("menuitem", { name: "Edit Tags…" }).click();
  const fromMenu = page.getByRole("dialog", { name: "Edit tags for 1 file" });
  await expect(fromMenu.getByRole("checkbox", { name: "Trip" })).toBeChecked();
  await fromMenu.getByRole("button", { name: "Cancel" }).click();
  await expect(fromMenu).toHaveCount(0);
  await viewer.getByRole("button", { name: "Remove Favorite" }).click();
  await expect(viewer.getByRole("button", { name: "Favorite" })).toBeVisible();
  // Its header's buttons are bordered alike, the favourite as the rest.
  await expect(viewer.locator(".screen-fileview__tools .oik-icon-button:not(.oik-icon-button--filled)")).toHaveCount(0);
  await viewer.getByRole("button", { name: "Close" }).click();

  // Back to the list, where each tag is renamed or deleted from its row.
  await page.getByRole("link", { name: "Back to Tags" }).click();
  await expect(page).toHaveURL(/\/collections\/tags\/$/);
  await tagRow.getByRole("button", { name: "More actions for Trip" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
  await page.getByRole("dialog", { name: /Delete “Trip”/ }).getByRole("button", { name: "Delete" }).click();
  await expect(tagRow).toHaveCount(0);
  // With none left, the list says where tags are added.
  await expect(page.getByText("Open a file and choose Edit Tags… from its ⋯ menu", { exact: false })).toBeVisible();
});

test("a file card keeps its tags on one line and names the rest behind +N", async () => {
  const name = "5 Share with people and agents.md";
  const tags = ["agents", "contacts", "how-to", "privacy", "public-links", "sharing"];
  await api("edit_tags", { space: "getting-started", paths: [name], add: tags, remove: [] });
  await api("set_favorite", { space: "getting-started", paths: [name], favorite: true });
  await page.goto(`${base}/collections/getting-started`);
  const card = page.locator("a.screen-ftile", { hasText: name });
  const row = card.locator(".screen-file-tags--fit");
  try {
    const more = row.locator(".screen-file-tags__more");
    await expect(more).toBeVisible();
    const extra = Number((await more.innerText()).slice(1));
    expect(extra).toBeGreaterThan(0);
    expect((await more.getAttribute("title")).split(", ")).toHaveLength(extra);

    const tops = await row
      .locator(".oik-tag")
      .evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
    expect(new Set(tops).size).toBe(1);

    // A favorite sits with the file name, not at the end of the size line.
    await expect(card.locator(".screen-ftile__heading .screen-favorite--on")).toBeVisible();
    await expect(card.locator(".screen-ftile__meta .screen-favorite--on")).toHaveCount(0);
  } finally {
    await api("set_favorite", { space: "getting-started", paths: [name], favorite: false });
    await api("edit_tags", { space: "getting-started", paths: [name], add: [], remove: tags });
  }
});

test("selecting a card turns the whole card into a larger selection target", async () => {
  await page.goto(`${base}/collections/getting-started`);
  const first = page.locator("a.screen-ftile", { hasText: "1 Welcome.md" });
  const second = page.locator("a.screen-ftile", { hasText: "2 Your files.md" });
  await first.hover();
  const box = await page.locator(".screen-ftile-item").first().locator(".oik-checkbox").boundingBox();
  expect(box.width).toBeGreaterThanOrEqual(24);
  await page.getByRole("checkbox", { name: "Select 1 Welcome.md", exact: true }).check();
  await expect(page.locator("li.screen-ftile-item--selected")).toHaveCount(1);

  // After selection starts, clicking anywhere on a card toggles it instead of
  // opening the file, so the checkbox is no longer the only target.
  await second.click();
  await expect(page.getByRole("toolbar", { name: "Actions for selected files" })).toContainText(
    "2 files selected",
  );
  await expect(page.locator("li.screen-ftile-item--selected")).toHaveCount(2);
  await second.click();
  await expect(page.locator("li.screen-ftile-item--selected")).toHaveCount(1);
  await page.locator(".screen-contents").dispatchEvent("click");
  await expect(page.locator("li.screen-ftile-item--selected")).toHaveCount(0);
});

test("a photo opens large and the arrow keys move through every file; a note opens in full with its tags", async () => {
  await page.goto(`${base}/collections/photo-library?folder=Landscape`);
  const links = page.locator("a.screen-ftile");
  await expect(links).toHaveCount(7);

  // Opened over the page, which stays where it was. Its full details are
  // behind Info, not beside the picture.
  const fifth = links.nth(4);
  await fifth.scrollIntoViewIfNeeded();
  const y = await page.evaluate(() => window.scrollY);
  await fifth.click();
  const photo = page.getByRole("dialog");
  await expect(photo).toContainText("5 of 7 · ← → to move");
  await expect(photo).not.toContainText("Who can see this");
  await photo.getByRole("button", { name: "Info" }).click();
  await expect(photo).toContainText("Who can see this");
  await photo.getByRole("button", { name: "Info" }).click();
  await expect(page).toHaveURL(/\/collections\/photo-library\?table=files&item=/);
  expect(await page.evaluate(() => window.scrollY)).toBe(y);

  await page.keyboard.press("ArrowRight");
  await expect(photo).toContainText("6 of 7");
  await photo.getByRole("button", { name: "Next" }).click();
  await expect(photo).toContainText("7 of 7");
  await expect(photo.getByRole("button", { name: "Next" })).toBeDisabled();
  await photo.getByRole("button", { name: "Previous" }).click();
  await photo.getByRole("button", { name: "Previous" }).click();
  await expect(photo).toContainText("5 of 7");
  // Moving kept one step in history: closing goes back to the page as it was.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page).toHaveURL(/\/collections\/photo-library\?folder=Landscape$/);
  expect(await page.evaluate(() => window.scrollY)).toBe(y);

  // The captions are a file too, and open as a table read in place.
  await page.locator("a.screen-ftile", { hasText: "captions.csv" }).click();
  const captions = page.getByRole("dialog", { name: "captions.csv" });
  await expect(captions.getByRole("region", { name: "captions.csv" })).toBeVisible();
  await page.keyboard.press("Escape");

  // A note with a line of tags: the tags show as tags, the note in full.
  const tram = join(owner, "Examples", "getting-started", "10 Tram.md");
  writeFileSync(tram, "Took the 28 up to Graça, then walked down.\n\n#lisbon #trams\n");
  await api("refresh_space", { space: "getting-started" });
  await page.goto(`${base}/collections/getting-started`);
  // Its tile shows its first lines, without the line of tags.
  const card = page.locator("a.screen-ftile").filter({ hasText: "Took the 28" });
  await expect(card.locator(".screen-ftile__text")).toHaveText("Took the 28 up to Graça, then walked down.");
  await card.click();
  const note = page.getByRole("dialog", { name: "10 Tram.md" });
  await expect(note).toContainText("Took the 28 up to Graça, then walked down.");
  await expect(note.locator(".oik-tag")).toHaveText(["lisbon", "trams"]);
  await expect(note).toContainText(/\d+ of 7/);
  await note.getByRole("button", { name: "Close" }).click();
  await expect(page).toHaveURL(/\/collections\/getting-started$/);
  rmSync(tram);
  await api("refresh_space", { space: "getting-started" });
});

test("a CSV opens as a table where it is, with its details behind Info", async () => {
  const tips = join(owner, "Examples", "getting-started", "tips.csv");
  writeFileSync(tips, "what,where\nTram 28,Graça\nFerry,Cacilhas\n");
  try {
    await api("refresh_space", { space: "getting-started" });
    await page.goto(`${base}/collections/getting-started`);
    await page.locator("a.screen-ftile", { hasText: "tips.csv" }).click();
    const viewer = page.getByRole("dialog", { name: "tips.csv" });
    const table = viewer.getByRole("region", { name: "tips.csv" });
    await expect(table.getByRole("columnheader", { name: "What" })).toBeVisible();
    await expect(table.getByRole("columnheader", { name: "Where" })).toBeVisible();
    await expect(table.getByRole("gridcell", { name: "Tram 28" })).toBeVisible();
    await expect(table.getByRole("gridcell", { name: "Cacilhas" })).toBeVisible();
    await expect(viewer).not.toContainText("Kept on");
    await viewer.getByRole("button", { name: "Info" }).click();
    await expect(viewer).toContainText("Kept on");
    await expect(viewer).toContainText("CSV");
    // Moving goes through notes and data files alike, then Escape comes out.
    await page.keyboard.press("ArrowLeft");
    await expect(page.getByRole("dialog", { name: "8 Ferry.md" })).toBeVisible();
    await page.keyboard.press("ArrowRight");
    await expect(viewer).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
  } finally {
    rmSync(tips, { force: true });
    await api("refresh_space", { space: "getting-started" });
  }
});

test("Markdown has a safe reading view and source loads only when asked", async () => {
  const note = join(owner, "Examples", "getting-started", "Reading.md");
  writeFileSync(
    note,
    `# Lisbon, slowly\n\n> Keep Thursday open.\n\n| Place | Day |\n| --- | --- |\n| Belém | Monday |\n\n- [x] Take tram 28\n\n<details><summary>Outer fold</summary>\n\nOuter body\n\n<details><summary>Inner fold</summary>\n\nInner body\n\n</details>\n\n</details>\n\n\`\`\`html\n<details><summary>Literal code</summary></details>\n\`\`\`\n\n![remote pixel](https://127.0.0.1:9/pixel.png)\n\n<img src=x onerror=alert(1)>\n\n<script>window.__markdownScript = "executed"</script>\n\n<iframe src="https://127.0.0.1:9/frame"></iframe>\n\n[unsafe](javascript:alert(1))\n`,
  );
  try {
    await api("refresh_space", { space: "getting-started" });
    await page.goto(`${base}/collections/getting-started`);
    await page.locator("a.screen-ftile", { hasText: "Reading.md" }).click();
    const viewer = page.getByRole("dialog", { name: "Reading.md" });
    await expect(viewer.getByRole("heading", { name: "Lisbon, slowly" })).toBeVisible();
    await expect(viewer.getByRole("cell", { name: "Belém" })).toBeVisible();
    await expect(viewer.getByRole("checkbox")).toBeChecked();
    await expect(viewer.getByRole("checkbox")).toBeDisabled();
    await expect(viewer.locator("details")).toHaveCount(2);
    await viewer.getByText("Outer fold", { exact: true }).click();
    await expect(viewer.getByText("Inner fold", { exact: true })).toBeVisible();
    await viewer.getByText("Inner fold", { exact: true }).click();
    await expect(viewer.getByText("Inner body", { exact: true })).toBeVisible();
    await expect(viewer.locator("code")).toContainText("<details><summary>Literal code</summary></details>");
    await expect(viewer.locator("script, iframe, img")).toHaveCount(0);
    expect(await page.evaluate(() => window.__markdownScript)).toBeUndefined();
    await expect(viewer.locator(".screen-source")).toHaveCount(0);
    await expect(viewer.getByText("unsafe", { exact: true })).not.toHaveAttribute("href");
    await viewer.getByRole("button", { name: "Copy", exact: true }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("# Lisbon, slowly");

    await viewer.getByRole("radio", { name: "Source" }).click();
    await expect(viewer.locator(".cm-content")).toContainText("# Lisbon, slowly");
    await expect(viewer.locator(".cm-line").first()).toBeVisible();
    await viewer.locator(".cm-content").click();
    const modifier = process.platform === "darwin" ? "Meta" : "Control";
    await page.keyboard.press(`${modifier}+A`);
    await page.keyboard.press(`${modifier}+C`);
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("[unsafe](javascript:alert(1))");
    expect(await page.evaluate(() => navigator.clipboard.readText())).not.toContain("⌄");
    expect(await page.evaluate(() => navigator.clipboard.readText())).not.toMatch(/^1\n/);
    await expect(viewer.getByRole("button", { name: "Wrap lines" })).toHaveCount(0);
    await expect(viewer.locator(".cm-lineWrapping")).toBeVisible();
    await viewer.getByRole("radio", { name: "Read" }).click();
    await expect(viewer.getByRole("heading", { name: "Lisbon, slowly" })).toBeVisible();
  } finally {
    rmSync(note, { force: true });
    await api("refresh_space", { space: "getting-started" });
    await page.evaluate(() => localStorage.removeItem("oikome.file.view.markdown"));
  }
});

test("Markdown links and pictures use collection files safely in the current viewer", async () => {
  const root = join(owner, "Examples", "getting-started");
  const note = join(root, "Linked.md");
  const child = join(root, "nested", "Child Page.md");
  mkdirSync(join(root, "nested"), { recursive: true });
  writeFileSync(child, "# Child page\n\nOpened inside the same collection.\n");
  writeFileSync(
    note,
    '# Linked notes\n\n[Open child](nested/Child%20Page.md)\n\n[Missing](nested/Missing.md)\n\n[Outside](../../outside.md)\n\n[Details](#details)\n\n[Title anchor](#some-heading)\n\n[External](https://example.com/docs)\n\n<h2 id="details">Details</h2>\n\n## Some Heading!\n\n![Home in the guide](images/welcome-home.png)\n\n![Lost picture](images/lost.png)\n\n![Picture outside](../../outside.png)\n\n![Picture on the web](https://example.com/picture.png)\n',
  );
  try {
    await api("refresh_space", { space: "getting-started" });
    await page.goto(`${base}/collections/getting-started?table=files&item=${encodeURIComponent("Linked.md")}`);
    const viewer = page.getByRole("dialog", { name: "Linked.md" });
    await viewer.getByRole("link", { name: "Open child" }).click();
    await expect(page.getByRole("dialog", { name: "Child Page.md" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Child page", exact: true })).toBeVisible();
    expect(new URL(page.url()).searchParams.get("item")).toBe("nested/Child Page.md");

    await page.goBack();
    await expect(viewer).toBeVisible();
    await viewer.getByRole("link", { name: "Missing" }).click();
    await expect(viewer.getByText(/The linked file or anchor is not available: nested\/Missing.md/)).toBeVisible();
    await viewer.getByRole("link", { name: "Details", exact: true }).click();
    await expect(viewer.getByRole("heading", { name: "Details", exact: true })).toBeInViewport();
    await expect(viewer.getByText(/The linked file or anchor is not available/)).toHaveCount(0);
    await viewer.getByRole("link", { name: "Title anchor" }).click();
    await expect(viewer.locator("#some-heading")).toBeInViewport();
    await expect(viewer.getByText(/The linked file or anchor is not available/)).toHaveCount(0);
    await viewer.getByRole("link", { name: "Outside" }).click();
    await expect(viewer.getByText(/This link points outside the collection/)).toBeVisible();
    const external = viewer.getByRole("link", { name: "External" });
    await expect(external).toHaveAttribute("target", "_blank");
    await expect(external).toHaveAttribute("rel", "noreferrer nofollow");

    // A picture of the collection is shown; one missing, outside it or on
    // the web is named by its text, and the web is never asked for it.
    const picture = viewer.getByRole("img", { name: "Home in the guide" });
    await expect(picture).toHaveAttribute("src", /\/files\/original\/getting-started\/images\/welcome-home\.png$/);
    await picture.scrollIntoViewIfNeeded();
    await expect.poll(() => picture.evaluate((img) => img.complete && img.naturalWidth)).toBeGreaterThan(0);
    for (const name of ["Lost picture", "Picture outside", "Picture on the web"]) {
      await expect(viewer.locator(".screen-markdown__image-alt", { hasText: name })).toBeVisible();
      await expect(viewer.getByRole("img", { name })).toHaveCount(0);
    }
    await expect(viewer.locator('img[src*="example.com"]')).toHaveCount(0);
  } finally {
    rmSync(note, { force: true });
    rmSync(join(root, "nested"), { recursive: true, force: true });
    await api("refresh_space", { space: "getting-started" });
  }
});

test("Markdown saves originals and copies with confirmations and version conflicts", async () => {
  const note = join(owner, "Examples", "getting-started", "1 Welcome.md");
  const copy = join(owner, "Examples", "getting-started", "1 Welcome copy.md");
  const original = readFileSync(note, "utf8");
  const open = async (name) => {
    await page.goto(`${base}/collections/getting-started`);
    await page.locator("a.screen-ftile", { hasText: name }).click();
    return page.getByRole("dialog", { name });
  };
  const edit = async (viewer, text) => {
    await viewer.getByRole("button", { name: "Edit", exact: true }).click();
    await viewer.locator(".cm-content").click();
    await page.keyboard.press(process.platform === "darwin" ? "Meta+A" : "Control+A");
    await page.keyboard.insertText(text);
  };
  try {
    let viewer = await open("1 Welcome.md");
    await edit(viewer, "# Welcome\n\nFirst safe edit.");
    await viewer.getByRole("button", { name: "Save Original", exact: true }).click();
    let confirm = page.getByRole("dialog", { name: "Change the original file?" });
    await expect(confirm).toBeVisible();
    expect(readFileSync(note, "utf8")).not.toContain("First safe edit");
    await confirm.getByRole("checkbox", { name: "Don't ask again for this save" }).check();
    await confirm.getByRole("button", { name: "Change Original", exact: true }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Saved 1 Welcome.md.");
    expect(readFileSync(note, "utf8")).toContain("First safe edit");

    await edit(viewer, "# Welcome\n\nSecond safe edit.");
    await viewer.getByRole("button", { name: "Save Original", exact: true }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Saved 1 Welcome.md.");
    await expect(page.getByRole("dialog", { name: "Change the original file?" })).toHaveCount(0);
    await expect.poll(() => readFileSync(note, "utf8")).toContain("Second safe edit");

    await edit(viewer, "# Welcome\n\nThis must not replace an outside edit.");
    writeFileSync(note, "Changed in another application.\n");
    await viewer.getByRole("button", { name: "Save Original", exact: true }).click();
    await expect(viewer.getByText("This file changed in another application. Your edits have not been saved.")).toBeVisible();
    expect(readFileSync(note, "utf8")).toBe("Changed in another application.\n");
    await viewer.getByRole("button", { name: "Reload File", exact: true }).click();
    await expect(viewer.getByText("Changed in another application.")).toBeVisible();

    await edit(viewer, "# Welcome\n\nA copy of the outside version.");
    await viewer.getByRole("button", { name: "Save a Copy", exact: true }).click();
    let copyDialog = page.getByRole("dialog", { name: "Save a Copy", exact: true });
    await expect(copyDialog.getByLabel("File name")).toHaveValue("1 Welcome copy.md");
    await copyDialog.getByRole("button", { name: "Save Copy", exact: true }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Saved a copy as 1 Welcome copy.md.");
    expect(readFileSync(copy, "utf8")).toContain("A copy of the outside version");
    expect(readFileSync(note, "utf8")).toBe("Changed in another application.\n");

    viewer = await open("1 Welcome.md");
    await edit(viewer, "# Welcome\n\nReplacement copy.");
    await viewer.getByRole("button", { name: "Save a Copy", exact: true }).click();
    copyDialog = page.getByRole("dialog", { name: "Save a Copy", exact: true });
    await copyDialog.getByRole("button", { name: "Save Copy", exact: true }).click();
    confirm = page.getByRole("dialog", { name: "Replace 1 Welcome copy.md?" });
    await expect(confirm).toBeVisible();
    expect(readFileSync(copy, "utf8")).toContain("A copy of the outside version");
    await confirm.getByRole("checkbox", { name: "Don't ask again for this save" }).check();
    await confirm.getByLabel("Remember for").selectOption("identity");
    await confirm.getByRole("button", { name: "Replace Existing File", exact: true }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Saved a copy as 1 Welcome copy.md.");
    expect(readFileSync(copy, "utf8")).toContain("Replacement copy");

    await page.goto(`${base}/settings`);
    const confirmations = page.getByRole("region", { name: "File Editing Confirmations" });
    await expect(confirmations.getByText("Change original", { exact: true })).toBeVisible();
    await expect(confirmations.getByText("Replace existing file", { exact: true })).toBeVisible();
    await confirmations.getByRole("button", { name: "Ask Again", exact: true }).first().click();
    await expect(confirmations.getByRole("button", { name: "Ask Again", exact: true })).toHaveCount(1);
    // With nothing left to ask again about, the group goes.
    await confirmations.getByRole("button", { name: "Ask Again", exact: true }).click();
    await expect(confirmations).toHaveCount(0);
  } finally {
    writeFileSync(note, original);
    rmSync(copy, { force: true });
    await api("refresh_space", { space: "getting-started" });
  }
});

test("files copied from this computer become a browsable collection", async () => {
  await page.goto(`${base}/collections`);
  await page.getByRole("button", { name: "Add Files", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Add Files" });
  await expect(dialog.getByRole("button", { name: "Add Files", exact: true })).toBeDisabled();
  await dialog.getByLabel("Add To").selectOption("__new__");
  await dialog.getByRole("radio", { name: /Copy to Oikome/ }).click();
  await dialog.getByLabel("Files", { exact: true }).setInputFiles([
    { name: "note.md", mimeType: "text/markdown", buffer: Buffer.from("first") },
    { name: "note.md", mimeType: "text/markdown", buffer: Buffer.from("second") },
  ]);
  await expect(dialog).toContainText("Files with the same name cannot be copied together");
  await expect(dialog.getByRole("button", { name: "Add Files", exact: true })).toBeDisabled();
  await dialog.getByLabel("Files", { exact: true }).setInputFiles([
    { name: "note.md", mimeType: "text/markdown", buffer: Buffer.from("# Imported note\n\nCopied deliberately.") },
    { name: "rows.csv", mimeType: "text/csv", buffer: Buffer.from("name,value\nfirst,1\n") },
  ]);
  await expect(dialog.getByLabel("New Collection Name")).toHaveValue("note");
  await dialog.getByLabel("New Collection Name").fill("imported-files");
  await dialog.getByRole("button", { name: "Add Files", exact: true }).click();
  await expect(page).toHaveURL(`${base}/collections/imported-files`);
  await expect(page.locator("a.screen-ftile", { hasText: "note.md" })).toBeVisible();
  await expect(page.locator("a.screen-ftile", { hasText: "rows.csv" })).toBeVisible();
  expect(readFileSync(join(owner, "Imports", "imported-files", "note.md"), "utf8")).toContain("Copied deliberately.");
  await page.locator("a.screen-ftile", { hasText: "note.md" }).click();
  await expect(page.getByRole("dialog", { name: "note.md" })).toContainText("Copied deliberately.");
  await page.getByRole("dialog", { name: "note.md" }).getByRole("button", { name: "Close", exact: true }).click();

  await page.goto(`${base}/collections`);
  await page.getByRole("button", { name: "Add Files", exact: true }).click();
  const existing = page.getByRole("dialog", { name: "Add Files" });
  await existing.getByLabel("Add To").selectOption("imported-files");
  await existing.getByRole("radio", { name: /Copy to Oikome/ }).click();
  await existing.getByLabel("Files", { exact: true }).setInputFiles({
    name: "existing.md",
    mimeType: "text/markdown",
    buffer: Buffer.from("Added to an existing collection from the overview"),
  });
  await existing.getByRole("button", { name: "Add Files", exact: true }).click();
  await expect(page).toHaveURL(`${base}/collections/imported-files`);
  await expect(page.locator("a.screen-ftile", { hasText: "existing.md" })).toBeVisible();
});

test("an empty collection and the current folder copy files without going back", async () => {
  await page.goto(`${base}/collections`);
  await page.getByRole("button", { name: "New Collection" }).click();
  await page.getByLabel("Name").fill("empty-import");
  await page.getByRole("button", { name: "Create" }).click();
  await expect(page).toHaveURL(`${base}/collections/empty-import`);
  await page.getByRole("button", { name: "Add Files", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Add Files" });
  await dialog.getByRole("radio", { name: /Copy to Oikome/ }).click();
  await expect(dialog.getByLabel("Name")).toHaveCount(0);
  await expect(dialog).toContainText("empty-import");
  await dialog.getByLabel("Files", { exact: true }).setInputFiles({
    name: "inside.md",
    mimeType: "text/markdown",
    buffer: Buffer.from("Inside this collection"),
  });
  await dialog.getByRole("button", { name: "Add Files", exact: true }).click();
  await expect(page).toHaveURL(`${base}/collections/empty-import`);
  await expect(page.locator("a.screen-ftile", { hasText: "inside.md" })).toBeVisible();
  expect(readFileSync(join(owner, "Imports", "empty-import", "inside.md"), "utf8")).toBe("Inside this collection");

  await page.getByRole("button", { name: "Add Files", exact: true }).click();
  const again = page.getByRole("dialog", { name: "Add Files" });
  await again.getByRole("radio", { name: /Copy to Oikome/ }).click();
  await again.getByLabel("Files", { exact: true }).setInputFiles({
    name: "another.md",
    mimeType: "text/markdown",
    buffer: Buffer.from("Another file in the same collection"),
  });
  await again.getByRole("button", { name: "Add Files", exact: true }).click();
  await expect(page.locator("a.screen-ftile", { hasText: "another.md" })).toBeVisible();
  await expect(page).toHaveURL(`${base}/collections/empty-import`);
});

test("Add Files references only selected originals and shows each file's real source", async () => {
  const first = mkdtempSync(join(homedir(), "oikome-reference-one-"));
  const second = mkdtempSync(join(homedir(), "oikome-reference-two-"));
  const label = (path) => path.split(/[\\/]/).pop();
  const name = "picked-originals";
  writeFileSync(join(first, "keep.md"), "The selected original");
  writeFileSync(join(first, "sibling.md"), "Must not be added");
  writeFileSync(join(second, "other.txt"), "An original from another folder");
  writeFileSync(join(second, "sibling.txt"), "Must not be added either");
  try {
    await api("create_space", { name });
    await page.goto(`${base}/collections`);
    await page.getByRole("button", { name: "Add Files", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Add Files" });
    await expect(dialog.getByRole("radio", { name: /Keep in Place/ })).toBeChecked();
    // A new collection starts from a folder: selected files are not offered
    // for one. They join a collection that exists.
    await dialog.getByLabel("Add To").selectOption("__new__");
    await expect(dialog.getByLabel("What to Add").locator("option")).toHaveText(["A whole folder"]);
    await expect(dialog).toContainText("A new collection starts from a folder.");
    await dialog.getByLabel("Add To").selectOption(name);
    await expect(dialog.getByLabel("What to Add")).toHaveValue("files");
    await dialog.getByRole("button", { name: "Choose Files…" }).click();
    const browser = page.getByRole("dialog", { name: "Choose Files" });
    await browser.getByRole("button", { name: label(first), exact: true }).click();
    await browser.getByRole("checkbox", { name: "keep.md" }).check();
    await browser.getByRole("button", { name: "Choose Files…" }).click();
    await dialog.getByRole("button", { name: "Add Files", exact: true }).click();
    await expect(page).toHaveURL(`${base}/collections/${name}`);
    await expect(page.locator("a.screen-ftile", { hasText: "keep.md" })).toBeVisible();
    await expect(page.locator(".screen-ftile", { hasText: "sibling.md" })).toHaveCount(0);
    await page.locator("a.screen-ftile", { hasText: "keep.md" }).click();
    const viewer = page.getByRole("dialog", { name: "keep.md" });
    await viewer.getByRole("button", { name: "Info" }).click();
    await expect(viewer).toContainText(`~/${label(first)}/keep.md`);
    await expect(viewer).not.toContainText(".oikome/index");
    await viewer.getByRole("button", { name: "Close", exact: true }).click();

    await page.getByRole("button", { name: "Add Files", exact: true }).click();
    const again = page.getByRole("dialog", { name: "Add Files" });
    await again.getByRole("button", { name: "Choose Files…" }).click();
    const secondBrowser = page.getByRole("dialog", { name: "Choose Files" });
    await secondBrowser.getByRole("button", { name: label(second), exact: true }).click();
    await secondBrowser.getByRole("checkbox", { name: "other.txt" }).check();
    await secondBrowser.getByRole("button", { name: "Choose Files…" }).click();
    await again.getByRole("button", { name: "Add Files", exact: true }).click();
    await page.locator(".screen-subfolders .screen-cover", { hasText: label(second) }).click();
    await expect(page.locator("a.screen-ftile", { hasText: "other.txt" })).toBeVisible();
    const deep = await api("list_files", { space: name, deep: true });
    expect(deep.total).toBe(2);
    expect(deep.files.map((file) => file.path).sort()).toEqual([`${label(first)}/keep.md`, `${label(second)}/other.txt`]);
    expect(existsSync(join(owner, "Imports", name))).toBe(false);
    await api("drop_space", { space: name });
  } finally {
    rmSync(first, { recursive: true, force: true });
    rmSync(second, { recursive: true, force: true });
  }
});

test("JSON Lines switches between a data grid, source and phone records", async () => {
  const data = join(owner, "Examples", "getting-started", "places.jsonl");
  const damaged = join(owner, "Examples", "getting-started", "damaged.json");
  writeFileSync(data, '{"place":"贝伦","day":"2025-10-06","cost":12.50,"note":null}\n{"place":"Graça","day":"2025-10-07","cost":3,"note":"A long note that stays readable when the source line wraps within a narrow file viewer instead of extending beyond it"}\n');
  try {
    await api("refresh_space", { space: "getting-started" });
    await page.goto(`${base}/collections/getting-started`);
    await page.locator("a.screen-ftile", { hasText: "places.jsonl" }).click();
    const viewer = page.getByRole("dialog", { name: "places.jsonl" });
    const grid = viewer.getByRole("region", { name: "places.jsonl" });
    await expect(grid.getByRole("gridcell", { name: "贝伦" })).toBeVisible();
    await expect(grid.getByRole("gridcell", { name: "12.5" })).toBeVisible();
    await expect(grid.getByRole("gridcell", { name: "3.0" })).toBeVisible();
    await expect(grid.getByRole("gridcell", { name: "—" })).toBeVisible();
    await viewer.getByRole("button", { name: "Copy", exact: true }).click();
    await expect(viewer.getByRole("button", { name: "Copied", exact: true })).toBeVisible();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("Cost\tDay\tNote\tPlace");
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("\n12.5\tOct 6, 2025\t\t贝伦");
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("Graça");

    await viewer.getByRole("radio", { name: "Source" }).click();
    await expect(viewer.locator(".cm-content")).toContainText('"place":"贝伦"');
    await page.setViewportSize({ width: 390, height: 844 });
    const sourceWidth = () => viewer.locator(".cm-scroller").evaluate((el) => ({ client: el.clientWidth, scroll: el.scrollWidth }));
    await expect(viewer.getByRole("button", { name: "Wrap lines" })).toHaveCount(0);
    await expect(viewer.locator(".cm-lineWrapping")).toBeVisible();
    const wrapped = await sourceWidth();
    expect(wrapped.scroll).toBeLessThanOrEqual(wrapped.client + 1);
    await expect(viewer.locator(".cm-lineNumbers .cm-gutterElement").filter({ hasText: /^2$/ })).toBeVisible();
    await expect
      .poll(() =>
        viewer.locator(".cm-line").nth(1).evaluate((el) => {
          const line = el.getBoundingClientRect();
          const gutter = [...el.closest(".cm-editor").querySelectorAll(".cm-lineNumbers .cm-gutterElement")].find((n) => n.textContent === "2");
          const number = gutter?.getBoundingClientRect();
          return number?.y === line.y && number?.height === line.height;
        }),
      )
      .toBe(true);
    await viewer.getByRole("radio", { name: "Table", exact: true }).click();
    await expect(viewer.locator(".screen-data-grid__records")).toContainText("Graça");
    await page.setViewportSize({ width: 1280, height: 800 });
    await expect(grid.getByRole("gridcell", { name: "Graça" })).toBeVisible();

    await page.setViewportSize({ width: 390, height: 844 });
    await expect(viewer.locator(".screen-data-grid__records")).toBeVisible();
    await expect(viewer.locator(".screen-data-grid__records dl").first()).toContainText("贝伦");
    await expect(viewer.locator(".screen-data-grid__grid")).toBeHidden();
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.keyboard.press("Escape");

    writeFileSync(damaged, '{"place": broken json}\n');
    await api("refresh_space", { space: "getting-started" });
    await page.reload();
    await page.locator("a.screen-ftile", { hasText: "damaged.json" }).click();
    const broken = page.getByRole("dialog", { name: "damaged.json" });
    await expect(broken.locator(".cm-content")).toContainText("broken json");
    await expect(broken.getByRole("radio", { name: "Table" })).toHaveCount(0);
    await broken.getByRole("button", { name: "Copy", exact: true }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("broken json");
  } finally {
    await page.setViewportSize({ width: 1280, height: 800 });
    rmSync(data, { force: true });
    rmSync(damaged, { force: true });
    await api("refresh_space", { space: "getting-started" });
    await page.evaluate(() => {
      localStorage.removeItem("oikome.file.view.jsonl");
      localStorage.removeItem("oikome.file.view.json");
    });
  }
});

/** One MCP request from outside the browser, as an AI assistant sends it. */
let rpc = 0;
async function mcp(endpoint, token, method, params = {}, { modern = true, headers = {}, id = true } = {}) {
  const meta = {
    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
    "io.modelcontextprotocol/clientInfo": { name: "e2e", version: "1" },
    "io.modelcontextprotocol/clientCapabilities": {},
  };
  const body = { jsonrpc: "2.0", method, params: modern ? { ...params, _meta: meta } : params };
  if (id) body.id = ++rpc;
  const sent = { "content-type": "application/json", accept: "application/json, text/event-stream" };
  if (token) sent.authorization = `Bearer ${token}`;
  if (modern) {
    sent["mcp-protocol-version"] = "2026-07-28";
    sent["mcp-method"] = method;
    if (method === "tools/call") sent["mcp-name"] = params.name;
  }
  const res = await fetch(endpoint, { method: "POST", headers: { ...sent, ...headers }, body: JSON.stringify(body) });
  const text = await res.text();
  return { status: res.status, body: text ? JSON.parse(text) : null };
}

test("an AI assistant connects over MCP, reads only what it is given, and is cut off at once", async () => {
  await page.goto(`${base}/agents/mcp`);
  await expect(page.getByRole("heading", { name: "MCP", level: 1 })).toBeVisible();
  // What an agent may read is shown once one is connected.
  await expect(page.getByRole("region", { name: "Connected" })).toBeVisible();
  await expect(page.locator(".oik-group__title", { hasText: "can read" })).toHaveCount(0);
  await page.getByRole("button", { name: "Connect MCP Client", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Connect MCP Client", exact: true });
  await dialog.getByRole("button", { name: "Next", exact: true }).click();
  await dialog.getByRole("checkbox", { name: "getting-started" }).check();
  await dialog.getByRole("button", { name: "Next: Connect" }).click();
  // The command to paste, with its key, shown this once.
  const command = (await dialog.locator(".oik-copy__value").textContent()).trim();
  expect(command).toMatch(
    /^claude mcp add --transport http oikome http:\/\/127\.0\.0\.1:\d+\/mcp --header "Authorization: Bearer oik_[A-Za-z0-9_-]+"$/,
  );
  const endpoint = command.split(" ")[6];
  let token = command.match(/Bearer (oik_[A-Za-z0-9_-]+)/)[1];
  await expect(dialog).toContainText("Waiting for Claude Code…");
  // Its command may be run later: the dialog ends with Done either way.
  await expect(dialog.getByRole("button", { name: "Done" })).toHaveClass(/oik-button--primary/);

  // A client of the handshake era: initialize, then on without a session.
  const hello = await mcp(endpoint, token, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e", version: "1" } }, { modern: false });
  expect(hello.status).toBe(200);
  expect(hello.body.result.protocolVersion).toBe("2025-06-18");
  expect((await mcp(endpoint, token, "notifications/initialized", {}, { modern: false, id: false })).status).toBe(202);
  const legacy = await mcp(endpoint, token, "tools/list", {}, { modern: false, headers: { "mcp-protocol-version": "2025-06-18" } });
  expect(legacy.body.result.tools.map((t) => t.name)).toEqual(["list_collections", "search", "read", "read_row", "describe_table", "list_skills", "list_charts", "chart", "save_chart", "get_skill", "download_skill", "tag_files", "set_favorite", "save_collection"]);
  // The page sees it arrive.
  await expect(dialog).toContainText("Claude Code is connected", { timeout: 10_000 });
  await dialog.getByRole("button", { name: "Done" }).click();

  // A client of this revision: discovery, then only the published read and chart tools.
  const found = await mcp(endpoint, token, "server/discover");
  expect(found.body.result.supportedVersions).toContain("2026-07-28");
  expect(found.body.result.resultType).toBe("complete");
  const call = (name, args = {}) => mcp(endpoint, token, "tools/call", { name, arguments: args });
  const listed = await call("list_collections");
  expect(listed.body.result.structuredContent.collections.map((c) => c.name)).toEqual(["getting-started"]);
  const described = await call("describe_table", { collection: "getting-started", table: "files" });
  expect(described.body.result.structuredContent).toMatchObject({ type: "managed", format: "parquet" });
  expect(described.body.result.structuredContent.columns.find((c) => c.name === "text")).toMatchObject({ dataType: "VARCHAR", chartType: "text" });
  expect((await call("describe_table", { collection: "photo-library", table: "files" })).body.result.isError).toBe(true);
  const welcome = await call("search", { query: "welcome" });
  const hits = welcome.body.result.structuredContent.hits;
  expect(hits.length).toBeGreaterThan(0);
  expect(hits.every((h) => h.collection === "getting-started")).toBe(true);
  expect((await call("search", { query: "orsay" })).body.result.structuredContent.hits).toEqual([]);
  const elsewhere = await call("search", { query: "orsay", collection: "photo-library" });
  expect(elsewhere.body.result.isError).toBe(true);
  expect(elsewhere.body.result.content[0].text).toBe("there is no collection photo-library");
  // The article, read whole (its pictures, named welcome-…, match too).
  const article = hits.find((h) => h.key?.[0] === "1 Welcome.md");
  const row = await call("read_row", { collection: article.collection, table: article.table, key: article.key });
  expect(row.body.result.structuredContent.fields.text).toMatch(/Oikome brings the files on your computer together/);
  const owners = await call("run_sql", { sql: "SELECT 1" });
  expect(owners.body.error.code).toBe(-32602);

  // Refused: a web page, no key or another, a stream, headers that differ from the body.
  expect((await mcp(endpoint, token, "tools/list", {}, { headers: { origin: "https://example.com" } })).status).toBe(403);
  expect((await mcp(endpoint, null, "tools/list")).status).toBe(401);
  expect((await mcp(endpoint, "oik_someone-else", "tools/list")).status).toBe(401);
  expect((await fetch(endpoint, { headers: { authorization: `Bearer ${token}` } })).status).toBe(405);
  const mismatch = await mcp(endpoint, token, "tools/list", {}, { headers: { "mcp-method": "tools/call" } });
  expect(mismatch.status).toBe(400);
  expect(mismatch.body.error.code).toBe(-32020);

  // Given the photos on the page, it sees them, and a photo comes as an image.
  await page.reload();
  await page.getByRole("switch", { name: "Claude Code can read: photo-library" }).click();
  await expect(page.getByRole("switch", { name: "Claude Code can read: photo-library" })).toHaveAttribute("aria-checked", "true");
  const photos = (await call("search", { query: "orsay" })).body.result.structuredContent.hits;
  const photo = photos.find((h) => h.collection === "photo-library");
  expect(photo).toBeTruthy();
  const picture = await call("read_row", { collection: photo.collection, table: photo.table, key: photo.key });
  expect(picture.body.result.content.some((c) => c.type === "image" && c.mimeType.startsWith("image/"))).toBe(true);

  // What it searched and read, on its page and in Activity.
  await page.reload();
  await expect(page.getByText("Claude Code searched getting-started for “welcome”").first()).toBeVisible();
  await page.goto(`${base}/activity`);
  await page.getByRole("radio", { name: "Agents" }).click();
  await expect(page.getByText("searched getting-started for “welcome”").first()).toBeVisible();
  await expect(page.getByText("was turned away from photo-library").first()).toBeVisible();
  // The requests with no key or someone else's, turned away at the door.
  await expect(page.getByText("tried to connect as an agent and was turned away").first()).toBeVisible();
  await page.getByRole("button", { name: /tried to connect as an agent and was turned away/ }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Open MCP" }).click();
  await expect(page).toHaveURL(`${base}/agents/mcp`);

  // Its key lost, a new command comes from Edit. It was used, so that is
  // asked first; the old key stops at once and the agent waits until the
  // new one is used.
  await page.goto(`${base}/agents/mcp`);
  const connectedList = page.getByRole("region", { name: "Connected" });
  await page.getByRole("button", { name: "Edit Claude Code" }).click();
  await page.getByRole("button", { name: "Get a New Command…", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Get a new command for Claude Code?" })
    .getByRole("button", { name: "Get a New Command", exact: true })
    .click();
  const renewed = page.getByRole("dialog", { name: "New Command for Claude Code" });
  const again = (await renewed.locator(".oik-copy__value").textContent()).trim();
  const lost = token;
  token = again.match(/Bearer (oik_[A-Za-z0-9_-]+)/)[1];
  expect(token).not.toBe(lost);
  await expect(renewed).toContainText("photo-library");
  await expect(renewed).toContainText("If it's lost, choose Get a New Command… in Edit.");
  expect((await mcp(endpoint, lost, "tools/list")).status).toBe(401);
  await renewed.getByRole("button", { name: "Done" }).click();
  await expect(connectedList.locator(".oik-status--run")).toHaveText("Waiting");
  expect((await call("list_collections")).status).toBe(200);
  await page.reload();
  await expect(connectedList.locator(".oik-status--ok")).toHaveText("Connected");

  // Its access ended: the very next request is refused; removed, it's gone.
  await page.getByRole("button", { name: "Edit Claude Code" }).click();
  await page.getByRole("button", { name: "End Access" }).click();
  await page.getByRole("dialog", { name: "End Claude Code's access?" }).getByRole("button", { name: "End Access" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Ended Claude Code's access.");
  expect((await call("list_collections")).status).toBe(401);
  await page.getByRole("button", { name: "Remove Claude Code" }).click();
  await page.getByRole("dialog", { name: "Remove Claude Code?" }).getByRole("button", { name: "Remove" }).click();
  await expect(page.getByText("No MCP client is connected yet.", { exact: false })).toBeVisible();
});

test("Agents › Skills: a skill written here, turned on, reaches any MCP client", async () => {
  // Agents opens on MCP; its group in the sidebar opens with it.
  await page.goto(`${base}/agents`);
  await expect(page).toHaveURL(`${base}/agents/mcp`);
  const sidebar = page.locator(".screen-sidebar");
  await expect(sidebar.getByRole("button", { name: "Agents" })).toHaveAttribute("aria-expanded", "true");
  await sidebar.getByRole("link", { name: "Skills", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Skills", level: 1 })).toBeVisible();
  await expect(page.locator(".screen-crumb")).toContainText("Agents");
  // With no skill yet, its note says only where skills are kept.
  await expect(
    page.getByText("Kept in Oikome/Skills on this computer; Oikome never runs a skill's scripts.", { exact: true }),
  ).toBeVisible();
  await expect(page.getByText(/^The switch: whether/)).toHaveCount(0);
  await expect(page.getByText("No skills yet.", { exact: false })).toBeVisible();

  // New Skill: Oikome writes SKILL.md, then the owner fills it in.
  await page.getByRole("button", { name: "Add Skill" }).click();
  const adding = page.getByRole("dialog", { name: "Add Skill" });
  await adding.getByRole("textbox", { name: "Name" }).fill("Packing List");
  await adding.getByRole("textbox", { name: "Description" }).fill("Use when packing for a trip.");
  await adding.getByRole("button", { name: "Create Skill" }).click();
  await expect(adding).toContainText("A skill's name is lowercase letters");
  await adding.getByRole("textbox", { name: "Name" }).fill("packing-list");
  await adding.getByRole("button", { name: "Create Skill" }).click();
  await expect(page).toHaveURL(`${base}/agents/skills/packing-list`);
  // SKILL.md begins with a heading of the same name.
  await expect(page.locator(".screen-title")).toHaveText("packing-list");
  await expect(page.getByRole("switch", { name: "Your agents can use packing-list" })).toHaveAttribute("aria-checked", "true");
  await page.getByRole("button", { name: "Edit SKILL.md" }).click();
  const editing = page.getByRole("dialog", { name: "Edit SKILL.md · packing-list" });
  await editing.locator(".cm-content").click();
  await page.keyboard.press("ControlOrMeta+End");
  await page.keyboard.type("\n- Passport\n");
  await editing.getByRole("button", { name: "Save" }).click();
  await expect(page.locator(".screen-skill-md")).toContainText("Passport");

  // Shown to all contacts; still only on this computer otherwise.
  await page.getByRole("button", { name: "Share…" }).click();
  const sharing = page.getByRole("dialog", { name: "Share packing-list" });
  await sharing.getByRole("radio", { name: /All contacts/ }).check();
  await sharing.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("All contacts").first()).toBeVisible();

  // Any MCP client: a tool, resources, the Skills extension, and a ZIP to install.
  const connected = await api("connect_assistant", { name: "Skill Reader", app: "other", collections: [] });
  const endpoint = `${base}/mcp`;
  const call = (name, args = {}) => mcp(endpoint, connected.token, "tools/call", { name, arguments: args });
  const listed = (await call("list_skills")).body.result.structuredContent.skills;
  expect(listed.map((skill) => [skill.source, skill.name])).toEqual([
    ["oikome", "oikome-knowledge"],
    ["owner", "packing-list"],
  ]);
  const uri = "skill://oikome/skills/packing-list/SKILL.md";
  expect(listed[1].uri).toBe(uri);
  const resources = (await mcp(endpoint, connected.token, "resources/list")).body.result.resources;
  expect(resources.map((resource) => resource.uri)).toContain(uri);
  const read = (await mcp(endpoint, connected.token, "resources/read", { uri })).body.result.contents[0];
  expect(read.mimeType).toBe("text/markdown");
  expect(read.text).toContain("- Passport");
  const extension = (await mcp(endpoint, connected.token, "skills/list")).body.result;
  expect(extension.skills.map((skill) => skill.uri)).toContain(uri);
  const ticket = (await call("download_skill", { name: "packing-list" })).body.result.structuredContent;
  expect(ticket.url).toMatch(new RegExp(`^${base}/skills/download/[0-9a-f]{48}/packing-list\\.zip$`));
  const zip = await fetch(ticket.url);
  expect(zip.status).toBe(200);
  expect(zip.headers.get("content-type")).toBe("application/zip");
  expect(zip.headers.get("content-disposition")).toBe('attachment; filename="packing-list.zip"');
  expect(Buffer.from(await zip.arrayBuffer()).subarray(0, 2).toString()).toBe("PK");
  expect((await fetch(ticket.url)).status).toBe(404);

  // Turned off, no agent is offered it; what it fetched shows in Activity.
  await page.reload();
  await expect(page.getByText("Skill Reader", { exact: true })).toBeVisible();
  await page.getByRole("switch", { name: "Your agents can use packing-list" }).click();
  await expect(page.getByRole("switch", { name: "Your agents can use packing-list" })).toHaveAttribute("aria-checked", "false");
  const after = (await call("list_skills")).body.result.structuredContent.skills;
  expect(after.map((skill) => skill.name)).toEqual(["oikome-knowledge"]);
  await page.goto(`${base}/activity`);
  const fetched = page.getByRole("row").filter({ hasText: "got the skill packing-list" });
  await expect(fetched.first()).toContainText("Skill Reader");
  // Listing skills of no collection reads none.
  await expect(page.getByRole("row").filter({ hasText: "Skill Reader read" })).toHaveCount(0);

  // Deleted, after asking.
  await page.goto(`${base}/agents/skills/packing-list`);
  await page.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
  await page.getByRole("dialog", { name: "Delete packing-list?" }).getByRole("button", { name: "Delete" }).click();
  await expect(page).toHaveURL(`${base}/agents/skills`);
  await expect(page.getByText("No skills yet.", { exact: false })).toBeVisible();
  await api("remove_assistant", { id: connected.assistant.id });
});

test("an allowed agent organizes files, shows one Activity line, and its run is undone", async () => {
  const connected = await api("connect_assistant", {
    name: "Organizer",
    app: "other",
    collections: ["getting-started"],
  });
  const token = connected.token;
  const call = (name, args = {}) => mcp(`${base}/mcp`, token, "tools/call", { name, arguments: args });

  // Off by default; the owner turns it on for this collection beside "can read".
  await page.goto(`${base}/agents/mcp`);
  const allow = page.getByRole("switch", { name: "Allow Organizing: getting-started" });
  await expect(allow).toHaveAttribute("aria-checked", "false");
  await allow.click();
  await expect(allow).toHaveAttribute("aria-checked", "true");

  const tagged = await call("tag_files", { collection: "getting-started", paths: ["1 Welcome.md"], add: ["agent-pick"] });
  expect(tagged.body.result.isError).toBeUndefined();
  const favorite = await call("set_favorite", { collection: "getting-started", paths: ["1 Welcome.md"], favorite: true });
  expect(favorite.body.result.isError).toBeUndefined();
  const saved = await call("save_collection", { collection: "getting-started", name: "Agent picks", tags: ["agent-pick"], updated: true });
  expect(saved.body.result.structuredContent.saved.name).toBe("Agent picks");

  await page.goto(`${base}/collections/getting-started`);
  await expect(page.locator("a.screen-ftile", { hasText: "1 Welcome.md" })).toContainText("agent-pick");

  await page.goto(`${base}/activity`);
  await page.getByRole("radio", { name: "Agents" }).click();
  const line = page.getByText("organized getting-started").first();
  await expect(line).toBeVisible();
  await line.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Tags changed.");
  await expect(dialog).toContainText("Favorites changed.");
  await expect(dialog).toContainText("Saved the collection “Agent picks”.");
  await dialog.getByRole("button", { name: "Undo" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Undone:");

  await page.goto(`${base}/collections/getting-started`);
  await expect(page.locator("a.screen-ftile", { hasText: "1 Welcome.md" })).not.toContainText("agent-pick");
  await page.goto(`${base}/collections`);
  await expect(page.locator("a.screen-cover", { hasText: "Agent picks" })).toHaveCount(0);
  await api("remove_assistant", { id: connected.assistant.id });
});

test("Kimi Code and Codex get their own working MCP configuration", async () => {
  for (const app of ["Kimi Code", "Codex"]) {
    await page.goto(`${base}/agents/mcp`);
    await page.getByRole("button", { name: "Connect MCP Client", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Connect MCP Client", exact: true });
    await dialog.getByRole("radio", { name: new RegExp(app) }).check();
    await dialog.getByRole("button", { name: "Next", exact: true }).click();
    await dialog.getByRole("checkbox", { name: "getting-started" }).check();
    await dialog.getByRole("button", { name: "Next: Connect" }).click();
    await expect(dialog.locator(".oik-copy__value")).toHaveCount(0);
    await dialog.getByRole("button", { name: "Set up manually" }).click();
    const configuration = (await dialog.locator(".oik-copy__value").textContent()).trim();
    expect(configuration).not.toContain("--profile");
    expect(configuration).not.toContain("profile kimi");
    let endpoint, token;
    if (app === "Kimi Code") {
      const parsed = JSON.parse(configuration);
      endpoint = parsed.mcpServers.oikome.url;
      token = parsed.mcpServers.oikome.headers.Authorization.replace("Bearer ", "");
    } else {
      endpoint = configuration.match(/url = "([^"]+)"/)[1];
      token = configuration.match(/Authorization = "Bearer ([^"]+)"/)[1];
      expect(configuration).toContain("[mcp_servers.oikome]");
    }
    expect(endpoint).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/mcp$/);
    expect(token).toMatch(/^oik_[A-Za-z0-9_-]+$/);
    const hello = await mcp(endpoint, token, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e", version: "1" } }, { modern: false });
    expect(hello.status).toBe(200);
    const tools = await mcp(endpoint, token, "tools/list", {}, { modern: false, headers: { "mcp-protocol-version": "2025-06-18" } });
    expect(tools.body.result.tools.map((tool) => tool.name)).toEqual(["list_collections", "search", "read", "read_row", "describe_table", "list_skills", "list_charts", "chart", "save_chart", "get_skill", "download_skill", "tag_files", "set_favorite", "save_collection"]);
    await expect(dialog).toContainText(`${app} is connected`, { timeout: 10_000 });
    await dialog.getByRole("button", { name: "Done" }).click();
    await page.getByRole("button", { name: `Edit ${app}` }).click();
    await page.getByRole("button", { name: "End Access" }).click();
    await page.getByRole("dialog", { name: `End ${app}'s access?` }).getByRole("button", { name: "End Access" }).click();
    await page.getByRole("button", { name: `Remove ${app}` }).click();
    await page.getByRole("dialog", { name: `Remove ${app}?` }).getByRole("button", { name: "Remove" }).click();
  }
});

test("one-click MCP setup configures isolated Kimi Code and Codex homes safely", async ({ browser }) => {
  const root = mkdtempSync(join(tmpdir(), "oikome-one-click-"));
  const isolated = await serveWeb(root, { ...ENV, HOME: root });
  const isolatedContext = await browser.newContext();
  const local = await isolatedContext.newPage();
  const localBase = new URL(readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim()).origin;
  const connect = async (app) => {
    await local.goto(`${localBase}/agents/mcp`);
    await local.getByRole("button", { name: "Connect MCP Client", exact: true }).click();
    const dialog = local.getByRole("dialog", { name: "Connect MCP Client", exact: true });
    await dialog.getByRole("radio", { name: new RegExp(app) }).check();
    await dialog.getByRole("button", { name: "Next", exact: true }).click();
    await dialog.getByRole("button", { name: "Next: Connect" }).click();
    return dialog;
  };
  try {
    await local.goto(readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim());
    await local.evaluate(async () => {
      for (const [op, body] of [["rename_node", { name: "One-click MCP" }], ["confirm_recovery_key", {}]]) {
        const response = await fetch(`/api/${op}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
        const result = await response.json();
        if (result.code) throw new Error(result.message ?? result.code);
      }
    });
    for (const app of ["Kimi Code", "Codex"]) {
      const path = app === "Kimi Code" ? join(root, ".kimi-code", "mcp.json") : join(root, ".codex", "config.toml");
      let dialog = await connect(app);
      await expect(dialog.locator(".oik-copy__value")).toHaveCount(0);
      await dialog.getByRole("button", { name: `Connect ${app}`, exact: true }).click();
      await expect(dialog).toContainText(`${app} is configured`);
      if (process.platform !== "win32") expect(statSync(path).mode & 0o777).toBe(0o600);
      let text = readFileSync(path, "utf8");
      expect(text).not.toContain("--profile");
      let token;
      if (app === "Kimi Code") {
        const saved = JSON.parse(text);
        token = saved.mcpServers.oikome.headers.Authorization.replace("Bearer ", "");
        saved.mcpServers.oikome.deferred = true;
        saved.mcpServers.other = { url: "https://example.com/mcp" };
        writeFileSync(path, JSON.stringify(saved, null, 2));
      } else {
        token = text.match(/Authorization = "Bearer ([^"]+)"/)[1];
        writeFileSync(path, `# keep me\n${text}`.replace("http_headers =", "enabled_tools = [\"search\"]\nhttp_headers ="));
      }
      expect((await mcp(`${localBase}/mcp`, token, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "one-click-e2e", version: "1" } }, { modern: false })).status).toBe(200);
      await expect(dialog).toContainText(`${app} is connected`, { timeout: 10_000 });
      await dialog.getByRole("button", { name: "Done" }).click();

      dialog = await connect(app);
      await dialog.getByRole("button", { name: `Connect ${app}`, exact: true }).click();
      const replace = local.getByRole("dialog", { name: `Update Oikome in ${app}?` });
      await expect(replace).toContainText("other settings");
      await replace.getByRole("button", { name: "Update Configuration" }).click();
      await expect(dialog).toContainText(`${app} is configured`);
      text = readFileSync(path, "utf8");
      if (app === "Kimi Code") {
        const saved = JSON.parse(text);
        expect(saved.mcpServers.oikome.deferred).toBe(true);
        expect(saved.mcpServers.other.url).toBe("https://example.com/mcp");
      } else {
        expect(text).toContain("# keep me");
        expect(text).toContain('enabled_tools = ["search"]');
      }
      await dialog.getByRole("button", { name: "Done" }).click();
    }
  } finally {
    await isolatedContext.close();
    isolated.kill();
    rmSync(root, { recursive: true, force: true });
  }
});

test("removing an MCP plugin hides its client until the owner restores it", async () => {
  await page.goto(`${base}/agents/mcp`);
  await page.getByRole("button", { name: "Connect MCP Client", exact: true }).click();
  let dialog = page.getByRole("dialog", { name: "Connect MCP Client", exact: true });
  await expect(dialog.getByRole("radio", { name: "Kimi Code", exact: true })).toBeVisible();
  await expect(dialog.getByRole("radio", { name: /Another app/ })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();

  await page.goto(`${base}/plugins`);
  await page.getByRole("button", { name: "Settings: Kimi Code" }).click();
  await page.getByRole("dialog", { name: "Kimi Code" }).getByRole("button", { name: "Remove Plugin" }).click();
  await page.getByRole("dialog", { name: "Remove Kimi Code?" }).getByRole("button", { name: "Remove" }).click();
  await page.goto(`${base}/agents/mcp`);
  await page.getByRole("button", { name: "Connect MCP Client", exact: true }).click();
  dialog = page.getByRole("dialog", { name: "Connect MCP Client", exact: true });
  await expect(dialog.getByRole("radio", { name: "Kimi Code", exact: true })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();

  // Oikome's own plugins come back from Browse, though the catalog doesn't list them.
  await page.goto(`${base}/plugins?tab=browse`);
  const installed = page.waitForResponse((response) => response.url().endsWith("/api/install_plugin") && response.ok());
  await page.getByRole("button", { name: "Add Kimi Code", exact: true }).first().click();
  await installed;
  await expect(page.locator(".oik-toasts")).toContainText("Added Kimi Code.");
  await page.goto(`${base}/agents/mcp`);
  await page.getByRole("button", { name: "Connect MCP Client", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Connect MCP Client", exact: true }).getByRole("radio", { name: "Kimi Code", exact: true })).toBeVisible();
});

test("Browse adds a catalog plugin, telling once what community plugins are", async () => {
  // The node reads the catalog when it starts; Check Now reads it again.
  await page.goto(`${base}/plugins`);
  await page.getByRole("button", { name: "Check Now" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Your plugins are up to date.");
  await expect(page.getByText(/^Checked for updates: /)).toBeVisible();
  await page.getByRole("radio", { name: "Browse" }).click();
  await expect(page).toHaveURL(/\/plugins\?tab=browse$/);
  await expect(page.getByRole("heading", { name: "New" })).toBeVisible();

  // Its details: what it reads, that it can't reach the internet, the version.
  await page.getByRole("button", { name: "Details: Trip Photos" }).first().click();
  let details = page.getByRole("dialog", { name: "Trip Photos" });
  await expect(details).toContainText("Photos, with the day each was taken");
  await expect(details).toContainText("None. It can't reach the internet.");
  await expect(details).toContainText("1.0.0");
  await expect(details).toContainText("The first version.");
  await details.getByRole("button", { name: "Add", exact: true }).click();
  const notice = page.getByRole("dialog", { name: "Add plugins from the community?" });
  await expect(notice).toContainText("Community plugins are made by other people.");
  await notice.getByRole("button", { name: "Continue" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Added Trip Photos.");
  await expect(page.locator(".screen-catalog-card", { hasText: "Trip Photos" }).first()).toContainText("Installed");

  // Searching finds it; the address keeps the search.
  await page.getByRole("searchbox", { name: "Search plugins" }).fill("trip");
  await expect(page).toHaveURL(/q=trip/);
  await expect(page.getByText("1 plugin matches “trip”")).toBeVisible();

  // Installed, it reads nothing until a card is added on Home.
  await page.getByRole("radio", { name: "Installed" }).click();
  const row = page.getByRole("table", { name: "Home Cards" }).locator("tbody tr", { hasText: "Trip Photos" });
  await expect(row).toContainText("Nothing yet");
  await row.getByRole("button", { name: "Settings: Trip Photos" }).click();
  const settings = page.getByRole("dialog", { name: "Trip Photos" });
  await expect(settings.getByRole("checkbox", { name: "Update automatically" })).toBeChecked();
  await settings.getByRole("button", { name: "Remove Plugin" }).click();
  await page.getByRole("dialog", { name: "Remove Trip Photos?" }).getByRole("button", { name: "Remove" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Removed Trip Photos.");

  // The notice was once on this device: added again, it isn't shown.
  await page.goto(`${base}/plugins?tab=browse`);
  await page.getByRole("button", { name: "Add Trip Photos", exact: true }).first().click();
  await expect(page.locator(".oik-toasts")).toContainText("Added Trip Photos.");
  await expect(notice).toHaveCount(0);
  await api("remove_plugin", { id: "trip-photos" });
});

test("Home is arranged in place: a card is dragged, widened, taken off and put back", async () => {
  await page.goto(`${base}/`);
  await page.getByRole("button", { name: "Arrange" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  // The cards themselves, not the rows inside them (inert while arranging).
  const cards = page.getByRole("list", { name: "Cards on Home" }).locator(":scope > [role='listitem']");
  await expect(cards).toHaveCount(7);
  await expect(cards.first()).toHaveAccessibleName("getting-started, 1 of 7");

  // Dragged by the mouse: Recently added goes before the pinned guide.
  const from = await cards.nth(1).boundingBox();
  const to = await cards.nth(0).boundingBox();
  await page.mouse.move(from.x + from.width / 2, from.y + 40);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2 - 20, from.y + 40, { steps: 3 });
  await page.mouse.move(to.x + 40, to.y + 40, { steps: 12 });
  await page.mouse.up();
  await expect(cards.first()).toHaveAccessibleName("Recently added, 1 of 7");

  // The arrow keys move a focused card back.
  await cards.first().focus();
  await page.keyboard.press("ArrowRight");
  await expect(cards.first()).toHaveAccessibleName("getting-started, 1 of 7");

  // Its corner sets how many of the twelve columns it spans.
  const width = page.getByRole("slider", { name: "Width of Recently added" });
  await expect(width).toHaveAttribute("aria-valuenow", "8");
  await width.focus();
  await page.keyboard.press("End");
  await expect(width).toHaveAttribute("aria-valuenow", "12");

  // Taken off, then put back from Add a Card.
  await page.getByRole("button", { name: "Remove Places from Home" }).click();
  await expect(cards).toHaveCount(6);
  await page.getByRole("button", { name: "Add a Card" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a Card" });
  // Three of Oikome's, the pinned guide among the collections, two charts.
  await expect(dialog.getByText("On Home")).toHaveCount(6);
  await dialog.getByRole("listitem").filter({ hasText: "Places" }).getByRole("button", { name: "Add" }).click();
  await expect(dialog.getByText("On Home")).toHaveCount(7);
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(cards).toHaveCount(7);
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("list", { name: "Cards on Home" })).toHaveCount(0);

  // The node keeps each change.
  const kept = [
    "pin:getting-started:4",
    "recent:12",
    "chart:followers:6",
    "chart:revenue-by-month:6",
    "photo:4",
    "activity:4",
    "places:5",
  ];
  await expect
    .poll(async () => (await api("node_info")).homeCards?.map((card) => `${card.id}:${card.width}`))
    .toEqual(kept);
  await page.reload();
  // The charts' cards come once their collections are read.
  await expect
    .poll(() =>
      page
        .locator(".screen-slot")
        .evaluateAll((slots) => slots.map((slot) => getComputedStyle(slot).getPropertyValue("--span").trim())),
    )
    .toEqual(["4", "12", "6", "6", "4", "4", "5"]);
});

test("collections, folders and files are pinned to Home from their own menus", async () => {
  const before = (await api("node_info")).homeCards;
  const toasts = page.locator(".oik-toasts");

  // A folder, from the menu of the folder open on its collection's page.
  await page.goto(`${base}/collections/photo-library?folder=Landscape`);
  await page.getByRole("button", { name: "More actions for photo-library" }).click();
  await page.getByRole("menuitem", { name: "Pin Landscape to Home" }).click();
  await expect(toasts).toContainText("Pinned to Home");
  // View goes to the card and points it out.
  await toasts.getByRole("button", { name: "View" }).click();
  await expect(page).toHaveURL(/\/\?card=pin%3A[0-9a-f]{12}$/);
  const landscape = page.getByRole("region", { name: "Landscape", exact: true });
  await expect(landscape).toHaveClass(/is-highlighted/);
  await expect(landscape).toContainText("photo-library · 6 photos");
  // The whole card opens the folder.
  await expect(landscape.getByRole("link", { name: "Landscape" })).toHaveAttribute("href", "/collections/photo-library?folder=Landscape");

  // A file, from its viewer: the line shows inside the open viewer.
  await page.goto(`${base}/collections/brand-deals?table=files&item=${encodeURIComponent("Deal checklist.md")}`);
  const viewer = page.getByRole("dialog", { name: "Deal checklist.md" });
  await viewer.getByRole("button", { name: "More actions for Deal checklist.md" }).click();
  await page.getByRole("menuitem", { name: "Pin to Home" }).click();
  await expect(viewer.locator(".oik-toasts")).toContainText("Pinned to Home");
  await viewer.getByRole("button", { name: "More actions for Deal checklist.md" }).click();
  await expect(page.getByRole("menuitem", { name: "Unpin from Home" })).toBeVisible();
  await page.keyboard.press("Escape");

  // A collection, from Add a Card.
  await page.goto(`${base}/`);
  await page.getByRole("button", { name: "Arrange" }).click();
  await page.getByRole("button", { name: "Add a Card" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a Card" });
  const tiktok = dialog.getByRole("listitem").filter({ hasText: "tiktok-analytics" });
  await expect(dialog.getByText("To pin a folder or file, open it and choose Pin to Home.")).toBeVisible();
  await tiktok.getByRole("button", { name: "Add" }).click();
  await expect(tiktok.getByText("On Home")).toBeVisible();
  await dialog.getByRole("button", { name: "Done" }).click();
  await page.getByRole("button", { name: "Done" }).click();

  // Each shows what it holds now: a note's beginning, a collection's cover.
  await expect(page.getByRole("region", { name: "Deal checklist.md", exact: true }).getByRole("heading", { name: "Deal checklist", exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "tiktok-analytics", exact: true })).toContainText("Local · 4 files");

  // Taken off from its own menu.
  await landscape.hover();
  await landscape.getByRole("button", { name: "Actions for Landscape" }).click();
  await page.getByRole("menuitem", { name: "Remove from Home" }).click();
  await expect(toasts).toContainText("Landscape is off Home.");
  await expect(landscape).toHaveCount(0);

  // Removing a collection asks whether its cards go too: by default, they do.
  await api("create_space", { name: "pinned-scratch", kind: "analytical" });
  await page.goto(`${base}/collections/pinned-scratch`);
  await page.getByRole("button", { name: "More actions for pinned-scratch" }).click();
  await page.getByRole("menuitem", { name: "Pin to Home" }).click();
  await expect(toasts).toContainText("Pinned to Home");
  await page.getByRole("button", { name: "More actions for pinned-scratch" }).click();
  await page.getByRole("menuitem", { name: "Remove Collection" }).click();
  const remove = page.getByRole("dialog", { name: "Remove pinned-scratch?" });
  await expect(remove.getByRole("checkbox", { name: "Also unpin it from Home" })).toBeChecked();
  await remove.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(page).toHaveURL(/\/collections$/);
  expect((await api("node_info")).homeCards.some((card) => card.pin?.space === "pinned-scratch")).toBe(false);

  await api("set_home_cards", { cards: before });
});

test("saved charts are added to Home and published as snapshots", async () => {
  const workspace = await chartWorkspace("chart-home-one");
  /** The one Home button of the analysis page, in each of its four states. */
  const homeButton = (name) => page.locator(".screen-explorer__actions").getByRole("button", { name, exact: true });
  const oldOnHome = page.getByText("Home shows an older version", { exact: true });
  try {
    // 1. A saved chart not on Home: Publish to Home, then follow the toast to Home.
    await page.goto(`${base}/collections/${workspace.name}?view=analysis&table=spending`);
    await homeButton("Publish to Home").click();
    await expect(page.locator(".screen-explorer__toasts")).toContainText("Published to Home");
    // On Home and as published: Published ⌄, a quieter button with a menu.
    await expect(homeButton("Published")).toBeVisible();
    await expect(homeButton("Published")).toHaveClass(/oik-button--secondary/);
    await expect(homeButton("Publish to Home")).toHaveCount(0);
    await page.getByRole("button", { name: "View", exact: true }).click();
    await expect(page).toHaveURL(`${base}/`);
    await expect(page.getByRole("region", { name: "Default Chart", exact: true })).toBeVisible();
    let analysis = await api("file_analysis", { space: workspace.name });
    const defaultView = analysis.tables[0].views[0].id;
    expect(chartCard(await api("node_info"), workspace.name, defaultView)).toBeTruthy();

    // 2. Save another chart and add it through Arrange, grouped by its table.
    await page.goto(`${base}/collections/${workspace.name}?view=analysis&table=spending`);
    await page.getByRole("button", { name: "New Chart", exact: true }).click();
    await page.getByRole("button", { name: "Save…", exact: true }).click();
    await page.getByRole("dialog", { name: "Save Chart" }).getByLabel("Chart name").fill("Eating out by month");
    await page.getByRole("dialog", { name: "Save Chart" }).getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("button", { name: "Actions for Eating out by month" })).toBeVisible();
    await expect(homeButton("Publish to Home")).toHaveClass(/oik-button--primary/);
    // Not on Home, with a change not saved: Save and Publish, beside the primary Save.
    await page.getByLabel("Chart Type").selectOption("bar");
    await expect(homeButton("Save and Publish")).toHaveClass(/oik-button--secondary/);
    await expect(homeButton("Save")).toHaveClass(/oik-button--primary/);
    await page.getByRole("button", { name: "Discard Changes", exact: true }).click();
    await expect(homeButton("Publish to Home")).toBeVisible();
    analysis = await api("file_analysis", { space: workspace.name });
    const view = analysis.tables[0].views.find((candidate) => candidate.name === "Eating out by month").id;
    await page.goto(`${base}/`);
    await page.getByRole("button", { name: "Arrange", exact: true }).click();
    await page.getByRole("button", { name: "Add a Card", exact: true }).click();
    const choices = page.getByRole("dialog", { name: "Add a Card" });
    await expect(choices.getByText(`${workspace.name}.spending`, { exact: true })).toBeVisible();
    await choices.getByRole("listitem").filter({ hasText: "Eating out by month" }).getByRole("button", { name: "Add", exact: true }).click();
    await expect(choices.getByRole("listitem").filter({ hasText: "Eating out by month" }).getByText("On Home", { exact: true })).toBeVisible();
    await choices.getByRole("button", { name: "Done", exact: true }).click();
    await page.getByRole("button", { name: "Done", exact: true }).click();
    const card = page.getByRole("region", { name: "Eating out by month", exact: true });
    await expect(card).toBeVisible();
    const publishedBefore = chartCard(await api("node_info"), workspace.name, view);
    expect(JSON.parse(publishedBefore.chart.config).chart).toBe("column");
    expect(publishedBefore.chart.savedAtMs).toBeGreaterThan(0);

    // 3. Saving a line chart does not change the snapshot; Republish does.
    await card.getByRole("link", { name: "Eating out by month", exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/collections/${workspace.name}\\?.*chart=${view}`));
    await expect(homeButton("Published")).toBeVisible();
    await page.getByLabel("Chart Type").selectOption("line");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(homeButton("Republish")).toHaveClass(/oik-button--primary/);
    await expect(oldOnHome).toBeVisible();
    expect(JSON.parse((await api("file_analysis", { space: workspace.name })).tables[0].views.find((candidate) => candidate.id === view).config).chart).toBe("line");
    expect(JSON.parse(chartCard(await api("node_info"), workspace.name, view).chart.config).chart).toBe("column");
    await homeButton("Republish").click();
    await expect(page.locator(".screen-explorer__toasts")).toContainText("Republished to Home");
    await expect(homeButton("Published")).toBeVisible();
    await expect(oldOnHome).toHaveCount(0);
    await expect.poll(async () => JSON.parse(chartCard(await api("node_info"), workspace.name, view).chart.config).chart).toBe("line");

    // 4. On Home with a change not saved: Republish saves it, then publishes it.
    await page.getByLabel("Chart Type").selectOption("area");
    await expect(homeButton("Republish")).toHaveClass(/oik-button--secondary/);
    await expect(oldOnHome).toBeVisible();
    await homeButton("Republish").click();
    await expect(page.locator(".screen-explorer__toasts")).toContainText("Republished to Home");
    await expect(homeButton("Published")).toBeVisible();
    await expect(page.getByText("Edited", { exact: true })).toHaveCount(0);
    await expect.poll(async () => JSON.parse((await api("file_analysis", { space: workspace.name })).tables[0].views.find((candidate) => candidate.id === view).config).chart).toBe("area");
    await expect.poll(async () => JSON.parse(chartCard(await api("node_info"), workspace.name, view).chart.config).chart).toBe("area");

    // Published ⌄ says when, offers View Home and Remove from Home, and never Republish.
    await homeButton("Published").click();
    const publishedMenu = page.getByRole("menu");
    await expect(publishedMenu.getByText(/^Published /)).toBeVisible();
    await expect(publishedMenu.getByRole("menuitem")).toHaveText(["View Home", "Remove from Home"]);
    await publishedMenu.getByRole("menuitem", { name: "View Home", exact: true }).click();
    const publishedId = chartCard(await api("node_info"), workspace.name, view).id;
    await expect(page).toHaveURL(`${base}/?chart=${encodeURIComponent(publishedId)}`);
    await expect(page.getByRole("region", { name: "Eating out by month", exact: true })).toHaveClass(/is-highlighted/);

    // 5. The title opens that saved chart again, with the way back to Home;
    //    another page of the collection leaves the way back behind.
    await page.goto(`${base}/`);
    await page.getByRole("region", { name: "Eating out by month", exact: true }).getByRole("link", { name: "Eating out by month", exact: true }).click();
    await expect(page.getByRole("button", { name: "Actions for Eating out by month" })).toBeVisible();
    await expect(page).toHaveURL(new RegExp(`/collections/${workspace.name}\\?.*chart=${view}`));
    const backHome = page.getByRole("link", { name: "Back to Home", exact: true });
    await expect(backHome).toBeVisible();
    await page.getByRole("radio", { name: "Files", exact: true }).click();
    await expect(backHome).toHaveCount(0);
    await page.getByRole("radio", { name: "Analysis", exact: true }).click();
    await expect(page.getByRole("button", { name: "Actions for Default Chart" })).toBeVisible();
    await expect(backHome).toHaveCount(0);
    await page.goto(`${base}/`);
    await page.getByRole("region", { name: "Eating out by month", exact: true }).getByRole("link", { name: "Eating out by month", exact: true }).click();
    await expect(backHome).toBeVisible();
    // Phones keep one column.
    await page.setViewportSize({ width: 390, height: 844 });
    expect((await sideways()).over).toBeLessThanOrEqual(0);
    await backHome.click();
    await expect(page).toHaveURL(`${base}/`);
    const phoneCard = page.getByRole("region", { name: "Eating out by month", exact: true });
    await expect(phoneCard).toBeVisible();
    await expect(phoneCard.getByRole("button", { name: "Actions for Eating out by month", exact: true })).toBeVisible();
    expect((await sideways()).over).toBeLessThanOrEqual(0);
    const bounds = await phoneCard.boundingBox();
    expect(bounds.width).toBeLessThanOrEqual(390);
    await page.setViewportSize({ width: 1280, height: 800 });

    // Remove from Home, from Published ⌄: at once, no question; the button is Publish to Home again.
    await page.goto(`${base}/collections/${workspace.name}?view=analysis&table=spending&chart=${view}`);
    await homeButton("Published").click();
    await page.getByRole("menuitem", { name: "Remove from Home", exact: true }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(homeButton("Publish to Home")).toBeVisible();
    await expect.poll(async () => chartCard(await api("node_info"), workspace.name, view)).toBeUndefined();
  } finally {
    await removeChartWorkspace(workspace);
  }
});

test("Home chart cards outlive deleted charts and report a missing table", async () => {
  const workspace = await chartWorkspace("chart-home-two");
  try {
    let analysis = await api("file_analysis", { space: workspace.name });
    const first = analysis.tables[0].views[0];
    const second = (await api("save_analysis_view", {
      space: workspace.name,
      table: "spending",
      name: "Second chart",
      config: first.config,
      publish: false,
    })).tables[0].views.find((view) => view.name === "Second chart");
    await api("publish_home_chart", { space: workspace.name, table: "spending", id: first.id });
    await api("publish_home_chart", { space: workspace.name, table: "spending", id: second.id });

    // 6a. Removing only the chart leaves its published snapshot on Home.
    await page.goto(`${base}/collections/${workspace.name}?view=analysis&table=spending&chart=${first.id}`);
    await page.getByRole("button", { name: "Actions for Default Chart" }).click();
    await page.getByRole("menuitem", { name: "Remove Chart…" }).click();
    const keepCard = page.getByRole("dialog", { name: "Remove the chart Default Chart?" });
    await expect(keepCard.getByLabel("Also remove from Home")).not.toBeChecked();
    await keepCard.getByRole("button", { name: "Remove", exact: true }).click();
    await expect.poll(async () => chartCard(await api("node_info"), workspace.name).chart.view).toBeNull();
    await page.goto(`${base}/`);
    const orphan = page.getByRole("region", { name: "Default Chart", exact: true });
    await expect(orphan).toBeVisible();
    await expect(orphan.locator("canvas")).toBeVisible();
    // Its chart deleted, the card's menu only opens it in Analysis or takes it off Home.
    await orphan.getByRole("button", { name: "Actions for Default Chart", exact: true }).click();
    await expect(page.getByRole("menu").getByRole("menuitem")).toHaveText(["Open in Analysis", "Remove from Home"]);
    await page.keyboard.press("Escape");

    // The orphaned snapshot opens as an unsaved chart and saving re-links it.
    await orphan.getByRole("link", { name: "Default Chart", exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/collections/${workspace.name}\\?.*home_card=chart`));
    await expect(page.getByText("Not Saved", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Save…", exact: true }).click();
    await page.getByRole("dialog", { name: "Save Chart" }).getByLabel("Chart name").fill("Restored chart");
    await page.getByRole("dialog", { name: "Save Chart" }).getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("button", { name: "Actions for Restored chart" })).toBeVisible();
    analysis = await api("file_analysis", { space: workspace.name });
    const restored = analysis.tables[0].views.find((view) => view.name === "Restored chart");
    await expect.poll(async () => chartCard(await api("node_info"), workspace.name).chart.view).toBe(restored.id);

    // 6b. The card menu edits, removes, or deletes; deletion takes the card too.
    await page.goto(`${base}/`);
    const secondCard = page.getByRole("region", { name: "Second chart", exact: true });
    const secondActions = secondCard.getByRole("button", { name: "Actions for Second chart", exact: true });
    await secondActions.click();
    await expect(page.getByRole("menu").getByRole("menuitem")).toHaveText(["Edit Chart", "Remove from Home", "Delete Chart…"]);
    await page.getByRole("menuitem", { name: "Edit Chart", exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/collections/${workspace.name}\\?.*chart=${second.id}`));
    await expect(page.getByRole("button", { name: "Actions for Second chart" })).toBeVisible();
    await page.getByRole("link", { name: "Back to Home", exact: true }).click();
    await expect(page).toHaveURL(`${base}/`);
    await secondActions.click();
    await page.getByRole("menuitem", { name: "Delete Chart…", exact: true }).click();
    const removeBoth = page.getByRole("dialog", { name: "Delete the chart Second chart?" });
    await expect(removeBoth).toContainText("Its card will be removed from Home too. This can't be undone.");
    await removeBoth.getByRole("button", { name: "Delete", exact: true }).click();
    await expect(secondCard).toHaveCount(0);
    await expect.poll(async () => chartCard(await api("node_info"), workspace.name, second.id)).toBeUndefined();

    // 7. Removing the source file keeps the card's place and offers removal.
    rmSync(workspace.csv);
    await api("refresh_space", { space: workspace.name });
    await page.goto(`${base}/`);
    const missing = page.getByRole("region", { name: "Default Chart", exact: true });
    await expect(missing).toContainText("This chart's table no longer exists.");
    await missing.getByRole("button", { name: "Remove from Home", exact: true }).click();
    await expect(missing).toHaveCount(0);
  } finally {
    await removeChartWorkspace(workspace);
  }
});

test("a new chart saves and adds in one step; Home tables fit their rows", async () => {
  const workspace = await chartWorkspace("chart-home-three");
  try {
    await page.goto(`${base}/collections/${workspace.name}?view=analysis&table=spending`);
    await page.getByRole("button", { name: "New Chart", exact: true }).click();
    await page.getByRole("button", { name: "Save and Publish", exact: true }).click();
    const save = page.getByRole("dialog", { name: "Save Chart" });
    await save.getByLabel("Chart name").fill("All spending");
    await save.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.locator(".screen-explorer__toasts")).toContainText("Published to Home");
    const analysis = await api("file_analysis", { space: workspace.name });
    const view = analysis.tables[0].views.find((candidate) => candidate.name === "All spending");
    expect(view).toBeTruthy();
    expect(chartCard(await api("node_info"), workspace.name, view.id)).toBeTruthy();

    // A raw table shows six rows that fit and says how many remain.
    await api("save_analysis_view", {
      space: workspace.name,
      table: "spending",
      id: view.id,
      name: view.name,
      config: JSON.stringify({ chart: "table", time: null, dimensions: [], pivots: [], metrics: [], filters: [], metricFilters: [], sort: [], limit: null }),
      publish: true,
    });
    await page.goto(`${base}/`);
    const card = page.locator("section.screen-home-chart[aria-label='All spending']");
    await expect(card.locator("tbody tr")).toHaveCount(6);
    await expect(card).toContainText("8 more rows");
    expect(await card.evaluate((element) => element.closest(".screen-slot").style.getPropertyValue("--span").trim())).toBe("6");
    await expect(card.getByRole("slider")).toHaveCount(0);
    await expect(card.getByRole("button", { name: "Full Screen" })).toHaveCount(0);

    // More than eight saved charts makes the choices searchable.
    for (let n = 1; n <= 9; n++) {
      await api("save_analysis_view", {
        space: workspace.name,
        table: "spending",
        name: `Chart ${n}`,
        config: view.config,
        publish: false,
      });
    }
    await page.getByRole("button", { name: "Arrange", exact: true }).click();
    await page.getByRole("button", { name: "Add a Card", exact: true }).click();
    const choices = page.getByRole("dialog", { name: "Add a Card" });
    await choices.getByLabel("Search charts").fill("Chart 8");
    await expect(choices.getByRole("listitem").filter({ hasText: "Chart 8" })).toHaveCount(1);
    await expect(choices.getByRole("listitem").filter({ hasText: "Chart 7" })).toHaveCount(0);
  } finally {
    await removeChartWorkspace(workspace);
  }
});

test("Home drills without saving, steps back, and resets on reload", async () => {
  const workspace = await chartWorkspace("chart-home-drill");
  /** The grain of the next chart the page asks the node for, for this workspace. */
  const nextGrain = () =>
    page
      .waitForRequest((request) => request.url().endsWith("/api/analysis_chart") && request.postDataJSON()?.space === workspace.name)
      .then((request) => request.postDataJSON().spec.time?.grain);
  try {
    const analysis = await api("file_analysis", { space: workspace.name });
    const view = analysis.tables[0].views[0];
    expect(JSON.parse(view.config).time.grain).toBe("month");
    await api("publish_home_chart", { space: workspace.name, table: "spending", id: view.id });
    let asked = nextGrain();
    await page.goto(`${base}/`);
    expect(await asked).toBe("month");
    const card = page.getByRole("region", { name: "Default Chart", exact: true });
    const canvas = card.locator("canvas");
    await expect(canvas).toBeVisible();

    // The published month; a click on it opens the same drill menu as Analysis.
    // The menu closes when the page scrolls, as Home's other cards may make
    // it do while they load: the click is made again until the menu stays.
    const zoomIn = page.getByRole("menuitem", { name: "Drill Down to 2026-01", exact: true });
    const openDrill = async () => {
      await card.scrollIntoViewIfNeeded();
      await expect(async () => {
        const box = await canvas.boundingBox();
        await canvas.click({ position: { x: Math.round(box.width / 2), y: Math.round(box.height * 0.65) } });
        await expect(zoomIn).toBeVisible({ timeout: 1_000 });
      }).toPass({ timeout: 20_000 });
    };
    await page.waitForLoadState("networkidle");
    await openDrill();
    asked = nextGrain();
    await zoomIn.click();
    expect(await asked).toBe("day");
    const path = card.getByRole("navigation", { name: "Drill path" });
    await expect(path).toContainText("2026-01");
    await expect(path.getByRole("button", { name: "All", exact: true })).toBeVisible();
    // The drill is the card's own: Home and the chart are as published.
    expect(JSON.parse(chartCard(await api("node_info"), workspace.name, view.id).chart.config).time.grain).toBe("month");
    expect(JSON.parse((await api("file_analysis", { space: workspace.name })).tables[0].views[0].config).time.grain).toBe("month");

    // The path steps back to the published month.
    asked = nextGrain();
    await path.getByRole("button", { name: "All", exact: true }).click();
    expect(await asked).toBe("month");
    await expect(path).toHaveCount(0);

    // Drilled again, a reload shows the card as published.
    await expect(canvas).toBeVisible();
    await openDrill();
    await zoomIn.click();
    await expect(path).toContainText("2026-01");
    asked = nextGrain();
    await page.reload();
    expect(await asked).toBe("month");
    await expect(card.locator("canvas")).toBeVisible();
    await expect(card.getByRole("navigation", { name: "Drill path" })).toHaveCount(0);

    // Remove from Home, from the card's menu: at once, and the chart stays.
    await card.getByRole("button", { name: "Actions for Default Chart", exact: true }).click();
    await page.getByRole("menuitem", { name: "Remove from Home", exact: true }).click();
    await expect(card).toHaveCount(0);
    expect(chartCard(await api("node_info"), workspace.name, view.id)).toBeUndefined();
    expect((await api("file_analysis", { space: workspace.name })).tables[0].views[0].id).toBe(view.id);
  } finally {
    await removeChartWorkspace(workspace);
  }
});

test("a place picked on this computer keeps new collections", async () => {
  // The folder browser lists this computer's folders; a web page can't ask
  // the system for one.
  await page.goto(`${base}/settings`);
  await page.getByRole("button", { name: "Add Storage" }).click();
  const add = page.getByRole("dialog", { name: "Add Storage" });
  await add.getByRole("button", { name: "Choose…" }).click();
  const browse = page.getByRole("dialog", { name: "Choose a Folder" });
  await expect(browse.getByText(/^Oikome keeps its files in /)).toBeVisible();
  await browse.getByRole("button", { name: "Cancel" }).click();
  await add.getByRole("button", { name: "Cancel" }).click();

  // A folder picked (here through the node, as the browser would) becomes
  // where new collections go.
  const picked = mkdtempSync(join(tmpdir(), "oikome-app-place-"));
  try {
    const added = await api("add_storage", {
      label: "Projects",
      type: "folder",
      address: picked,
      makeDefault: true,
    });
    expect(added).toMatchObject({ label: "Projects", isDefault: true, type: "folder" });
    expect(existsSync(join(picked, "Oikome"))).toBe(true);
    await page.reload();
    // It shows among the places in the sidebar, and its room can be picked there.
    const place = page.locator(".screen-place", { hasText: "Projects" });
    await expect(place).toBeVisible();
    await place.click();
    await expect(place).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator(".screen-room")).toContainText("Projects");

    await page.goto(`${base}/collections`);
    await page.getByRole("button", { name: "New Collection" }).first().click();
    await expect(page.getByLabel("Store on")).toHaveValue(added.name);
    await page.getByLabel("Name").fill("plans");
    await page.getByRole("button", { name: "Create" }).click();
    await expect(page).toHaveURL(/\/collections\/plans$/);
    await expect(page.locator(".screen-facts")).toContainText("Projects");

    // Collections by place: only what is kept on Projects; nothing shared
    // with you is kept at a place of yours.
    await page.goto(`${base}/collections`);
    const tools = page.locator(".screen-cols-tools");
    await tools.getByRole("button", { name: "All Places" }).click();
    await page.getByRole("menuitemradio", { name: "Projects" }).click();
    await expect(tools.getByRole("button", { name: "Projects" })).toBeVisible();
    await expect(page.locator(".screen-cover")).toHaveCount(1);
    await expect(page.locator(".screen-cover")).toContainText("plans");
    await expect(page.getByRole("heading", { name: "Shared With You" })).toHaveCount(0);

    // Back to this computer for what comes next.
    await page.goto(`${base}/settings`);
    await page.getByRole("button", { name: "More actions for Local" }).click();
    await page.getByRole("menuitem", { name: "Use for New Collections" }).click();
    await expect(page.locator(".oik-toasts")).toContainText("New collections go to Local.");

    // A place stays while a collection is on it, and goes once none is.
    await page.getByRole("button", { name: "More actions for Projects" }).click();
    await page.getByRole("menuitem", { name: "Remove Place" }).click();
    await expect(page.getByRole("dialog")).toContainText("Remove the collection on it first: plans.");
    await page.getByRole("dialog").getByRole("button", { name: "Done" }).click();
    await api("drop_space", { space: "plans" });
    await page.reload();
    await page.getByRole("button", { name: "More actions for Projects" }).click();
    await page.getByRole("menuitem", { name: "Remove Place" }).click();
    await page.getByRole("dialog", { name: "Remove Projects?" }).getByRole("button", { name: "Remove" }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Removed Projects.");
    await expect(page.getByRole("button", { name: "More actions for Projects" })).toHaveCount(0);
    // Local has nothing to remove: it is always there.
    await page.getByRole("button", { name: "More actions for Local" }).waitFor({ state: "detached" });
  } finally {
    rmSync(picked, { recursive: true, force: true });
  }
});

test("a bucket on RustFS keeps new collections, encrypted", async () => {
  const rustfs = await startRustfs();
  test.skip(!rustfs, "no RustFS here (brew install rustfs/tap/rustfs)");
  try {
    await createBucket(rustfs, "family");
    await page.goto(`${base}/settings`);
    await page.getByRole("button", { name: "Add Storage" }).click();
    const add = page.getByRole("dialog", { name: "Add Storage" });
    await add.getByRole("radio", { name: /^Object storage/ }).check();
    // The choices' notes mention an address and keys too: the fields by role.
    await add.getByRole("textbox", { name: "Address", exact: true }).fill(rustfs.endpoint);
    await add.getByRole("textbox", { name: "Bucket", exact: true }).fill("family");
    await add.getByRole("textbox", { name: "Access key", exact: true }).fill(rustfs.accessKey);
    await add.getByLabel("Secret key", { exact: true }).fill("not-the-secret-key");
    // Encrypted unless the owner says no, and then told who can read it.
    const encrypt = add.getByLabel("Encrypt files before they leave this computer");
    await expect(encrypt).toBeChecked();
    await encrypt.uncheck();
    await expect(add).toContainText("Without encryption, whoever runs the storage can read the files.");
    await encrypt.check();
    await add.getByRole("button", { name: "Add Storage" }).click();
    await expect(add).toContainText("Couldn't reach it. Check the address, bucket and keys, then try again.");
    await add.getByLabel("Secret key", { exact: true }).fill(rustfs.secretKey);
    await add.getByLabel("Use for New Collections").check();
    await add.getByRole("button", { name: "Add Storage" }).click();
    await expect(add).toHaveCount(0);
    const [added] = (await api("list_storages")).filter((p) => p.type === "s3");
    expect(added).toMatchObject({ label: "family", isDefault: true, encrypted: true });
    await expect(page.locator(".oik-row", { hasText: "family" }).first()).toContainText("RustFS");

    await page.goto(`${base}/collections`);
    await page.getByRole("button", { name: "New Collection" }).first().click();
    await expect(page.getByLabel("Store on")).toHaveValue(added.name);
    await page.getByLabel("Name").fill("trip");
    await page.getByRole("button", { name: "Create" }).click();
    await expect(page).toHaveURL(/\/collections\/trip$/);
    await expect(page.locator(".screen-facts")).toContainText("family");

    // Back to this computer, and the bucket's place goes once nothing is on it.
    await api("set_default_storage", { storage: null });
    await api("drop_space", { space: "trip" });
    await page.goto(`${base}/settings`);
    await page.getByRole("button", { name: "More actions for family" }).click();
    await page.getByRole("menuitem", { name: "Remove Place" }).click();
    await page.getByRole("dialog", { name: "Remove family?" }).getByRole("button", { name: "Remove" }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Removed family.");
  } finally {
    rustfs?.stop();
  }
});

test("a place picked in the sidebar opens its page: what is kept there and how it is reached", async () => {
  await page.goto(`${base}/`);
  await page.getByRole("button", { name: "Local", exact: true }).click();
  await expect(page).toHaveURL(`${base}/places/this-computer`);
  await expect(page.getByRole("heading", { level: 1, name: "Local" })).toBeVisible();
  const kept = page.getByRole("region", { name: "Kept here" });
  await expect(kept.getByRole("link", { name: "spending" })).toBeVisible();
  await expect(page.getByRole("region", { name: "How Oikome reaches it" })).toContainText("Writes in");
  await expect(page.getByRole("region", { name: "If It Breaks" })).toContainText("kept only on this computer");
  // A place that isn't there says so.
  await page.goto(`${base}/places/nowhere`);
  await expect(page.getByText("There Is No Such Place")).toBeVisible();
});

test("Google Drive is connected through the owner's own Google app, on Google's page", async ({ browser }) => {
  // The choice says how to register an app with Google, and asks for it.
  await page.goto(`${base}/settings`);
  await page.getByRole("button", { name: "Add Storage" }).click();
  const add = page.getByRole("dialog", { name: "Add Storage" });
  await expect.poll(() => add.evaluate((el) => Math.round(el.getBoundingClientRect().top))).toBe(64);
  // A cloud drive, then its provider from a scalable menu; Google Drive comes first.
  await add.getByRole("radio", { name: /^Cloud drive/ }).check();
  await expect(add.getByLabel("Cloud drive provider")).toHaveValue("Google Drive");
  // Where Google Drive for desktop is on this computer, its folder comes first.
  const signIn = add.getByRole("radio", { name: /^Sign in on the web/ });
  if (await signIn.count()) await signIn.check();
  else await expect(add).toContainText("Install Google Drive for desktop on this computer");
  // Two steps: register the app, then give it to Oikome.
  await expect(add.getByRole("heading", { name: /Register your app with Google/ })).toBeVisible();
  await expect(add.getByRole("heading", { name: /Give Oikome your app/ })).toBeVisible();
  await expect(add.getByRole("link", { name: "Enable the Google Drive API" })).toHaveAttribute(
    "href",
    "https://console.cloud.google.com/apis/library/drive.googleapis.com",
  );
  await expect(add.getByRole("link", { name: "Name and publish the app" })).toHaveAttribute(
    "href",
    "https://console.cloud.google.com/auth/branding",
  );
  await expect(add.getByRole("link", { name: "Create a Desktop app client and download its file" })).toHaveAttribute(
    "href",
    "https://console.cloud.google.com/auth/clients/create",
  );
  await expect(add).toContainText("The JSON downloaded when you created your Desktop app OAuth client.");
  await add.getByRole("button", { name: "Continue to Google" }).click();
  await expect(add).toContainText("Paste your Google app's Client ID and Client secret.");
  // The file Google lets one download fills both, read in the page only.
  const appFile = add.locator('input[type="file"]');
  await appFile.setInputFiles({
    name: "client_secret_made-up.apps.googleusercontent.com.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        installed: { client_id: "from-file.apps.googleusercontent.com", client_secret: "from-file-secret" },
      }),
    ),
  });
  await expect(add.getByLabel("Client ID")).toHaveValue("from-file.apps.googleusercontent.com");
  await expect(add.getByLabel("Client secret")).toHaveValue("from-file-secret");
  await expect(add).toContainText("client_secret_made-up.apps.googleusercontent.com.json");
  await appFile.setInputFiles({ name: "notes.json", mimeType: "application/json", buffer: Buffer.from("{}") });
  await expect(add).toContainText("That isn't a Google OAuth client JSON file.");
  await add.getByRole("button", { name: "Cancel" }).click();

  // A new data center, on its first run, with a (made-up) app of the
  // owner's given on the command line: the page asks for nothing, and
  // goes to Google's page, which is never reached here.
  const root = mkdtempSync(join(tmpdir(), "oikome-app-google-"));
  execFileSync(BIN, ["--root", root, "storage", "google-app"], {
    input: "made-up.apps.googleusercontent.com\nmade-up-secret\n",
    env: ENV,
  });
  const node = await serveWeb(root);
  const fresh = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  try {
    const signIns = [];
    await fresh.route("https://accounts.google.com/**", (route) => {
      signIns.push(route.request().url());
      return route.fulfill({ contentType: "text/html", body: "<title>Google</title>" });
    });
    const tab = await fresh.newPage();
    const link = readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim();
    const origin = new URL(link).origin;
    await tab.goto(link);
    await expect(tab.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await tab.getByRole("radio", { name: /^Cloud drive/ }).check();
    const tabSignIn = tab.getByRole("radio", { name: /^Sign in on the web/ });
    if (await tabSignIn.count()) await tabSignIn.check();
    await expect(tab.locator(".screen-place-form")).toContainText("Your Google app: made-up.apps.googleusercontent.com");
    await expect(tab.getByLabel("Client secret")).toHaveCount(0);
    await tab.getByRole("button", { name: "Continue to Google" }).click();
    await expect.poll(() => signIns.length).toBe(1);
    const params = new URL(signIns[0]).searchParams;
    // The owner's app; back to this data center on loopback; only the files
    // Oikome makes; the secret stays on the computer.
    expect(params.get("client_id")).toBe("made-up.apps.googleusercontent.com");
    expect(params.get("redirect_uri")).toBe(`${origin}/oauth/google/callback`);
    expect(params.get("scope")).toBe("https://www.googleapis.com/auth/drive.file");
    expect(params.get("code_challenge_method")).toBe("S256");
    expect(signIns[0]).not.toContain("made-up-secret");

    // The owner says no on Google's page: back to the first step, told so.
    await tab.goto(`${origin}/oauth/google/callback?state=${params.get("state")}&error=access_denied`);
    await expect(tab).toHaveURL(`${origin}/onboarding`);
    await expect(tab.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await expect(tab.locator("main")).toContainText(
      "Google Drive wasn't connected: access wasn't given on Google's page.",
    );
    // The same way back again finds nothing to finish.
    await tab.goto(`${origin}/oauth/google/callback?state=${params.get("state")}&code=x`);
    await expect(tab).toHaveURL(`${origin}/settings`);
    await expect(tab.locator("main")).toContainText("Couldn't connect Google Drive. Try again.");
  } finally {
    await fresh.close();
    node.kill();
    rmSync(root, { recursive: true, force: true });
  }
});

test("iCloud Drive and OneDrive stay visible before desktop sync is set up", async ({ browser }) => {
  const root = mkdtempSync(join(tmpdir(), "oikome-app-sync-drives-"));
  const node = await serveWeb(root, { ...ENV, HOME: root });
  const fresh = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  try {
    const tab = await fresh.newPage();
    await tab.goto(readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim());
    await expect(tab.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await tab.getByRole("radio", { name: /^Cloud drive/ }).check();
    const form = tab.locator(".screen-place-form");
    const next = tab.getByRole("button", { name: "Continue", exact: true });

    const provider = tab.getByLabel("Cloud drive provider");
    await provider.selectOption("iCloud Drive");
    await expect(form).toContainText("Turn on iCloud Drive in your Apple Account settings");
    await expect(next).toBeDisabled();

    await provider.selectOption("OneDrive");
    await expect(form).toContainText("Install OneDrive and sign in");
    await expect(next).toBeDisabled();

    await provider.selectOption("iCloud Drive");
    mkdirSync(join(root, "Library", "Mobile Documents", "com~apple~CloudDocs"), { recursive: true });
    await tab.getByRole("button", { name: "Check again" }).click();
    await expect(next).toBeEnabled();
    await expect(form).toContainText("Oikome keeps its files in");
  } finally {
    await fresh.close();
    node.kill();
    rmSync(root, { recursive: true, force: true });
  }
});

test("Dropbox uses a copied authorization code with PKCE and offline access", async ({ browser }) => {
  const root = mkdtempSync(join(tmpdir(), "oikome-app-dropbox-"));
  execFileSync(BIN, ["--root", root, "storage", "dropbox-app"], {
    input: "made-up-dropbox-app\n",
    env: ENV,
  });
  const node = await serveWeb(root);
  const fresh = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  try {
    const signIns = [];
    await fresh.route("https://www.dropbox.com/**", (route) => {
      signIns.push(route.request().url());
      return route.fulfill({ contentType: "text/html", body: "<title>Dropbox</title>" });
    });
    const tab = await fresh.newPage();
    const link = readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim();
    await tab.goto(link);
    await expect(tab.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await tab.getByRole("radio", { name: /^Cloud drive/ }).check();
    await tab.getByLabel("Cloud drive provider").selectOption("Dropbox");
    const signIn = tab.getByRole("radio", { name: /^Sign in on the web/ });
    if (await signIn.count()) await signIn.check();
    await expect(tab.locator(".screen-place-form")).toContainText("Your Dropbox app: made-up-dropbox-app");
    await expect(tab.getByLabel("App secret", { exact: true })).toHaveCount(0);
    await tab.getByRole("button", { name: "Use another app" }).click();
    // No redirect registration: create the app, tick its permissions, then
    // give Oikome its App key. The Permissions tab links to this app directly.
    const form = tab.locator(".screen-place-form");
    await expect(tab.getByRole("heading", { name: "Register your app with Dropbox" })).toBeVisible();
    await expect(tab.getByRole("heading", { name: "Give Oikome your app" })).toBeVisible();
    await expect(tab.getByRole("link", { name: "Create an app" })).toHaveAttribute(
      "href",
      "https://www.dropbox.com/developers/apps/create",
    );
    await expect(form).toContainText("App folder, or Full Dropbox to view your other files too");
    await expect(form).not.toContainText("redirect URI");
    await expect(form).toContainText("On its Permissions tab, tick these, then Save changes at the top right:");
    const listedScopes = await form.locator(".screen-steps__values li").allTextContents();
    await expect(form.locator("details")).toHaveCount(0);
    await expect(form.getByRole("link", { name: /On its Permissions tab/ })).toHaveCount(0);
    await expect(form).not.toContainText("Your other files are viewed read only");
    const readAll = tab.getByRole("checkbox", { name: /Also view your other Dropbox files/ });
    await readAll.check();
    await expect(form).toContainText("Your other files are viewed read only and stay in Dropbox.");
    await readAll.uncheck();
    await tab.getByLabel("App key", { exact: true }).fill("made-up-dropbox-app");
    await expect(form.getByRole("link", { name: /On its Permissions tab/ })).toHaveAttribute(
      "href",
      "https://www.dropbox.com/developers/console/apps/made-up-dropbox-app/permissions",
    );
    await expect(tab.getByLabel("Client ID", { exact: true })).toHaveCount(0);
    await expect(tab.getByLabel("Client secret", { exact: true })).toHaveCount(0);

    const dropboxPage = fresh.waitForEvent("page");
    await tab.getByRole("button", { name: "Continue to Dropbox" }).click();
    await dropboxPage;
    await expect.poll(() => signIns.length).toBe(1);
    const params = new URL(signIns[0]).searchParams;
    expect(params.get("client_id")).toBe("made-up-dropbox-app");
    expect(params.has("redirect_uri")).toBe(false);
    expect(params.has("state")).toBe(false);
    expect(params.get("token_access_type")).toBe("offline");
    expect(params.get("code_challenge_method")).toBe("S256");
    expect(params.get("scope")).toBe(
      "account_info.read files.content.read files.content.write files.metadata.read files.metadata.write",
    );
    expect([...listedScopes, "account_info.read", "files.metadata.read"].sort()).toEqual(
      params.get("scope").split(" ").sort(),
    );

    // Oikome keeps its place and asks for the code shown on Dropbox's page.
    await expect(tab.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await expect(tab.getByRole("textbox", { name: "Authorization code", exact: true })).toBeFocused();
    await expect(tab.getByRole("link", { name: "Open Dropbox again" })).toHaveAttribute("href", signIns[0]);
    await tab.getByRole("button", { name: "Connect Dropbox" }).click();
    await expect(tab.locator("main")).toContainText("Paste the authorization code shown on Dropbox's page.");
  } finally {
    await fresh.close();
    node.kill();
    rmSync(root, { recursive: true, force: true });
  }
});

test("a contact adds the invite in their own Oikome, reads it, and leaves it once the share stops", async ({
  browser,
}) => {
  // Bob's data center, with a web app of its own.
  contactServer = await serveWeb(contact);
  const did = oikome(contact, "identity").trim();
  await page.getByRole("link", { name: "Sharing" }).click();
  // With no contact yet, New Share offers to add one and opens the form.
  await page.getByRole("button", { name: "New Share" }).click();
  const needContact = page.getByRole("dialog", { name: "New Share" });
  await needContact.getByRole("button", { name: "Add Contact" }).click();
  await expect(needContact).toHaveCount(0);
  await expect(page.getByLabel("Name")).toBeFocused();
  await page.getByLabel("Name").fill("Bob");
  await page.getByLabel("Their ID").fill(did);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByText("Nothing shared").first()).toBeVisible();

  // New Share opens the share dialog, with the collection to choose.
  await page.getByRole("button", { name: "New Share" }).click();
  const newShare = page.getByRole("dialog", { name: "New Share" });
  await expect(newShare).toBeVisible();
  await newShare.getByLabel("Collection").selectOption("notes");
  await page.getByRole("button", { name: "Share notes with Bob" }).click();
  // First, whether Bob may reach it from outside this network: asked, this once.
  const asked = page.getByRole("dialog", { name: "Let people reach this computer from outside your network?" });
  await expect(asked).toContainText(
    "To share notes with Bob wherever they are, Oikome needs to open a port on your router.",
  );
  await expect(asked).toContainText("Oikome's own pages and your MCP clients stay on this computer only.");
  await expect(asked).toContainText(
    "The port stays open while you share notes with Bob, and closes when nothing needs it.",
  );
  await asked.getByRole("button", { name: "Deny" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Bob can reach notes only on your network.");
  await expect(page.getByRole("heading", { name: "Send Bob This Invite Code" })).toBeVisible();
  const invite = (await page.locator(".oik-inset-well .oik-copy__value").textContent()).trim();
  expect(invite).toMatch(/^oik1-/);
  await page.getByRole("button", { name: "Done" }).click();
  const shareRow = page.locator(".screen-table-in-card tr", { hasText: "Bob" });
  await expect(shareRow).toContainText("notes");
  await expect(shareRow).toContainText("View live");
  await expect(shareRow).toContainText("Bob can reach this only on your network.");

  // Bob, past his own first run, adds the invite on Sharing.
  contactContext = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  bob = await contactContext.newPage();
  bob.on("pageerror", (e) => console.error(`[contact page] ${e.message}`));
  const contactLink = readFileSync(join(contact, ".oikome", "web", "login"), "utf8").trim();
  bobBase = new URL(contactLink).origin;
  await bob.goto(contactLink);
  await expect(bob.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
  await bob.evaluate(async () => {
    const call = (op, body) =>
      fetch(`/api/${op}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    await call("rename_node", { name: "Bob's" });
    await call("confirm_recovery_key", {});
  });
  await bob.goto(`${bobBase}/sharing`);
  // One Add Contact: by their ID or by an invite they sent, with your own ID to give.
  await bob.getByRole("button", { name: "Add Contact" }).click();
  const adding = bob.getByRole("dialog", { name: "Add Contact" });
  await expect(adding).toContainText("Your ID");
  await adding.getByRole("radio", { name: /^From an invite/ }).check();
  // Half a code says so, in words.
  await adding.getByLabel("Invite code").fill(invite.slice(0, 50));
  await adding.getByRole("button", { name: "Add Invite" }).click();
  await expect(adding).toContainText("That isn't a whole invite code");
  // Pasted from a message that wrapped it.
  await adding.getByLabel("Invite code").fill(`${invite.slice(0, 64)}\n${invite.slice(64)}`);
  await adding.getByRole("button", { name: "Add Invite" }).click();
  await expect(adding).toHaveCount(0);
  const notice = bob.getByRole("region", { name: "Home invited you to \u201cnotes\u201d" });
  await expect(notice).toContainText(/View live · until \w{3} \d+, \d{4}/);
  await notice.getByRole("button", { name: "Accept: notes" }).click();
  await expect(bob.locator(".oik-toasts")).toContainText("notes is in Shared With You.");
  await expect(notice).toHaveCount(0);
  // Home is one of Bob's contacts now, who shares notes with him.
  await expect(bob.getByText("Shares notes with you")).toBeVisible();

  // Under Shared With You, from Home; it reads from Home's data center.
  await bob.getByRole("link", { name: "Collections" }).first().click();
  const shared = bob.getByRole("region", { name: "Shared With You" });
  await expect(shared).toContainText("From Home · View live");
  await shared.getByRole("link", { name: /^notes/ }).click();
  await expect(bob.getByText("Shared with you · from Home")).toBeVisible();
  const rows = bob.getByRole("table", { name: "memos" });
  await expect(rows.getByRole("cell", { name: "buy milk" })).toBeVisible();
  await expect(rows.getByRole("cell", { name: "call mum" })).toBeVisible();

  // More than one Activity page, every one a real read of Home by Bob.
  await bob.evaluate(async () => {
    for (let i = 0; i < 55; i++) {
      const response = await fetch("/api/run_sql", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ sql: "SELECT * FROM notes.memos LIMIT 1" }),
      });
      if (!response.ok) throw new Error(`read ${i + 1} failed`);
      await response.arrayBuffer();
    }
  });

  // Home stops sharing: Bob can't read it any more, and leaves it.
  await page.getByRole("button", { name: "Stop Sharing: notes, Bob" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Stopped sharing notes with Bob.");
  await expect(shareRow).toContainText("Ended");
  await bob.reload();
  await expect(bob.getByText(/can't be read right now/).first()).toBeVisible();
  await bob.getByRole("button", { name: "Leave" }).click();
  await bob.getByRole("dialog", { name: "Leave notes?" }).getByRole("button", { name: "Leave" }).click();
  await expect(bob.locator(".oik-toasts")).toContainText("Left notes.");
  await expect(bob).toHaveURL(`${bobBase}/collections`);
  await expect(bob.getByRole("region", { name: "Shared With You" })).toHaveCount(0);
});

test("Activity shows the contact's reads and the refusal", async () => {
  await page.getByRole("link", { name: "Activity" }).click();
  await expect(async () => {
    await page.reload();
    const bob = page.locator("tbody tr", { hasText: "Bob" });
    await expect(bob.filter({ hasText: "read notes" }).first()).toBeVisible({ timeout: 1000 });
    await expect(bob.filter({ hasText: "was turned away from notes" }).first()).toBeVisible({
      timeout: 1000,
    });
  }).toPass({ timeout: 20_000 });

  // The first run is there too, as the owner's own steps on this computer.
  const mine = page.locator("tbody tr", { hasText: "You" });
  await expect(async () => {
    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
    await expect(mine.filter({ hasText: "set up this data center" })).toContainText("This computer", {
      timeout: 1000,
    });
  }).toPass({ timeout: 20_000 });
  // In the owner's words, not a stranger's.
  await expect(page.getByRole("button", { name: "set up this data center", exact: true })).toBeVisible();
  await expect(mine.filter({ hasText: "saved the recovery key" })).toHaveCount(1);
  await expect(mine.filter({ hasText: "added the examples" })).toContainText("photo-library");
  // The prototype's filter: only one's own steps.
  await page.getByRole("radio", { name: "You" }).click();
  await expect(page.locator("tbody tr", { hasText: "Bob" })).toHaveCount(0);
  // A line opens what it means, and where to act on it.
  await page.getByRole("button", { name: /added the examples/ }).click();
  const line = page.getByRole("dialog", { name: /^You · / });
  await expect(line).toContainText("plain files in your folder");
  await line.getByRole("button", { name: "Open Collections" }).click();
  await expect(page).toHaveURL(`${base}/collections`);
});

test("a share reaches a contact's Oikome directly: sent, counted on Sharing and told in passing", async ({
  browser,
}) => {
  // Ben's data center, then Ann's, which connects to it on this computer as
  // on one network, so each knows where the other is served (#37).
  const benRoot = mkdtempSync(join(tmpdir(), "oikome-invite-ben-"));
  const annRoot = mkdtempSync(join(tmpdir(), "oikome-invite-ann-"));
  const nodes = [await serveWeb(benRoot)];
  const contexts = [];
  const call = (tab, op, body = {}) =>
    tab.evaluate(
      async ([op, body]) => {
        const res = await fetch(`/api/${op}`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(body),
        });
        return res.json();
      },
      [op, body],
    );
  const open = async (root, name) => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    contexts.push(context);
    const tab = await context.newPage();
    tab.on("pageerror", (e) => console.error(`[${name} page] ${e.message}`));
    const link = readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim();
    await tab.goto(link);
    await expect(tab.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await call(tab, "rename_node", { name });
    await call(tab, "confirm_recovery_key");
    return { tab, origin: new URL(link).origin };
  };
  try {
    const p2p = join(benRoot, ".oikome", "p2p.json");
    await expect.poll(() => existsSync(p2p)).toBe(true);
    const { port } = JSON.parse(readFileSync(p2p, "utf8"));
    nodes.push(await serveWeb(annRoot, ENV, ["--dial", `/ip4/127.0.0.1/tcp/${port}`]));
    const ann = await open(annRoot, "Ann");
    const ben = await open(benRoot, "Ben");
    // Each has the other as a contact; Ann has trips to share.
    await call(ann.tab, "add_contact", { did: oikome(benRoot, "identity").trim(), name: "Ben" });
    await call(ben.tab, "add_contact", { did: oikome(annRoot, "identity").trim(), name: "Ann" });
    await call(ann.tab, "create_space", { name: "trips" });
    const made = await call(ann.tab, "run_sql", {
      sql: "CREATE TABLE trips.places (name VARCHAR); INSERT INTO trips.places VALUES ('Kashgar'), ('Ili')",
    });
    expect(made.code).toBeUndefined();
    // Ben is on Collections, nothing waiting yet.
    await ben.tab.goto(`${ben.origin}/collections`);
    await expect(ben.tab.getByRole("link", { name: /invites? waiting/ })).toHaveCount(0);

    // Ann shares trips: it is sent, with no code to pass on.
    await ann.tab.goto(`${ann.origin}/sharing`);
    await ann.tab.getByRole("button", { name: "New Share" }).click();
    await ann.tab.getByRole("dialog", { name: "New Share" }).getByLabel("Collection").selectOption("trips");
    await ann.tab.getByRole("button", { name: "Share trips with Ben" }).click();
    await ann.tab
      .getByRole("dialog", { name: "Let people reach this computer from outside your network?" })
      .getByRole("button", { name: "Deny" })
      .click();
    const sent = ann.tab.getByRole("dialog", { name: "Sent to Ben" });
    await expect(sent).toContainText("The invite is waiting in Ben's Oikome.");
    await expect(sent.locator(".oik-copy__value")).toHaveCount(0);
    await sent.getByRole("button", { name: "Done" }).click();
    const share = ann.tab.locator(".screen-table-in-card tr", { hasText: "Ben" });
    await expect(share).toContainText("trips");
    await expect(share).toContainText("Hasn't accepted yet");

    // Ben's page looks again (as when he comes back to it): a passing notice
    // with a way to it, and Sharing counts it; nothing asks for an answer.
    await ben.tab.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    const toasts = ben.tab.locator(".oik-toasts");
    await expect(toasts).toContainText("Ann invited you to “trips”");
    await expect(ben.tab.getByRole("link", { name: /^Sharing\s+1 invite waiting$/ })).toBeVisible();
    await expect(ben.tab.getByRole("dialog")).toHaveCount(0);
    await toasts.getByRole("button", { name: "View" }).click();
    await expect(ben.tab).toHaveURL(`${ben.origin}/sharing`);
    const notice = ben.tab.getByRole("region", { name: "Ann invited you to “trips”" });
    await notice.getByRole("button", { name: "Accept: trips" }).click();
    await expect(toasts).toContainText("trips is in Shared With You.");
    await expect(ben.tab.getByRole("link", { name: /invites? waiting/ })).toHaveCount(0);

    // Ben reads it: Ann's side stops waiting.
    const read = await ben.tab.evaluate(async () => {
      const res = await fetch("/api/run_sql", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ sql: "SELECT * FROM trips.places" }),
      });
      await res.arrayBuffer();
      return res.ok;
    });
    expect(read).toBe(true);
    await expect(async () => {
      await ann.tab.reload();
      await expect(share).toContainText("trips", { timeout: 1000 });
      await expect(share).not.toContainText("Hasn't accepted yet", { timeout: 1000 });
    }).toPass({ timeout: 20_000 });

    // Ben's Activity says who handed him the invite.
    await ben.tab.getByRole("link", { name: "Activity" }).click();
    await expect(async () => {
      await ben.tab.reload();
      await expect(
        ben.tab.locator("tbody tr", { hasText: "Ann" }).filter({ hasText: "sent you an invite" }).first(),
      ).toBeVisible({ timeout: 1000 });
    }).toPass({ timeout: 20_000 });

    // Two more: Sharing shows the newest, the other stacked behind it, and
    // over them how many, with a way to them all.
    const benDid = oikome(benRoot, "identity").trim();
    for (const space of ["notes", "photos"]) {
      await call(ann.tab, "create_space", { name: space });
      const shared = await call(ann.tab, "share_space", { space, did: benDid });
      expect(shared.delivered).toBe(true);
    }
    await ben.tab.goto(`${ben.origin}/sharing`);
    await expect(ben.tab.getByRole("region", { name: "Ann invited you to “photos”" })).toBeVisible();
    await expect(ben.tab.getByRole("region", { name: "Ann invited you to “notes”" })).toHaveCount(0);
    await expect(ben.tab.locator(".screen-invite-stack__edge")).toHaveCount(1);
    const stacked = ben.tab.getByRole("region", { name: "Invites" });
    await expect(stacked.locator(".screen-group-count")).toHaveText("2");
    await stacked.getByRole("link", { name: "See all 2 invites" }).click();
    await expect(ben.tab).toHaveURL(`${ben.origin}/sharing/invites`);
    await expect(ben.tab.getByRole("heading", { name: "Invites", level: 1 })).toBeVisible();
    await expect(ben.tab.getByText("2 waiting · newest first")).toBeVisible();
    const all = ben.tab.getByRole("list", { name: "Invites" }).getByRole("listitem");
    await expect(all).toHaveCount(2);
    await expect(all.first()).toContainText("Ann invited you to “photos”");
    await ben.tab.getByRole("button", { name: "Decline: notes" }).click();
    await expect(toasts).toContainText("Declined the invite from Ann.");
    await expect(all).toHaveCount(1);
    await expect(ben.tab.getByText("1 waiting · newest first")).toBeVisible();
    await expect(ben.tab.getByRole("link", { name: /^Sharing\s+1 invite waiting$/ })).toBeVisible();
  } finally {
    for (const context of contexts) await context.close();
    for (const node of nodes) node.kill();
    rmSync(annRoot, { recursive: true, force: true });
    rmSync(benRoot, { recursive: true, force: true });
  }
});

test("Activity loads more while scrolling and Home uses the node's read count", async () => {
  await expect.poll(async () => (await api("list_access", { limit: 100 })).length).toBeGreaterThan(50);
  await page.goto(`${base}/activity`);
  const rows = page.locator("tbody tr");
  await expect(rows).toHaveCount(50);
  await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
  await expect.poll(async () => rows.count()).toBeGreaterThan(50);

  const expected = await api("count_reads_by_others", { days: 7 });
  await page.goto(`${base}/`);
  const figure = page.locator(".screen-figure", { hasText: "Reads by others · 7 days" });
  await expect(figure.locator(".screen-figure__value")).toHaveText(expected.count.toLocaleString("en-US"));
});

test("Home lends this computer to Bob, who adds it and sees when lending is paused", async () => {
  await page.goto(`${base}/sharing`);
  await expect(page.getByText("Not lent to anyone")).toBeVisible();
  await page.getByRole("button", { name: "Change" }).click();
  const lend = page.getByRole("dialog", { name: "Lend This Computer" });
  await lend.getByRole("checkbox", { name: /Bob/ }).check();
  await lend.getByRole("radio", { name: "2 tasks" }).click();
  await lend.getByRole("button", { name: "Save" }).click();
  // Allowed this once; the router of a test run is never asked, so it says it didn't open.
  const asked = page.getByRole("dialog", { name: "Let people reach this computer from outside your network?" });
  await expect(asked).toContainText(
    "The port stays open while you lend this computer to Bob, and closes when nothing needs it.",
  );
  await asked.getByRole("button", { name: "Allow" }).click();
  await expect(page.locator(".oik-toasts")).toContainText(
    "Your router didn't open the port. Turn on UPnP in its settings, then try again.",
  );
  await expect(page.getByRole("heading", { name: "Send Bob This Invite Code" })).toBeVisible();
  const code = (await page.locator(".oik-inset-well .oik-copy__value").textContent()).trim();
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByText("To Bob · 2 tasks at a time · 30 an hour")).toBeVisible();
  const lending = page.getByRole("switch", { name: "Lend this computer" });
  await expect(lending).toHaveAttribute("aria-checked", "true");

  // Bob adds it in his Oikome: Home's computer is there for him.
  await bob.goto(`${bobBase}/sharing`);
  await bob.getByRole("button", { name: "Add Contact" }).click();
  await bob.getByRole("dialog", { name: "Add Contact" }).getByRole("radio", { name: /^From an invite/ }).check();
  await bob.getByRole("dialog", { name: "Add Contact" }).getByLabel("Invite code").fill(code);
  await bob.getByRole("button", { name: "Add Invite" }).click();
  const notice = bob.getByRole("region", { name: "Home lends you their computer" });
  await expect(notice).toContainText("2 tasks at a time · 30 an hour");
  await notice.getByRole("button", { name: "Accept: Home's computer" }).click();
  await expect(bob.locator(".oik-toasts")).toContainText("You can use Home's computer.");
  const homes = bob.locator(".oik-row", { hasText: "Home's computer" });
  await expect(homes).toContainText("Available");

  // Paused at Home, without new codes: Bob sees it doesn't lend now.
  await lending.click();
  await expect(page.locator(".oik-toasts")).toContainText("Stopped lending this computer.");
  await expect(page.getByText(/^Paused · To Bob/)).toBeVisible();
  await bob.reload();
  await expect(homes).toContainText("Not lending now");

  // Home's Activity says what Bob asked, in words.
  await page.getByRole("link", { name: "Activity" }).click();
  await expect(async () => {
    await page.reload();
    const rows = page.locator("tbody tr", { hasText: "Bob" });
    await expect(rows.filter({ hasText: "checked whether this computer lends to them" }).first()).toBeVisible({
      timeout: 1000,
    });
    await expect(rows.filter({ hasText: "was turned away from this computer" }).first()).toBeVisible({
      timeout: 1000,
    });
  }).toPass({ timeout: 20_000 });
});

test("Bob lends Home his computer: big summaries of what he may see go there, the rest stay home", async () => {
  // Bob lends his computer to Home.
  await bob.goto(`${bobBase}/sharing`);
  await bob.getByRole("button", { name: "Change" }).click();
  const lend = bob.getByRole("dialog", { name: "Lend This Computer" });
  await lend.getByRole("checkbox", { name: /Home/ }).check();
  await lend.getByRole("button", { name: "Save" }).click();
  await bob
    .getByRole("dialog", { name: "Let people reach this computer from outside your network?" })
    .getByRole("button", { name: "Deny" })
    .click();
  await expect(bob.getByRole("heading", { name: /This Invite Code$/ })).toBeVisible();
  const code = (await bob.locator(".oik-inset-well .oik-copy__value").textContent()).trim();
  await bob.getByRole("button", { name: "Done" }).click();
  const lendingAtBob = bob.getByRole("switch", { name: "Lend this computer" });
  await expect(lendingAtBob).toHaveAttribute("aria-checked", "true");

  // Home adds it.
  await page.goto(`${base}/sharing`);
  await page.getByRole("button", { name: "Add Contact" }).click();
  await page.getByRole("dialog", { name: "Add Contact" }).getByRole("radio", { name: /^From an invite/ }).check();
  await page.getByRole("dialog", { name: "Add Contact" }).getByLabel("Invite code").fill(code);
  await page.getByRole("button", { name: "Add Invite" }).click();
  const notice = page.getByRole("region", { name: /lends you their computer$/ });
  await notice.getByRole("button", { name: /^Accept: / }).click();
  const bobs = page.locator(".oik-row", { hasText: "Bob's computer" });
  await expect(bobs).toContainText("Available");

  // A big collection: 100,000 rows over ten days, a euro each.
  const days = Array.from({ length: 10 }, (_, i) => `('2025-01-${String(i + 1).padStart(2, "0")}')`).join(", ");
  const digits = "(VALUES (0), (1), (2), (3), (4), (5), (6), (7), (8), (9))";
  await api("create_space", { name: "ledger" });
  const made = await api("run_sql", {
    sql:
      "CREATE TABLE ledger.ledger (what VARCHAR, day VARCHAR, category VARCHAR, euros DOUBLE); " +
      `INSERT INTO ledger.ledger SELECT 'coffee', a.d, 'food', 1.0 FROM (VALUES ${days}) a(d), ` +
      `${digits} b(x), ${digits} c(x), ${digits} d(x), ${digits} e(x)`,
  });
  expect(made.code).toBeUndefined();
  const { homeCards } = await api("node_info");
  await api("set_home_cards", { cards: [...homeCards, { id: "totals:ledger", width: 7 }] });

  // Turned on, from its details: nothing is shared with Bob yet.
  await bobs.getByRole("button", { name: "Details" }).click();
  const details = page.getByRole("dialog", { name: "Bob's computer" });
  await expect(details).toContainText("Share a collection with Bob to work out its summaries there.");
  await expect(details).toContainText("Big jobs stay on your own devices.");
  await details.getByRole("switch", { name: "Use Bob's computer" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Big summaries now go to Bob's computer.");
  await details.getByRole("button", { name: "Done" }).click();
  await expect(bobs).toContainText("In use");

  const card = page.getByRole("region", { name: "ledger · last 14 days" });
  const totals = page.waitForResponse((response) => response.url().endsWith("/api/daily_totals") && response.ok());
  await page.goto(base);
  await totals;
  await expect(card).toContainText("Worked out here: it isn't shared with Bob");
  await expect(card).toContainText("100,000 in all");

  // Shared with Bob, who may see all of it: worked out on his computer, to the same totals.
  const bobDid = oikome(contact, "identity").trim();
  const shared = await api("share_space", { space: "ledger", did: bobDid });
  expect(shared.id).toBeTruthy();
  await page.reload();
  await expect(card).toContainText("Worked out on Bob's computer");
  await expect(card).toContainText("100,000 in all · 10 days with any");

  // Bob's Activity says Home ran a task, through lending; Home's says what went where.
  await bob.goto(`${bobBase}/activity`);
  await expect(async () => {
    await bob.reload();
    const line = bob.locator("tbody tr", { hasText: "ran a task on this computer" }).first();
    await expect(line).toBeVisible({ timeout: 1000 });
    await expect(line).toContainText("Lending");
  }).toPass({ timeout: 20_000 });
  await page.goto(`${base}/activity`);
  await expect(async () => {
    await page.reload();
    await expect(page.getByText("worked out ledger's daily totals on Bob's computer").first()).toBeVisible({
      timeout: 1000,
    });
  }).toPass({ timeout: 20_000 });
  await page.goto(`${base}/sharing`);
  await bobs.getByRole("button", { name: "Details" }).click();
  await expect(details).toContainText("1 task");
  await expect(details).toContainText("ledger by day");
  await expect(details).toContainText("Summaries of ledger can go there.");
  await details.getByRole("button", { name: "Done" }).click();

  // Bob stops lending: the next summary (the collection grew) stays home.
  await bob.goto(`${bobBase}/sharing`);
  await lendingAtBob.click();
  await expect(lendingAtBob).toHaveAttribute("aria-checked", "false");
  await api("run_sql", { sql: "INSERT INTO ledger.ledger VALUES ('tea', '2025-01-10', 'food', 2.0)" });
  await page.goto(base);
  await expect(card).toContainText("Worked out here: Bob's computer isn't lending now");
  await expect(card).toContainText("100,002 in all");

  // The share stopped: it stays home, and says why.
  await api("revoke_share", { id: shared.id });
  await page.reload();
  await expect(card).toContainText("Worked out here: it isn't shared with Bob");

  // Back as it was for what follows (a plugin picks the one collection that fits it).
  await api("set_home_cards", { cards: homeCards });
  await api("drop_space", { space: "ledger" });
});

test("the persistent Network entry shows the real listen address and opens Network settings", async () => {
  await page.goto(base);
  const current = await api("network");
  expect(current.available).toBe(true);
  expect(current.reachable).toBe("local_only");
  expect(current.address).toMatch(/^\/ip4\/127\.0\.0\.1\/tcp\/[1-9]\d*/);

  const entry = page.getByRole("button", { name: "Network: Only on your network", exact: true });
  await expect(entry.locator(".screen-network__dot--idle")).toBeVisible();
  await entry.click();
  const panel = page.getByRole("dialog", { name: "Network", exact: true });
  await expect(panel).toBeVisible();
  await expect(panel).toContainText("Only on your network");
  await expect(panel).toContainText("Nothing now");
  await expect(panel).toContainText(current.address);
  await panel.getByRole("button", { name: "Open Network Settings" }).click();
  await expect(page).toHaveURL(`${base}/settings?section=network`);
  await expect(page.locator("#settings-network")).toBeInViewport();
  await expect(page.getByRole("region", { name: "Network" })).toContainText("Only on your network");
  // The Embedding Models group appears once its list has loaded.
  await expect(page.locator(".oik-group__title", { hasText: "Embedding Models" })).toBeVisible();
  const settingsOrder = await page.locator(".screen-dash--split > div").evaluateAll((columns) =>
    columns.map((column) =>
      Array.from(column.children).map((child) => child.querySelector(".oik-group__title")?.textContent ?? child.id),
    ),
  );
  expect(settingsOrder).toEqual([
    ["Storage", "Network", "Embedding Models"],
    ["Appearance", "RAW XMP sidecars", "Data Center Details", "Recovery Key", "Backup"],
  ]);
  const fullDid = (await api("node_info")).did;
  const details = page.getByRole("region", { name: "Data Center Details" });
  await expect(details).toContainText(fullDid);
  await details.getByRole("button", { name: "Copy Your ID" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(fullDid);

  await page.goto(base);
  await page.setViewportSize({ width: 390, height: 844 });
  await entry.click();
  await expect(panel).toBeVisible();
  await expect(panel).toContainText(current.address);
  const bounds = await panel.boundingBox();
  expect(bounds.x).toBeGreaterThanOrEqual(0);
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(390);
  expect(bounds.y).toBeGreaterThanOrEqual(0);
  expect(bounds.y + bounds.height).toBeLessThanOrEqual(844);
  expect((await sideways()).over).toBe(0);
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
  await expect(entry).toBeFocused();
  await page.setViewportSize({ width: 1280, height: 800 });
});

test("Settings › Network says what the port is open for, and Don't ask again stops the question", async () => {
  // Lending was paused and the notes share stopped: what was allowed for them ended with them.
  await page.goto(`${base}/settings`);
  const network = page.getByRole("region", { name: "Network" });
  await expect(network).toContainText("Reachable from outside");
  await expect(network).toContainText("Only on your network");
  await expect(network).toContainText("Nothing now");
  await expect(network.getByLabel("When Oikome needs to be reached from outside")).toHaveValue("ask");

  // Shared again, allowed with Don't ask again: the answer becomes the rule.
  await page.goto(`${base}/sharing`);
  await page.getByRole("button", { name: "New Share" }).click();
  await page.getByRole("dialog", { name: "New Share" }).getByLabel("Collection").selectOption("spending");
  await page.getByRole("button", { name: "Share spending with Bob" }).click();
  const asked = page.getByRole("dialog", { name: "Let people reach this computer from outside your network?" });
  await asked.getByRole("checkbox", { name: "Don't ask again" }).check();
  await asked.getByRole("button", { name: "Allow" }).click();
  await expect(page.getByRole("heading", { name: "Send Bob This Invite Code" })).toBeVisible();
  await page.getByRole("button", { name: "Done" }).click();
  const spending = page.locator(".screen-table-in-card tr", { hasText: "spending" });
  await expect(spending).not.toContainText("only on your network");

  // Not asked any more.
  await page.getByRole("button", { name: "New Share" }).click();
  await page.getByRole("dialog", { name: "New Share" }).getByLabel("Collection").selectOption("notes");
  await page.getByRole("button", { name: "Share notes with Bob" }).click();
  await expect(page.getByRole("heading", { name: "Send Bob This Invite Code" })).toBeVisible();
  await expect(asked).toHaveCount(0);
  await page.getByRole("button", { name: "Done" }).click();

  // Settings says what it is open for, why it isn't reached, and changes it back.
  await page.goto(`${base}/settings`);
  await expect(network).toContainText("Your router didn't allow it");
  await expect(network).toContainText("Turn on UPnP in your router's settings");
  await expect(network).toContainText("sharing spending with Bob");
  await expect(network).toContainText("sharing notes with Bob");
  await page.getByRole("button", { name: /^Network:/ }).click();
  const networkPanel = page.getByRole("dialog", { name: "Network", exact: true });
  await expect(networkPanel).toContainText("Your router didn't allow it");
  await expect(networkPanel).toContainText("sharing spending with Bob");
  await expect(networkPanel).toContainText("sharing notes with Bob");
  await expect(
    page.getByRole("button", { name: "Network: Your router didn't allow it", exact: true }).locator(".screen-network__dot--bad"),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  const policy = network.getByLabel("When Oikome needs to be reached from outside");
  await expect(policy).toHaveValue("always");
  await policy.selectOption("ask");
  await expect(page.locator(".oik-toasts")).toContainText("Saved.");
  await expect(network).toContainText("Nothing now");
  const help = network.getByRole("switch", { name: "Help my contacts reach each other" });
  await expect(help).toHaveAttribute("aria-checked", "true");
  await help.click();
  await expect(help).toHaveAttribute("aria-checked", "false");
  await help.click();
  await expect(help).toHaveAttribute("aria-checked", "true");

  // The shares made meanwhile stop, so the tests after start from a clean slate.
  for (const share of await api("list_shares")) {
    if (share.status === "active" && ["spending", "notes"].includes(share.space)) {
      await api("revoke_share", { id: share.id });
    }
  }
});

test("Settings › Backup is off until turned on, backs up when asked, and restores at the next start", async () => {
  test.setTimeout(240_000);
  // A folder standing for another disk, in the home folder the folder browser opens at.
  const disk = mkdtempSync(join(homedir(), "oikome-backup-disk-"));
  const diskName = disk.split(/[\\/]/).pop();
  const pending = join(owner, ".oikome", "backup", "pending");
  try {
    await page.goto(`${base}/settings`);
    const card = page.getByRole("region", { name: "Backup", exact: true });
    // Off until the owner turns it on.
    await expect(card).toContainText("Backups are off.");
    await expect(card.getByRole("switch", { name: "Scheduled backups" })).toHaveAttribute("aria-checked", "false");
    await card.getByRole("button", { name: "Turn On…" }).click();

    // Where: a folder on this computer, picked in the folder browser. When:
    // every day, half a day from now, so the schedule starts none meanwhile.
    const setup = page.getByRole("dialog", { name: "Turn On Backups" });
    await expect(setup.getByLabel("Place")).toHaveValue("");
    await expect(setup).toContainText("No folder chosen yet");
    await expect(setup.getByRole("button", { name: "Turn On", exact: true })).toBeDisabled();
    await setup.getByRole("button", { name: "Choose…" }).click();
    const browse = page.getByRole("dialog", { name: "Choose a Folder" });
    await browse.getByRole("button", { name: diskName, exact: true }).click();
    await expect(browse).toContainText(`Backups are kept in ~/${diskName}/oikome-backup.`);
    await browse.getByRole("button", { name: "Choose This Folder" }).click();
    await expect(setup).toContainText(`~/${diskName}`);
    await expect(setup.getByRole("radio", { name: "Daily" })).toHaveAttribute("aria-checked", "true");
    const hour = (new Date().getHours() + 12) % 24;
    await setup.getByLabel("Time").selectOption(`${String(hour).padStart(2, "0")}:00`);
    await setup.getByRole("button", { name: "Turn On", exact: true }).click();
    await expect(setup).toHaveCount(0);
    await expect(page.locator(".oik-toasts")).toContainText("Backups are on. Next backup:");

    // On, and nothing backed up yet: the place, the time and the next one.
    await expect(card.getByRole("switch", { name: "Scheduled backups" })).toHaveAttribute("aria-checked", "true");
    await expect(card).toContainText("This computer");
    await expect(card).toContainText(`~/${diskName}`);
    await expect(card).toContainText("Not backed up yet");
    await expect(card).toContainText("Not checked yet");
    await expect(card).toContainText(/Every day at \d{1,2}:00/);
    await expect(card).toContainText("Next backup:");
    await expect(card).toContainText("Kept: one a day for a week, one a week for a month, one a month for a year.");
    const on = await api("backup_info");
    expect(on).toMatchObject({ enabled: true, running: null, schedule: { every: "daily", hour, minute: 0 } });
    expect(on.places).toHaveLength(1);
    expect(on.places[0].lastBackup).toBeNull();
    expect(await api("list_backups", { place: 0 })).toEqual([]);

    // Back Up Now: the place shows the backup made, once the job is done.
    await card.getByRole("button", { name: "Back Up Now" }).click();
    const lastBackup = card.locator(".oik-row", { hasText: "Last backup" });
    await expect(lastBackup.locator(".oik-status")).toHaveText("Done", { timeout: 120_000 });
    await expect(lastBackup).toContainText("added");
    await expect(card.getByRole("button", { name: "Back Up Now" })).toBeEnabled();
    await card.getByRole("button", { name: "Show Backups" }).click();
    const kept = page.getByRole("dialog", { name: "Backups at This computer" });
    await expect(kept.locator(".screen-backup-list > li")).toHaveCount(1);
    await expect(kept).toContainText("added");
    await kept.getByRole("button", { name: "Done" }).click();

    // Restore from Backup: the place, its one backup, a clear word on what
    // it replaces, then what is left to do: start Oikome again.
    await card.getByRole("button", { name: "Restore from Backup…" }).click();
    const restore = page.getByRole("dialog", { name: "Restore from Backup" });
    await expect(restore.getByLabel("Where the backups are")).toHaveValue("0");
    await expect(restore.getByRole("radio")).toHaveCount(1);
    await expect(restore.getByRole("radio")).toBeChecked();
    await restore.getByRole("button", { name: "Continue" }).click();
    await expect(restore).toContainText("replaces what this data center holds now");
    await expect(restore).toContainText("Original files on disk are not touched.");
    await restore.getByRole("button", { name: "Restore", exact: true }).click();
    await expect(restore).toContainText("Quit Oikome and start it again to finish.", { timeout: 120_000 });
    await restore.getByRole("button", { name: "Done" }).click();
    await expect(card).toContainText("is ready to restore");
    // It waits beside the data folder; the node puts it in place when it starts.
    expect(existsSync(pending)).toBe(true);
  } finally {
    // The owner's node is not started again in this suite, so the restore
    // would never be put in place; it is taken back all the same, and
    // backups are turned off, as their folder goes now.
    await api("turn_off_backup");
    rmSync(pending, { recursive: true, force: true });
    rmSync(disk, { recursive: true, force: true });
  }
});

test("a folder is viewed where it is: browsed, opened, queried, offline, and shared to view", async () => {
  // A folder of the owner's, outside the data center: a photo, a table, notes in a folder.
  const trip = mkdtempSync(join(tmpdir(), "oikome-trip-"));
  const library = join(owner, "Examples", "photo-library");
  const jpeg = readdirSync(library).find((f) => f.endsWith(".jpg"));
  copyFileSync(join(library, jpeg), join(trip, "Tram 28.jpg"));
  writeFileSync(join(trip, "2025.csv"), "day,euros\n2025-01-01,3.5\n2025-01-02,4\n");
  mkdirSync(join(trip, "Notes"));
  writeFileSync(join(trip, "Notes", "Ferry.md"), "Took the ferry to Cacilhas at sunset.\n");
  const away = `${trip}-away`;
  try {
    // The dialog offers a folder of this computer to read where it is.
    await page.goto(`${base}/collections`);
    await page.getByRole("button", { name: "Add Files", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Add Files" });
    await expect(dialog).toContainText("without copying or changing them");
    await expect(dialog.getByRole("button", { name: "Add Files", exact: true })).toBeDisabled();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    // The folder picker browses from the home folder; the test's folder is
    // elsewhere, so it is named directly.
    const viewed = await api("view_in_place", { path: trip });
    expect(viewed.inPlace.files).toBe(3);
    const name = viewed.name;

    // Its page: where it is, its photo from the index, its folders.
    await page.goto(`${base}/collections/${name}`);
      // Its folders first, as covers like a collection's: the note in Notes
    // shows. Then its files, each showing some of itself: a CSV its rows.
    const notesFolder = page.locator(".screen-subfolders .screen-cover", { hasText: "Notes" });
    await expect(notesFolder).toContainText("Took the ferry to Cacilhas at sunset.");
    await expect(page.locator(".screen-ftile__name")).toHaveText(["2025.csv", "Tram 28.jpg"]);
    await expect(page.locator(".screen-ftile", { hasText: "2025.csv" })).toContainText("euros");
    const thumb = page.locator(".screen-ftile img").first();
    await expect.poll(() => thumb.evaluate((img) => img.naturalWidth)).toBeGreaterThan(0);
    expect(await thumb.getAttribute("src")).toMatch(/^\/files\/thumb\//);
    // As a list, by size, the largest first; the folder stays first.
    await page.locator(".screen-folder-bar").getByRole("radio", { name: "List" }).click();
    const files = page.getByRole("table", { name: "Files" });
    await files.getByRole("button", { name: "Size" }).click();
    await expect(files.getByRole("columnheader", { name: /Size/ })).toHaveAttribute("aria-sort", "descending");
    await expect(files.locator("tbody tr").first()).toContainText("Notes");
    await expect(files.locator("tbody tr").nth(1)).toContainText("Tram 28.jpg");
    await page.locator(".screen-folder-bar").getByRole("radio", { name: "Covers" }).click();
    await files.waitFor({ state: "detached" });
    // Opened large, from the folder itself.
    await page.locator("a.screen-ftile").filter({ hasText: "Tram 28.jpg" }).click();
    await expect(page).toHaveURL(/table=files&item=Tram\+28\.jpg/);
    const photo = page.getByRole("dialog", { name: "Tram 28.jpg" });
    const large = photo.locator("img").first();
    await expect.poll(() => large.evaluate((img) => img.naturalWidth)).toBeGreaterThan(512);
    expect(await large.getAttribute("src")).toMatch(/^\/files\/original\//);
    await photo.getByRole("button", { name: "Info" }).click();
    await expect(photo.locator(".screen-fileview__facts")).toBeVisible();
    await page.keyboard.press("ArrowRight");
    const nextFile = page.getByRole("dialog", { name: "2025.csv" });
    await expect(nextFile.locator(".screen-fileview__facts")).toBeVisible();
    await expect(nextFile.getByRole("button", { name: "Info" })).toHaveAttribute("aria-expanded", "true");
    // The header's buttons look alike: each has its border, and Info shows
    // it is open.
    for (const label of ["Open in Default App", "Info", "Close"]) {
      await expect(nextFile.getByRole("button", { name: label })).not.toHaveCSS("border-top-color", "rgba(0, 0, 0, 0)");
    }
    await page.keyboard.press("Escape");
    // Into a folder and back.
    // Into a folder: an address of its own, named in the one crumb at the
    // top; Back comes out, and so does the crumb.
    await notesFolder.click();
    await expect(page).toHaveURL(/\?folder=Notes$/);
    await expect(page.locator(".screen-ftile__text")).toHaveText("Took the ferry to Cacilhas at sunset.");
    const crumb = page.getByRole("navigation", { name: "Where you are" });
    await expect(crumb.locator(".screen-crumb__here")).toHaveText("Notes");
    await expect(crumb.getByRole("link", { name: "Collections" })).toBeVisible();
    // Its title is the folder; the line above names the collection, a way
    // back to it. Searching, sharing and the facts are the collection's:
    // Search names it, Share names it in its dialog, the facts stay on its
    // own page.
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Notes");
    // Named as the folder is, its case kept.
    const title = basename(trip);
    await expect(page.locator(".screen-header").getByRole("link", { name: title, exact: true })).toHaveAttribute("href", `/collections/${name}`);
    await expect(page.getByRole("button", { name: `Search in ${title}` })).toBeVisible();
    await page.getByRole("button", { name: "Share…", exact: true }).click();
    const sharing = page.getByRole("dialog", { name: `Share “${title}”` });
    await expect(sharing).toBeVisible();
    await sharing.getByRole("button", { name: "Cancel" }).click();
    await expect(page.locator(".screen-facts")).toHaveCount(0);
    await page.goBack();
    await expect(page.locator(".screen-ftile img")).toHaveCount(1);
    await notesFolder.click();
    await crumb.locator(".screen-crumb__up").getByRole("link").last().click();
    await expect(page).toHaveURL(new RegExp(`/collections/${name}$`));
    await expect(page.locator(".screen-ftile img")).toHaveCount(1);
    // Back to the order a folder starts in, for what comes next.
    await page.evaluate(() => localStorage.removeItem("oikome.folder.order"));
    // Its CSV opens as a table, read where it is, not through a table picker.
    await page.locator("a.screen-ftile", { hasText: "2025.csv" }).click();
    const csv = page.getByRole("dialog", { name: "2025.csv" });
    await expect(csv.getByRole("region", { name: "2025.csv" }).getByRole("gridcell", { name: "Jan 2, 2025" })).toBeVisible();
    await page.keyboard.press("Escape");

    // A photo is sent only to the owner's own pages.
    const outside = await fetch(`${base}/files/thumb/${name}/Tram%2028.jpg`);
    expect(outside.status).toBe(401);

    // Offline: the index still shows it, and says why the files don't open.
    renameSync(trip, away);
    await page.goto(`${base}/collections/${name}`);
    await page.getByRole("button", { name: "Read Again" }).click();
    await expect(page.getByRole("status").filter({ hasText: "can't be reached right now" })).toBeVisible();
    await expect.poll(() => page.locator(".screen-ftile img").first().evaluate((img) => img.naturalWidth)).toBeGreaterThan(0);
    renameSync(away, trip);
    await page.getByRole("button", { name: "Read Again" }).click();
    await expect(page.getByRole("status").filter({ hasText: "can't be reached right now" })).toHaveCount(0);

    await page.goto(`${base}/places/this-computer`);
    const keptHere = page.locator(".screen-place-list");
    await expect(keptHere.getByRole("link", { name, exact: true })).toBeVisible();
    await expect(keptHere).toContainText("Read where it is");

    // Shared with Bob to view: he queries it live, and can't keep a copy.
    const bobDid = oikome(contact, "identity").trim();
    const refused = await api("share_space", { space: name, did: bobDid, allowCopy: true });
    expect(refused.code).toBe("invalid");
    const shared = await api("share_space", { space: name, did: bobDid });
    const rows = await bob.evaluate(
      async ([code, space]) => {
        const call = async (op, body) =>
          (await fetch(`/api/${op}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) })).json();
        const invite = await call("add_invite", { invite: code });
        const accepted = await call("accept_invite", { id: invite.id, name: `${space}-from-home` });
        const tables = await call("list_tables", { space: `${space}-from-home` });
        return { accepted, tables: tables.map((t) => t.name) };
      },
      [shared.invite, name],
    );
    expect(rows.tables).toContain("files");
    expect(rows.tables).toContain("2025.csv");
    await api("revoke_share", { id: shared.id });
    await api("drop_space", { space: name });
  } finally {
    if (existsSync(away)) renameSync(away, trip);
    rmSync(trip, { recursive: true, force: true });
  }
});

test("images, SVG and native media open safely with gestures and range reads", async () => {
  const media = mkdtempSync(join(tmpdir(), "oikome-media-"));
  const externalRequests = [];
  const external = (request) => {
    if (request.url().startsWith("http://127.0.0.1:9/")) externalRequests.push(request.url());
  };
  const alerted = (dialog) => {
    externalRequests.push(`alert:${dialog.message()}`);
    void dialog.dismiss();
  };
  page.on("request", external);
  page.on("dialog", alerted);
  try {
    const rate = 8000;
    const samples = Buffer.alloc(rate, 128);
    const wav = Buffer.alloc(44 + samples.length);
    wav.write("RIFF", 0);
    wav.writeUInt32LE(36 + samples.length, 4);
    wav.write("WAVEfmt ", 8);
    wav.writeUInt32LE(16, 16);
    wav.writeUInt16LE(1, 20);
    wav.writeUInt16LE(1, 22);
    wav.writeUInt32LE(rate, 24);
    wav.writeUInt32LE(rate, 28);
    wav.writeUInt16LE(1, 32);
    wav.writeUInt16LE(8, 34);
    wav.write("data", 36);
    wav.writeUInt32LE(samples.length, 40);
    samples.copy(wav, 44);
    writeFileSync(join(media, "voice.wav"), wav);
    writeFileSync(
      join(media, "diagram.svg"),
      `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90" onload="alert(1)">
        <script>alert(1)</script><style>@import url('http://127.0.0.1:9/style.css');</style>
        <image href="http://127.0.0.1:9/pixel.png" width="160" height="90" />
        <foreignObject><body xmlns="http://www.w3.org/1999/xhtml"><img src="http://127.0.0.1:9/embed.png" onerror="alert(2)" /></body></foreignObject>
        <rect width="160" height="90" fill="#386641" /><a href="https://127.0.0.1:9/"><text x="12" y="48" fill="white">Safe</text></a>
      </svg>`,
    );
    const photos = readdirSync(join(owner, "Examples", "photo-library")).filter((name) => name.endsWith(".jpg")).slice(0, 2);
    expect(photos).toHaveLength(2);
    copyFileSync(join(owner, "Examples", "photo-library", photos[0]), join(media, "first.jpg"));
    copyFileSync(join(owner, "Examples", "photo-library", photos[1]), join(media, "second.jpg"));
    const webm = await page.evaluate(async () => {
      const canvas = document.createElement("canvas");
      canvas.width = 160;
      canvas.height = 90;
      const context = canvas.getContext("2d");
      const stream = canvas.captureStream(12);
      const chunks = [];
      const recorder = new MediaRecorder(stream, { mimeType: "video/webm" });
      recorder.ondataavailable = (event) => chunks.push(event.data);
      const done = new Promise((resolve) => {
        recorder.onstop = async () => {
          stream.getTracks().forEach((track) => track.stop());
          const bytes = new Uint8Array(await new Blob(chunks, { type: "video/webm" }).arrayBuffer());
          resolve(Array.from(bytes));
        };
      });
      recorder.start();
      let frame = 0;
      const drawing = setInterval(() => {
        context.fillStyle = frame++ % 2 ? "#386641" : "#bc4749";
        context.fillRect(0, 0, 160, 90);
      }, 40);
      await new Promise((resolve) => setTimeout(resolve, 500));
      clearInterval(drawing);
      recorder.stop();
      return done;
    });
    expect(webm.length).toBeGreaterThan(500);
    writeFileSync(join(media, "clip.webm"), new Uint8Array(webm));
    const viewed = await api("view_in_place", { path: media, name: "media" });
    expect(viewed.name).toBe("media");
    await page.goto(`${base}/collections/media`);

    await page.locator("a.screen-ftile", { hasText: "voice.wav" }).click();
    const audioViewer = page.getByRole("dialog", { name: "voice.wav" });
    const audio = audioViewer.locator("audio");
    await expect.poll(() => audio.evaluate((element) => element.readyState)).toBeGreaterThan(1);
    await audio.evaluate((element) => {
      element.currentTime = 0.5;
    });
    await expect.poll(() => audio.evaluate((element) => element.currentTime)).toBe(0.5);
    await audio.focus();
    await page.keyboard.press("ArrowRight");
    await expect.poll(() => audio.evaluate((element) => element.currentTime)).toBeGreaterThan(0.5);
    await expect(audioViewer).toBeVisible();
    await audioViewer.getByRole("button", { name: "Close" }).click();

    await page.locator("a.screen-ftile", { hasText: "clip.webm" }).click();
    const videoViewer = page.getByRole("dialog", { name: "clip.webm" });
    const video = videoViewer.locator("video");
    await expect.poll(() => video.evaluate((element) => element.readyState)).toBeGreaterThan(1);
    await video.evaluate((element) => element.play());
    await expect.poll(() => video.evaluate((element) => element.currentTime)).toBeGreaterThan(0);
    await video.evaluate((element) => element.pause());
    await videoViewer.getByRole("button", { name: "Close" }).click();

    const ranged = await page.evaluate(async (url) => {
      const response = await fetch(url, { headers: { Range: "bytes=4-19" } });
      return {
        status: response.status,
        contentRange: response.headers.get("content-range"),
        bytes: (await response.arrayBuffer()).byteLength,
      };
    }, `${base}/files/original/media/voice.wav`);
    expect(ranged).toEqual({ status: 206, contentRange: "bytes 4-19/8044", bytes: 16 });
    const rawSvgPolicy = await page.evaluate(async (url) => {
      const response = await fetch(url);
      return response.headers.get("content-security-policy");
    }, `${base}/files/original/media/diagram.svg`);
    expect(rawSvgPolicy).toBe("default-src 'none'; style-src 'unsafe-inline'");

    await page.locator("a.screen-ftile", { hasText: "diagram.svg" }).click();
    const svgViewer = page.getByRole("dialog", { name: "diagram.svg" });
    const svg = svgViewer.getByRole("img", { name: "diagram" });
    await expect.poll(() => svg.evaluate((element) => element.naturalWidth)).toBe(160);
    expect(await svg.getAttribute("src")).toMatch(/^blob:/);
    expect(externalRequests).toEqual([]);
    await svgViewer.getByRole("button", { name: "Info" }).click();
    await expect(svgViewer).toContainText("Vector Image");
    await svgViewer.getByRole("button", { name: "Close" }).click();

    await page.locator("a.screen-ftile", { hasText: "first.jpg" }).click();
    const first = page.getByRole("dialog", { name: "first.jpg" });
    await first.getByRole("button", { name: "Info" }).click();
    await first.getByRole("button", { name: "Zoom image" }).click();
    const gestures = page.locator(".pswp--open");
    await expect(gestures).toBeVisible();
    await expect.poll(() => gestures.locator(".pswp__img").first().evaluate((element) => element.naturalWidth)).toBeGreaterThan(0);
    await page.keyboard.press("ArrowRight");
    await expect(gestures.locator(".pswp__counter")).toHaveText("2 / 2");
    await page.keyboard.press("Escape");
    await expect(gestures).toHaveCount(0);
    const second = page.getByRole("dialog", { name: "second.jpg" });
    await expect(second).toBeVisible();
    await expect(second.locator(".screen-fileview__facts")).toBeVisible();
    await second.getByRole("button", { name: "Close" }).click();
  } finally {
    page.off("request", external);
    page.off("dialog", alerted);
    await api("drop_space", { space: "media" }).catch(() => {});
    rmSync(media, { recursive: true, force: true });
  }
});

test("a complex local file opens with the system application, not a shell", async () => {
  test.skip(process.platform === "win32", "the fake opener is a POSIX executable");
  if (!(await page.context().cookies()).length) await page.goto(loginLink());
  const trip = mkdtempSync(join(tmpdir(), "oikome-open-with-"));
  try {
    const file = join(trip, "Portfolio; echo not-a-command.psd");
    writeFileSync(file, new Uint8Array([0, 1, 2, 3]));
    const viewed = await api("view_in_place", { path: trip });
    const opened = await api("open_with", { space: viewed.name, path: "Portfolio; echo not-a-command.psd" });
    expect(opened).toEqual({});
    await page.goto(`${base}/collections/${viewed.name}`);
    await page.locator(".screen-ftile", { hasText: "Portfolio; echo not-a-command.psd" }).click();
    const viewer = page.getByRole("dialog", { name: "Portfolio; echo not-a-command.psd" });
    const managerLabel = process.platform === "darwin" ? "Show in Finder" : process.platform === "win32" ? "Show in File Explorer" : "Show in File Manager";
    await viewer.getByRole("button", { name: managerLabel }).waitFor();
    await viewer.getByRole("button", { name: "Open in Default App" }).click();
    await expect(viewer.locator(".oik-error")).toHaveCount(0);
    const log = join(owner, "open-with.log");
    await expect.poll(() => (existsSync(log) ? readFileSync(log, "utf8").trim() : "")).toBe(`1|${realpathSync(file)}`);

    await page.keyboard.press("Escape");
    const note = join(trip, "Travel.md");
    writeFileSync(note, "# A real note\n");
    await api("refresh_space", { space: viewed.name });
    expect(await api("open_with", { space: viewed.name, path: "Travel.md" })).toEqual({});
    await page.reload();
    await page.locator(".screen-ftile", { hasText: "Travel.md" }).click();
    const noteViewer = page.getByRole("dialog", { name: "Travel.md" });
    const toolHeights = await noteViewer.locator(".screen-fileview__tools button").evaluateAll((buttons) => buttons.map((b) => b.getBoundingClientRect().height));
    expect(new Set(toolHeights).size).toBe(1);
    await noteViewer.getByRole("button", { name: "Open in Default App" }).click();
    await expect(noteViewer.locator(".oik-error")).toHaveCount(0);
    await expect.poll(() => readFileSync(log, "utf8").trim()).toBe(`1|${realpathSync(note)}`);

    await noteViewer.getByRole("button", { name: "Info" }).click();
    await noteViewer.locator(".screen-fileview__source").click();
    await expect(noteViewer.locator(".oik-error")).toHaveCount(0);
    const revealLog = process.platform === "darwin" ? `2|-R ${realpathSync(note)}` : `1|${realpathSync(trip)}`;
    await expect.poll(() => readFileSync(log, "utf8").trim()).toBe(revealLog);

    await noteViewer.getByRole("link", { name: "Local", exact: true }).click();
    await expect(page).toHaveURL(/\/places\/this-computer$/);
    await expect(page.getByRole("heading", { name: "Local", exact: true })).toBeVisible();
  } finally {
    rmSync(trip, { recursive: true, force: true });
  }
});

test("plugins go on Home, read only what they may, and reach nothing", async () => {
  // An outside server, and a stand-in for a STUN server, to hear anything that gets out.
  const heard = [];
  const outside = http.createServer((req, res) => {
    heard.push(req.url);
    res.end("ok");
  });
  await new Promise((r) => outside.listen(0, "127.0.0.1", r));
  const udp = dgram.createSocket("udp4");
  const packets = [];
  udp.on("message", (m) => packets.push(m.length));
  await new Promise((r) => udp.bind(0, "127.0.0.1", r));
  const OUT = `http://127.0.0.1:${outside.address().port}`;
  const probe = mkdtempSync(join(tmpdir(), "oikome-probe-"));
  const said = [];
  const listen = (m) => m.text().startsWith("PROBE ") && said.push(m.text().slice(6));
  try {
    // Built-in packages start installed but grant nothing until a card is added.
    await page.goto(`${base}/plugins`);
    const row = page.getByRole("table", { name: "Home Cards" }).locator("tbody tr", { hasText: "Photo memories" });
    await expect(row).toContainText("Nothing yet");
    await expect(row).toContainText("None");
    await expect(row).toContainText("Installed");
    // Installed plugins are grouped by what they offer.
    await expect(page.getByRole("table", { name: "Data Sources" }).locator("tbody tr", { hasText: "Notion" })).toBeVisible();
    await expect(page.getByRole("table", { name: "Home Cards" }).locator("tbody tr", { hasText: "Notion" })).toHaveCount(0);
    expect((await api("plugin_read", { plugin: "photo-memories", space: "photo-library" })).code).toBe("permission_denied");

    // On Home, the owner picks the card and separately chooses what it reads.
    await page.goto(`${base}/`);
    await page.getByRole("button", { name: "Arrange" }).click();
    await page.getByRole("button", { name: "Add a Card" }).click();
    const choices = page.getByRole("dialog", { name: "Add a Card" });
    await choices.locator("li", { hasText: "Photo memories" }).getByRole("button", { name: "Add" }).click();
    const grant = page.getByRole("dialog", { name: "Photo memories" });
    await grant.getByRole("checkbox", { name: "photo-library" }).check();
    await grant.getByRole("button", { name: "Add", exact: true }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await page.getByRole("region", { name: "Photo memories" }).scrollIntoViewIfNeeded();
    const card = page.frameLocator('iframe[title="Photo memories"]');
    await expect(card.locator(".title")).not.toBeEmpty();
    await expect.poll(() => card.locator("img").evaluate((img) => img.naturalWidth)).toBeGreaterThan(0);

    // The node lets it read nothing else.
    expect((await api("plugin_read", { plugin: "photo-memories", space: "spending" })).code).toBe(
      "permission_denied",
    );

    // A plugin from a folder that tries every way out, through its page.
    writeFileSync(
      join(probe, "oikome-plugin.json"),
      JSON.stringify({ id: "probe", name: "Probe", by: "Test", version: "0.1.0", reads: { what: "Anything", shape: "any" } }),
    );
    writeFileSync(join(probe, "index.html"), '<!doctype html><html><head></head><body><script src="probe.js"></script></body></html>');
    writeFileSync(
      join(probe, "probe.js"),
      `const say = (k, v) => console.log("PROBE " + k + " " + v);
say("rtc", typeof RTCPeerConnection);
try { new RTCPeerConnection({ iceServers: [{ urls: "stun:127.0.0.1:${udp.address().port}" }] }); } catch {}
try { const f = document.createElement("iframe"); document.body.append(f); say("rtc-nested", typeof f.contentWindow.RTCPeerConnection); } catch { say("rtc-nested", "blocked"); }
fetch("/api/node_info", { method: "POST" }).then((r) => say("fetch-api", r.status), () => say("fetch-api", "blocked"));
fetch("${OUT}/fetch").then(() => say("fetch-out", "reached"), () => say("fetch-out", "blocked"));
const img = new Image(); img.onload = () => say("img-out", "reached"); img.onerror = () => say("img-out", "blocked"); img.src = "${OUT}/img";
try { say("cookie", document.cookie); } catch { say("cookie", "blocked"); }
try { say("storage", localStorage.length); } catch { say("storage", "blocked"); }
try { say("parent", parent.document.title); } catch { say("parent", "blocked"); }
oikome.onData(({ collections }) => { say("data", collections.map((c) => c.name).join(",")); oikome.open("photo-library"); });
setTimeout(() => { location.href = "${OUT}/navigate"; }, 1000);`,
    );
    await api("install_plugin", { path: probe });
    await api("set_plugin_collections", { id: "probe", collections: ["spending"] });
    const { homeCards } = await api("node_info");
    await api("set_home_cards", { cards: [...homeCards, { id: "plugin:probe", width: 4 }] });
    page.on("console", listen);
    await page.goto(`${base}/`);
    await page.getByRole("region", { name: "Probe" }).scrollIntoViewIfNeeded();
    await expect.poll(() => said.find((l) => l.startsWith("data ")), { timeout: 15_000 }).toBe("data spending");
    await page.waitForTimeout(2000);
    for (const line of [
      "rtc undefined",
      "rtc-nested blocked",
      "fetch-api blocked",
      "fetch-out blocked",
      "img-out blocked",
      "cookie blocked",
      "storage blocked",
      "parent blocked",
    ]) {
      expect(said).toContain(line);
    }
    expect(heard).toEqual([]);
    expect(packets).toHaveLength(0);
    // Its ask to open a collection it may not read was ignored.
    expect(new URL(page.url()).pathname).toBe("/");
    page.off("console", listen);

    // Activity says which plugin read what.
    await page.goto(`${base}/activity`);
    await expect(
      page.locator("tbody tr", { hasText: "Photo memories" }).filter({ hasText: "read photo-library" }).first(),
    ).toContainText("Plugin");

    // Removed from Plugins: it reads nothing any more.
    await page.goto(`${base}/plugins`);
    await page.getByRole("button", { name: "Settings: Probe" }).click();
    await page.getByRole("dialog", { name: "Probe" }).getByRole("button", { name: "Remove Plugin" }).click();
    await page.getByRole("dialog", { name: "Remove Probe?" }).getByRole("button", { name: "Remove" }).click();
    await expect(page.locator(".oik-toasts")).toContainText("Removed Probe.");
    expect((await api("plugin_read", { plugin: "probe", space: "spending" })).code).toBe("not_found");
    expect((await api("node_info")).homeCards.some((card) => card.id === "plugin:probe")).toBe(true);
    await page.goto(`${base}/`);
    await expect(page.getByRole("region", { name: "Unavailable card" }).first()).toContainText("This place is kept");
  } finally {
    page.off("console", listen);
    outside.close();
    udp.close();
    rmSync(probe, { recursive: true, force: true });
  }
});

test("the official photo card picks a real photo memory", async () => {
  const photos = mkdtempSync(join(tmpdir(), "oikome-memory-photos-"));
  try {
    const example = join(owner, "Examples", "photo-library");
    const image = readdirSync(example).find((name) => /\.(jpe?g|png|webp)$/i.test(name));
    for (const name of ["nearest.jpg", "older.jpg", "current.jpg"]) copyFileSync(join(example, image), join(photos, name));
    const now = new Date();
    const date = (yearOffset, dayOffset) => {
      const value = new Date(Date.UTC(now.getUTCFullYear() + yearOffset, now.getUTCMonth(), now.getUTCDate() + dayOffset, 12));
      return `${value.toISOString().slice(0, 10)} 12:00:00`;
    };
    writeFileSync(join(photos, "captions.csv"), [
      "file,title,place,taken,credit",
      `nearest.jpg,Nearest memory,Lisbon,${date(-1, 0)},Oikome`,
      `older.jpg,Older memory,Porto,${date(-1, -20)},Oikome`,
      `current.jpg,Current photo,Lisbon,${date(0, 0)},Oikome`,
    ].join("\n"));
    expect((await api("view_in_place", { path: photos, name: "memory-photos" })).name).toBe("memory-photos");
    const existing = await api("node_info");
    if (existing.homeCards) {
      await api("set_home_cards", { cards: existing.homeCards.filter((card) => card.id !== "plugin:photo-memories") });
    }
    await api("set_plugin_collections", { id: "photo-memories", collections: [] });

    await page.goto(`${base}/`);
    await page.getByRole("button", { name: "Arrange" }).click();
    await page.getByRole("button", { name: "Add a Card" }).click();
    const choices = page.getByRole("dialog", { name: "Add a Card" });
    await choices.locator("li", { hasText: "Photo memories" }).getByRole("button", { name: "Add" }).click();
    const grant = page.getByRole("dialog", { name: "Photo memories" });
    await grant.getByRole("checkbox", { name: "memory-photos" }).check();
    await grant.getByRole("button", { name: "Add", exact: true }).click();
    await page.getByRole("button", { name: "Done" }).click();

    await page.getByRole("region", { name: "Photo memories" }).scrollIntoViewIfNeeded();
    const memory = page.frameLocator('iframe[title="Photo memories"]');
    await expect(memory.locator(".title")).toHaveText("Nearest memory");
    await expect(memory.locator(".label")).toHaveText("One year ago");
    await expect(memory.locator(".meta")).toContainText("Lisbon");
    await expect.poll(() => memory.locator("img").evaluate((img) => img.naturalWidth)).toBeGreaterThan(0);
    await memory.getByRole("button", { name: /Nearest memory/ }).click();
    await expect(page).toHaveURL(/\/collections\/memory-photos$/);

    const { homeCards } = await api("node_info");
    await api("set_home_cards", { cards: homeCards.filter((card) => card.id !== "plugin:photo-memories") });
    await api("drop_space", { space: "memory-photos" });
  } finally {
    rmSync(photos, { recursive: true, force: true });
  }
});

test("screens use words for people, also when something fails", async () => {
  // Engine words never reach the screens (PRD success criterion), except the owner's full ID itself; nor SQL.
  const ENGINE = /\b(space|spaces|ucan|did|token|principal)\b/i;

  await page.goto(`${base}/collections`);
  await page.getByRole("button", { name: "New Collection" }).first().click();
  await page.getByLabel("Name").fill("bad name!");
  await page.getByRole("button", { name: "Create" }).click();
  await expect(page.getByRole("alert")).toHaveText(/^Use only letters, numbers/);
  await page.getByLabel("Name").fill("notes");
  await page.getByRole("button", { name: "Create" }).click();
  await expect(page.getByRole("alert")).toHaveText("You already have a collection named notes.");
  await page.getByRole("button", { name: "Cancel" }).click();

  await page.goto(`${base}/sharing`);
  await page.getByRole("button", { name: "Add Contact" }).click();
  await page.getByLabel("Name").fill("Nobody");
  await page.getByLabel("Their ID").fill("hello");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("alert")).toHaveText(/^That isn't an Oikome ID/);
  await page.getByLabel("Their ID").fill((await api("node_info")).did);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("alert")).toHaveText(/^That's your own ID/);
  await page.getByRole("button", { name: "Cancel" }).last().click();

  for (const path of [
    "/onboarding",
    "/",
    "/places/this-computer",
    "/collections",
    "/collections/notes",
    "/collections/photo-library",
    "/collections/getting-started",
    "/collections/tiktok-analytics",
    "/sources",
    "/sources/spending",
    "/sharing",
    "/agents/mcp",
    "/agents/skills",
    "/plugins",
    "/plugins?tab=browse",
    "/activity",
    "/settings",
  ]) {
    await page.goto(`${base}${path}`);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    if (path.endsWith("tab=browse")) await expect(page.locator(".screen-catalog-card").first()).toBeVisible();
    const text = (await page.locator("body").innerText()).replaceAll((await api("node_info")).did, "");
    expect(text, path).not.toMatch(ENGINE);
    expect(text, path).not.toMatch(/\bsql\b/i);
  }

  // The share dialog too: plain words, and text that reads at desktop and phone width.
  for (const [width, height] of [
    [1280, 800],
    [390, 844],
  ]) {
    await page.setViewportSize({ width, height });
    await page.goto(`${base}/collections/notes`);
    await page.getByRole("button", { name: "Share…" }).click();
    const dialog = page.getByRole("dialog", { name: "Share \u201cnotes\u201d" });
    await expect(dialog).toBeVisible();
    expect(await dialog.innerText()).not.toMatch(ENGINE);
    expect(await page.evaluate(auditContrast), `share dialog at ${width}px`).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  }
  await page.setViewportSize({ width: 1280, height: 800 });
});

test("a collection is removed from its More menu with the keyboard", async () => {
  await page.goto(`${base}/collections`);
  await page.getByRole("button", { name: "New Collection" }).first().click();
  await page.getByLabel("Name").fill("scratch");
  await page.getByRole("button", { name: "Create" }).click();
  await expect(page).toHaveURL(/\/collections\/scratch$/);

  const more = page.getByRole("button", { name: "More actions for scratch" });
  await more.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  const remove = page.getByRole("menuitem", { name: "Remove Collection" });
  await expect(remove).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(remove).toHaveCount(0);
  await expect(more).toBeFocused();

  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  // A modal asks first; focus starts on Cancel, the safe choice.
  const dialog = page.getByRole("dialog", { name: "Remove scratch?" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  // Removed, back to all collections, said in a line at the bottom.
  await expect(page).toHaveURL(/\/collections$/);
  await expect(page.locator(".oik-toasts")).toContainText("Removed scratch.");
  await expect(page.getByRole("link", { name: /^scratch/ })).toHaveCount(0);
  // The removed collection's page is not in the history any more.
  await page.goBack();
  await expect(page).not.toHaveURL(/scratch/);
});

test("Back returns to the page before, and closed panels stay closed", async () => {
  // Home is a page of its own; Back leaves it.
  await page.goto(`${base}/activity`);
  await page.goto(`${base}/`);
  await expect(page.getByRole("link", { name: "Home", exact: true })).toHaveAttribute("aria-current", "page");
  await page.goBack();
  await expect(page).toHaveURL(/\/activity$/);

  // A new page starts at the top.
  await page.setViewportSize({ width: 390, height: 600 });
  await page.goto(`${base}/sharing`);
  await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
  // A phone's pages are in the tab bar at the bottom: three tabs and More.
  const tabs = page.getByRole("navigation", { name: "Main" });
  await expect(tabs.getByRole("link")).toHaveText([/^Home$/, /^Collections/, /^Sharing$/]);
  await expect(tabs.getByRole("link", { name: "Sharing" })).toHaveAttribute("aria-current", "page");
  await tabs.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Activity" }).click();
  await expect(page).toHaveURL(/\/activity$/);
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBe(0);
  await page.setViewportSize({ width: 1280, height: 800 });

  // Share… opens the dialog over the collection; closing it leaves the page as it was.
  await page.goto(`${base}/collections/notes`);
  await page.getByRole("button", { name: "Share…" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page).toHaveURL(/\/collections\/notes$/);
  await page.getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page).toHaveURL(/\/collections\/notes$/);

  // A collection opened directly goes up to Collections; opened from Home,
  // Back names Home.
  await page.goto(`${base}/collections/notes`);
  await page.locator(".screen-back").click();
  await expect(page).toHaveURL(/\/collections$/);
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await page.locator(".screen-memory").click();
  await expect(page).toHaveURL(/\/collections\/photo-library$/);
  await expect(page.locator(".screen-back")).toHaveText("Home");
  await page.locator(".screen-back").click();
  await expect(page).toHaveURL(`${base}/`);
});

test("every screen fits desktop and phone widths, and its text is readable, in both styles", async () => {
  const screens = [
    ["/onboarding", "Save Your Recovery Key"],
    ["/", /^Good (morning|afternoon|evening)$/],
    ["/collections", "Collections"],
    ["/places/this-computer", "Local"],
    ["/collections/photo-library", "photo-library"],
    ["/collections/getting-started", "getting-started"],
    ["/collections/tiktok-analytics", "tiktok-analytics"],
    ["/sources", "Sources"],
    ["/sources/spending", "spending.csv"],
    ["/collections/notes", "notes"],
    ["/sharing", "Sharing"],
    ["/agents/mcp", "MCP"],
    ["/agents/skills", "Skills"],
    ["/plugins", "Plugins"],
    ["/plugins?tab=browse", "Plugins"],
    ["/activity", "Activity"],
    ["/settings", "Settings"],
  ];
  // Ink is the default; Bold is picked in Settings and kept by this browser.
  for (const style of ["ink", "bold"]) {
    await page.evaluate((t) => localStorage.setItem("oikome.theme", t), style);
    for (const [width, height] of [
      [1280, 800],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      for (const [path, heading] of screens) {
        await page.goto(`${base}${path}`);
        await expect(page.locator("html")).toHaveAttribute("data-theme", style);
        await expect(page.getByRole("heading", { name: heading, level: 1 })).toBeVisible();
        if (path.endsWith("tab=browse")) await expect(page.locator(".screen-catalog-card").first()).toBeVisible();
        const { over, culprits } = await sideways();
        expect(over, `${path} at ${width}px (${style}) scrolls sideways: ${culprits}`).toBeLessThanOrEqual(0);
        expect(await page.evaluate(auditContrast), `${path} at ${width}px (${style})`).toEqual([]);
      }
    }
  }
  await page.evaluate(() => localStorage.removeItem("oikome.theme"));
  await page.setViewportSize({ width: 1280, height: 800 });
});

test("the language picked in Settings applies at once and is kept, and every screen fits in each one", async () => {
  await page.goto(`${base}/settings`);
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await page.getByLabel("Language").selectOption("zh-Hans");
  await expect(page.locator("html")).toHaveAttribute("lang", "zh-Hans");
  await expect(page.getByRole("heading", { name: "设置", level: 1 })).toBeVisible();
  await expect(page.getByRole("link", { name: "资料库" })).toBeVisible();
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("lang", "zh-Hans");
  await expect(page.getByRole("heading", { name: "设置", level: 1 })).toBeVisible();

  // Longer words (German, Russian) and other scripts still fit, at both
  // widths, in Bold, whose type is the largest.
  const screens = [
    "/onboarding",
    "/",
    "/places/this-computer",
    "/collections",
    "/collections/photo-library",
    "/collections/getting-started",
    "/collections/tiktok-analytics",
    "/sources",
    "/sources/spending",
    "/sharing",
    "/agents/mcp",
    "/agents/skills",
    "/plugins",
    "/plugins?tab=browse",
    "/activity",
    "/settings",
  ];
  await page.evaluate(() => localStorage.setItem("oikome.theme", "bold"));
  for (const language of ["en-GB", "de", "fr", "ru", "ja", "ko", "zh-Hans", "zh-Hant"]) {
    await page.evaluate((l) => localStorage.setItem("oikome.language", l), language);
    for (const [width, height] of [
      [1280, 800],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      for (const path of screens) {
        await page.goto(`${base}${path}`);
        await expect(page.locator("html")).toHaveAttribute("lang", language);
        await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
        if (path.endsWith("tab=browse")) await expect(page.locator(".screen-catalog-card").first()).toBeVisible();
        const { over, culprits } = await sideways();
        expect(over, `${path} at ${width}px in ${language} scrolls sideways: ${culprits}`).toBeLessThanOrEqual(0);
      }
    }
  }
  // With no language picked, the browser's: English here.
  await page.evaluate(() => {
    localStorage.removeItem("oikome.theme");
    localStorage.removeItem("oikome.language");
  });
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`${base}/settings`);
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await expect(page.getByRole("heading", { name: "Settings", level: 1 })).toBeVisible();
});

test("the style picked in Settings applies at once and is kept", async () => {
  await page.goto(`${base}/settings`);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "ink");
  await page.getByRole("radio", { name: "Bold" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "bold");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "bold");
  await expect(page.getByRole("radio", { name: "Bold" })).toHaveAttribute("aria-checked", "true");
  await page.getByRole("radio", { name: "Ink" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "ink");
});


test("Notion network access is confirmed, paused and revoked through the app", async () => {
  if (!(await page.context().cookies()).length) await page.goto(loginLink());
  const screenshots = join("test-results", "plugin-network");
  mkdirSync(screenshots, { recursive: true });
  const capture = async (name) => {
    for (const theme of ["ink", "bold"]) {
      for (const [width, height, device] of [[1280, 900, "desktop"], [390, 844, "mobile"]]) {
        await page.setViewportSize({ width, height });
        await page.evaluate((theme) => {
          localStorage.setItem("oikome.theme", theme);
          document.documentElement.dataset.theme = theme;
        }, theme);
        await page.waitForTimeout(400);
        await page.screenshot({ path: join(screenshots, `${name}-${theme}-${device}.png`) });
      }
    }
    await page.setViewportSize({ width: 1280, height: 800 });
  };
  await page.goto(`${base}/sources`);
  await page.locator(".screen-source-kind").filter({ hasText: "Notion" }).click();
  let consent = page.getByRole("dialog", { name: "Allow Notion to connect to these sites?" });
  await expect(consent).toBeVisible();
  await expect(consent).toContainText("api.notion.com");
  await expect(consent).toContainText("Notion file storage");
  await expect(consent).toContainText("Your token is sent only to api.notion.com");
  await capture("confirmation");
  await consent.getByRole("button", { name: "Deny" }).click();
  expect((await api("list_sources")).some((source) => source.kind === "notion")).toBe(false);

  await page.locator(".screen-source-kind").filter({ hasText: "Notion" }).click();
  consent = page.getByRole("dialog", { name: "Allow Notion to connect to these sites?" });
  await consent.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(page.getByLabel("Internal connection API token")).toBeVisible();
  const added = await api("add_notion_source", {
    token: "synthetic-test-token",
    roots: [{ id: "a".repeat(32), kind: "page" }],
    newSpace: "notion-network-test",
  });
  await page.goto(`${base}/plugins`);
  await page.getByRole("button", { name: "Settings: Notion" }).click();
  let settings = page.getByRole("dialog", { name: "Notion" });
  await expect(settings).toContainText("Sites it can connect to");
  await expect(settings).toContainText("api.notion.com");
  await expect(settings).toContainText("Notion file storage");
  await capture("plugin-settings");
  await settings.getByRole("button", { name: "Revoke Network Access" }).click();
  await page.getByRole("dialog", { name: "Revoke network access for Notion?" }).getByRole("button", { name: "Revoke Network Access" }).click();

  await page.goto(`${base}/sources`);
  const row = page.locator("tbody tr", { hasText: "notion-network-test" });
  await expect(row).toContainText("Allow Notion to connect to the network before this source can sync again.");
  await capture("source-paused");
  await page.goto(`${base}/sources/${added.name}`);
  await expect(page.getByText("Allow Notion to connect to the network before this source can sync again.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Sync Now" })).toBeDisabled();
  await api("remove_source", { source: added.name });
  await api("drop_space", { space: "notion-network-test" }).catch(() => {});
});

test("saved filters follow changing tags or keep only the files they were saved with", async () => {
  const tag = "cover-story";
  const keep = "getting-started · cover-story";
  const fixed = "getting-started · cover-story fixed";
  const welcomePath = "1 Welcome.md";
  const otherPath = "2 Your files.md";
  const welcome = page.locator("a.screen-ftile", { hasText: "1 Welcome.md" });
  const other = page.locator("a.screen-ftile", { hasText: "2 Your files.md" });
  const cardFor = (name) =>
    page
      .locator("a.screen-filter-cover")
      .filter({ has: page.getByText(name, { exact: true }) });
  const applyFilter = async () => {
    await page.locator(".screen-folder-bar").getByRole("button", { name: "Filter", exact: true }).click();
    const filter = page.getByRole("dialog", { name: "Filter files" });
    await filter.getByRole("checkbox", { name: tag, exact: true }).check();
    await filter.getByRole("checkbox", { name: "Favorites only" }).check();
    await filter.getByRole("button", { name: "Done" }).click();
  };

  try {
    await api("edit_tags", {
      space: "getting-started",
      paths: [welcomePath, otherPath],
      add: [tag],
      remove: [],
    });
    await api("set_favorite", { space: "getting-started", paths: [welcomePath], favorite: true });

    await page.goto(`${base}/collections/getting-started`);
    await applyFilter();
    await expect(welcome).toBeVisible();
    await expect(other).toHaveCount(0);
    await page.locator(".screen-folder-bar").getByRole("button", { name: "Filter (2)" }).click();
    await page.getByRole("dialog", { name: "Filter files" }).getByRole("button", { name: /Save as Collection/ }).click();

    let dialog = page.getByRole("dialog", { name: "Save as Collection" });
    await expect(dialog.getByLabel("Collection name")).toHaveValue(keep);
    await expect(dialog.getByRole("radio", { name: /Keep Updated/ })).toBeChecked();
    await expect(dialog).toContainText("1 file. Nothing is copied.");
    await dialog.getByRole("button", { name: "Save" }).click();
    await expect(page.getByRole("heading", { name: keep, level: 1 })).toBeVisible();
    await expect(welcome).toBeVisible();
    await expect(other).toHaveCount(0);
    await expect(page.locator(".screen-lede")).toContainText(
      "From getting-started · Tag: cover-story · Favorites · Keep Updated",
    );
    await page.reload();
    await expect(page.getByRole("heading", { name: keep, level: 1 })).toBeVisible();

    await page.goto(`${base}/collections`);
    await expect(page.getByRole("heading", { name: "Saved filters", exact: true })).toBeVisible();
    let card = cardFor(keep);
    await expect(card).toContainText("Filter");
    await expect(card).toContainText("1 file");
    await expect(card).toContainText("From getting-started · Tag: cover-story · Favorites · Keep Updated");
    await card.click();
    await expect(page.getByRole("heading", { name: keep, level: 1 })).toBeVisible();

    await page.goto(`${base}/collections/getting-started`);
    await applyFilter();
    await page.locator(".screen-folder-bar").getByRole("button", { name: "Filter (2)" }).click();
    await page.getByRole("dialog", { name: "Filter files" }).getByRole("button", { name: /Save as Collection/ }).click();
    dialog = page.getByRole("dialog", { name: "Save as Collection" });
    await dialog.getByLabel("Collection name").fill(fixed);
    await dialog.getByRole("radio", { name: /Only These Files/ }).check();
    await dialog.getByRole("button", { name: "Save" }).click();
    await expect(page.getByRole("heading", { name: fixed, level: 1 })).toBeVisible();
    await expect(welcome).toBeVisible();

    await api("edit_tags", {
      space: "getting-started",
      paths: [welcomePath],
      add: [],
      remove: [tag],
    });
    await page.locator("a.screen-home-back").click();
    await expect(page).toHaveURL(`${base}/collections`);
    await expect(cardFor(keep)).toContainText("0 files");
    await expect(cardFor(fixed)).toContainText("1 file");
    await cardFor(fixed).click();
    await expect(page.getByRole("heading", { name: fixed, level: 1 })).toBeVisible();
    await expect(welcome).toBeVisible();
    await page.locator("a.screen-home-back").click();
    await expect(page).toHaveURL(`${base}/collections`);
    await cardFor(keep).click();
    await expect(page.getByText("No files match this filter.")).toBeVisible();
    await page.getByRole("button", { name: "Edit conditions", exact: true }).click();
    const edit = page.getByRole("dialog", { name: "Edit conditions" });
    await expect(edit.getByLabel("Collection name")).toHaveValue(keep);
    await expect(edit.getByLabel("Collection name")).toHaveAttribute("readonly", "");
    await expect(edit.getByRole("checkbox", { name: tag, exact: true })).toBeChecked();
    await expect(edit.getByRole("checkbox", { name: "Favorites only" })).toBeChecked();
    await expect(edit.getByRole("radio", { name: /Keep Updated/ })).toBeChecked();
    await edit.getByRole("checkbox", { name: tag, exact: true }).uncheck();
    await edit.getByLabel("Add a tag").fill("edited-story");
    await edit.getByRole("button", { name: "Add", exact: true }).click();
    await expect(edit.getByRole("checkbox", { name: "edited-story", exact: true })).toBeChecked();
    await edit.getByRole("button", { name: "Save" }).click();
    await expect(page.getByText("No files match this filter.")).toBeVisible();
    await expect(page.locator(".screen-lede")).toContainText(
      "From getting-started · Tag: edited-story · Favorites · Keep Updated",
    );
    await api("edit_tags", {
      space: "getting-started",
      paths: [welcomePath],
      add: ["edited-story"],
      remove: [],
    });
    await page.reload();
    await expect(welcome).toBeVisible();
    await expect(page.locator(".screen-lede")).toContainText("1 file");
    await page.getByRole("button", { name: "Delete filter", exact: true }).click();
    const confirmation = page.getByRole("dialog", { name: /Delete filter/ });
    await confirmation.getByRole("button", { name: "Delete filter", exact: true }).click();
    await expect(page).toHaveURL(`${base}/collections`);
    await expect(cardFor(keep)).toHaveCount(0);

    await cardFor(fixed).click();
    await expect(welcome).toBeVisible();
    await page.getByRole("button", { name: "Edit conditions", exact: true }).click();
    const fixedEdit = page.getByRole("dialog", { name: "Edit conditions" });
    await expect(fixedEdit.getByRole("radio", { name: /Only These Files/ })).toBeChecked();
    await expect(fixedEdit).toContainText("This collection keeps its existing files, unchanged.");
    await fixedEdit.getByRole("checkbox", { name: tag, exact: true }).uncheck();
    await fixedEdit.getByRole("checkbox", { name: "Favorites only" }).uncheck();
    await fixedEdit.getByRole("button", { name: "Save" }).click();
    await expect(page.getByRole("heading", { name: fixed, level: 1 })).toBeVisible();
    await expect(page.locator(".screen-lede")).toContainText(
      "From getting-started · Only These Files · 1 file",
    );
    await expect(welcome).toBeVisible();
    await expect(other).toHaveCount(0);
    await page.getByRole("button", { name: "Delete filter", exact: true }).click();
    await page.getByRole("dialog", { name: /Delete filter/ }).getByRole("button", { name: "Delete filter", exact: true }).click();
    await expect(page).toHaveURL(`${base}/collections`);
    await expect(page.getByRole("heading", { name: "Saved filters", exact: true })).toHaveCount(0);
  } finally {
    await api("set_favorite", { space: "getting-started", paths: [welcomePath], favorite: false }).catch(() => {});
    await api("edit_tags", {
      space: "getting-started",
      paths: [welcomePath, otherPath],
      add: [],
      remove: [tag, "edited-story"],
    }).catch(() => {});
    for (const name of [keep, fixed]) await api("delete_filter", { name }).catch(() => {});
  }
});
