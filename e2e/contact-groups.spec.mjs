// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

// Contact groups (#38) in the web app, against real data centers: Home, and
// Ben's, served here, which Home's invites reach; Carol's and the
// neighbours' aren't, so theirs don't arrive. A group is made from contacts
// ticked, never more than it holds; sharing with it gives each member a share
// of their own, sent once; putting people in or taking them out asks about
// its shares; and Activity follows the group. No fake data: everything goes
// through the nodes.

import { spawn } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { BIN, ENV, oikome } from "./node.mjs";

const WEB_ROOT = fileURLToPath(new URL("../apps/web/dist", import.meta.url));

test.describe.configure({ mode: "serial", timeout: 120_000 });

const roots = [];
const children = [];
let home;
let ben;

/** A did:key of a fresh Ed25519 key: multicodec 0xed01, base58btc, "z". */
function freshDid() {
  const ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
  const raw = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const bytes = Buffer.concat([Buffer.from([0xed, 0x01]), raw]);
  let n = BigInt(`0x${bytes.toString("hex")}`);
  let out = "";
  while (n > 0n) {
    out = ALPHABET[Number(n % 58n)] + out;
    n /= 58n;
  }
  return `did:key:z${out}`;
}

/** Serve a data center with its web app in a new temporary root. */
async function serveWeb(name, extra = []) {
  const root = mkdtempSync(join(tmpdir(), `oikome-groups-${name}-`));
  roots.push(root);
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
    { stdio: ["ignore", "inherit", "inherit"], env: ENV },
  );
  children.push(child);
  for (let i = 0; !existsSync(join(root, ".oikome", "web", "login")); i++) {
    if (i === 300 || child.exitCode !== null) throw new Error(`${name}'s data center did not start its web app`);
    await new Promise((r) => setTimeout(r, 100));
  }
  return root;
}

/** The port a data center listens on for peers, once it has written it. */
async function p2pPort(root) {
  const file = join(root, ".oikome", "p2p.json");
  for (let i = 0; !existsSync(file); i++) {
    if (i === 200) throw new Error("the data center wrote no p2p.json");
    await new Promise((r) => setTimeout(r, 100));
  }
  return JSON.parse(readFileSync(file, "utf8")).port;
}

/** A page logged in to the data center at `root`, past its first run, named `name`. */
async function open(browser, root, name) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  page.on("pageerror", (e) => console.error(`[${name} page] ${e.message}`));
  const link = readFileSync(join(root, ".oikome", "web", "login"), "utf8").trim();
  await page.goto(link);
  await expect(page.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
  const node = { root, page, base: new URL(link).origin, did: oikome(root, "identity").trim() };
  await call(node, "rename_node", { name });
  await call(node, "confirm_recovery_key");
  return node;
}

/** Call the data center's API from its page, failing on an error; its JSON answer, if any. */
async function call(node, op, body = {}) {
  const [status, json, text] = await node.page.evaluate(
    async ([op, body]) => {
      const response = await fetch(`/api/${op}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      });
      const json = (response.headers.get("content-type") ?? "").includes("application/json");
      return [response.status, json, json ? await response.text() : ""];
    },
    [op, body],
  );
  if (status >= 400) throw new Error(`${op}: ${status} ${text}`);
  return json && text ? JSON.parse(text) : undefined;
}

/** Whether Ben can read Home's notes: rows, or a refusal. */
const benReads = () =>
  call(ben, "run_sql", { sql: "SELECT * FROM notes.memos" }).then(
    () => "read",
    () => "refused",
  );

test.beforeAll(async ({ browser }) => {
  // Ben's data center, served here; Home dials it.
  const benRoot = await serveWeb("ben");
  const homeRoot = await serveWeb("home", ["--dial", `/ip4/127.0.0.1/tcp/${await p2pPort(benRoot)}`]);
  ben = await open(browser, benRoot, "Ben's");
  home = await open(browser, homeRoot, "Home");
  // Ben has Home as a contact, so its invites are delivered to him.
  await call(ben, "add_contact", { did: home.did, name: "Home" });
  // 201 contacts, one more than a group holds: Ben, Carol, 199 neighbours.
  await call(home, "add_contact", { did: ben.did, name: "Ben" });
  await call(home, "add_contact", { did: freshDid(), name: "Carol" });
  for (let i = 1; i <= 199; i++) {
    await call(home, "add_contact", { did: freshDid(), name: `Neighbor ${String(i).padStart(3, "0")}` });
  }
  await call(home, "create_space", { name: "notes" });
  await call(home, "run_sql", {
    sql: "CREATE TABLE notes.memos (body VARCHAR); INSERT INTO notes.memos VALUES ('buy milk'), ('call mum')",
  });
});

test.afterAll(async () => {
  for (const child of children) child.kill();
  for (let i = 0; i < 50 && children.some((c) => c.exitCode === null && c.signalCode === null); i++) {
    await new Promise((r) => setTimeout(r, 100));
  }
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

test("a group is made from the contacts ticked, Select All too, and holds no more than 200", async () => {
  const page = home.page;
  await page.goto(`${home.base}/sharing`);
  const chips = page.getByRole("group", { name: "Groups" });
  await chips.getByRole("button", { name: "New Group" }).click();
  const dialog = page.getByRole("dialog", { name: "New Group" });
  const all = dialog.getByRole("checkbox", { name: "Select All" });
  const create = dialog.getByRole("button", { name: "Create" });
  await dialog.getByLabel("Name").fill("Street");

  // All 201 can be ticked; Create waits, saying how many to untick.
  await all.check();
  await expect(dialog).toContainText("201 selected");
  await expect(dialog).toContainText("A group holds up to 200 people. Untick 1 to continue.");
  await expect(create).toBeDisabled();
  await dialog.getByRole("checkbox", { name: "Ben" }).uncheck();
  await expect(dialog).toContainText("200 selected");
  await expect(dialog).not.toContainText("Untick");
  await expect(all).toHaveJSProperty("indeterminate", true);

  // Select All while searching ticks only those that match; Clear Selection
  // clears them all, the hidden ones too.
  await dialog.getByRole("button", { name: "Clear Selection" }).click();
  await expect(dialog).toContainText("0 selected");
  await dialog.getByLabel("Search people").fill("Neighbor 00");
  await all.check();
  await expect(dialog).toContainText("9 selected");
  await dialog.getByLabel("Search people").fill("");
  await expect(all).toHaveJSProperty("indeterminate", true);
  await create.click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".oik-toasts")).toContainText("Created Street.");
  await expect(chips.getByRole("button", { name: "Street, 9 people" })).toBeVisible();

  // Family: Ben and Carol, ticked one by one, then renamed.
  await chips.getByRole("button", { name: "New Group" }).click();
  await dialog.getByLabel("Name").fill("Fam");
  await dialog.getByRole("checkbox", { name: "Ben" }).check();
  await dialog.getByRole("checkbox", { name: "Carol" }).check();
  await create.click();
  await chips.getByRole("button", { name: "Fam, 2 people" }).click();
  await page.getByRole("button", { name: "More actions for Fam" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  const renaming = page.getByRole("dialog", { name: "Rename Fam" });
  await renaming.getByLabel("Name").fill("Family");
  await renaming.getByRole("button", { name: "Save" }).click();
  await expect(chips.getByRole("button", { name: "Family, 2 people" })).toBeVisible();
  // Chosen, the card lists only its members.
  const card = page.locator("section.oik-group", { has: chips });
  await expect(card.getByText("Ben", { exact: true })).toBeVisible();
  await expect(card.getByText("Carol", { exact: true })).toBeVisible();
  await expect(card.getByText("Neighbor 001", { exact: true })).toHaveCount(0);
});

test("sharing with a group gives each member a share of their own, sent once", async () => {
  const page = home.page;
  await page.goto(`${home.base}/sharing`);
  await page.getByRole("button", { name: "New Share" }).click();
  const share = page.getByRole("dialog", { name: "New Share" });
  await share.getByLabel("Collection").selectOption("notes");
  // With lists groups first; Family is found by its name.
  const withBox = share.getByRole("combobox", { name: "With" });
  await withBox.fill("Fam");
  await page.getByRole("option", { name: /Family/ }).click();
  await page.getByRole("button", { name: "Share notes with Family" }).click();
  const reach = page.getByRole("dialog", { name: "Let people reach this computer from outside your network?" });
  const done = page.getByRole("dialog", { name: "Shared with Family" });
  await reach.getByRole("button", { name: "Deny" }).click();
  // Ben's arrived; Carol's couldn't, and hers is taken back.
  await expect(done).toContainText("1 person has the invite in their Oikome.", { timeout: 30_000 });
  await expect(done).toContainText("1 person couldn't be reached");
  await done.getByRole("button", { name: "Done" }).click();

  // Ben accepts and reads it.
  const { invites } = await call(ben, "list_invites", {});
  expect(invites).toHaveLength(1);
  await call(ben, "accept_invite", { id: invites[0].id });
  await expect.poll(benReads).toBe("read");

  // Shared by You: one row for the group, opened to its members.
  await page.reload();
  const toggle = page.getByRole("button", { name: /^Family \(2\)/ });
  await expect(page.getByText("1 of 2 accepted")).toBeVisible();
  await toggle.click();
  const members = page.locator(".screen-group-members");
  await expect(members.locator("li", { hasText: "Ben" })).toContainText("Accepted");
  await expect(members.locator("li", { hasText: "Carol" })).toContainText("Not delivered");
  await expect(page.getByRole("button", { name: "Stop Sharing: notes, Ben" })).toBeVisible();

  // Share Again gives Carol a share of her own: the code to send her.
  await page.getByRole("button", { name: "Share notes again with Carol" }).click();
  await page.getByRole("button", { name: "Share notes with Carol" }).click();
  // Denied before and not remembered, so asked again.
  await reach.getByRole("button", { name: "Deny" }).click();
  await expect(page.getByRole("heading", { name: "Send Carol This Invite Code" })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Done" }).click();

  // Activity of the people in Family: Ben's read.
  await page.goto(`${home.base}/activity`);
  await page.getByRole("radio", { name: "People" }).click();
  await page.getByRole("button", { name: "Group" }).click();
  await page.getByRole("menuitemradio", { name: "Family" }).click();
  await expect(page.locator("main")).toContainText("Ben");
});

test("putting people in a group or taking them out asks about its shares", async () => {
  const page = home.page;
  await page.goto(`${home.base}/sharing`);
  const chips = page.getByRole("group", { name: "Groups" });
  await chips.getByRole("button", { name: "Family, 2 people" }).click();

  // Neighbor 001 joins and is given Family's share too, sent once.
  await page.getByRole("button", { name: "Add People" }).click();
  const adding = page.getByRole("dialog", { name: "Add People to Family" });
  await adding.getByLabel("Search people").fill("Neighbor 001");
  await adding.getByRole("checkbox", { name: "Neighbor 001" }).check();
  await adding.getByRole("button", { name: "Add", exact: true }).click();
  const too = page.getByRole("dialog", { name: "Share with Neighbor 001 Too?" });
  await expect(too).toContainText("They will get what you share with Family: notes.");
  await too.getByRole("button", { name: "Share", exact: true }).click();
  await expect(too).toHaveCount(0);
  await expect(chips.getByRole("button", { name: "Family, 3 people" })).toBeVisible();
  await page.getByRole("button", { name: /^Family \(3\)/ }).click();
  const members = page.locator(".screen-group-members");
  await expect(members.locator("li", { hasText: "Neighbor 001" })).toContainText("Not delivered", { timeout: 30_000 });

  // Ben leaves; what he has through Family stops, as chosen by default.
  await page.getByRole("button", { name: "More actions for Ben" }).click();
  await page.getByRole("menuitem", { name: "Remove from Family" }).click();
  const removing = page.getByRole("dialog", { name: "Remove Ben from Family?" });
  await expect(removing).toContainText("Ben has 1 share through Family: notes.");
  await expect(removing.getByRole("radio", { name: "Stop them" })).toBeChecked();
  await removing.getByRole("button", { name: "Remove" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Removed Ben from Family.");
  await expect(members.locator("li", { hasText: "Ben" })).toContainText("Stopped");
  await expect.poll(benReads).toBe("refused");

  // Family goes, no one holding its share any more; its people stay
  // contacts, and its share, ended, is still listed under its name.
  await page.getByRole("button", { name: "More actions for Family" }).click();
  await page.getByRole("menuitem", { name: "Delete Group" }).click();
  await page.getByRole("dialog", { name: "Delete Family?" }).getByRole("button", { name: "Delete" }).click();
  await expect(page.locator(".oik-toasts")).toContainText("Deleted Family.");
  await expect(chips.getByRole("button", { name: /^Family,/ })).toHaveCount(0);
  const ended = page.locator("tr", { has: page.getByRole("button", { name: /^Family \(3\)/ }) });
  await expect(ended).toContainText("Ended");
  await expect(page.getByRole("button", { name: "Stop Sharing: notes, Family" })).toHaveCount(0);
  await expect(chips.getByRole("button", { name: "All, 201 people" })).toBeVisible();
});
