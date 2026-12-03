// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { launchAcceptance } from "./acceptance-node.mjs";

// The phone's Rust client (crates/oikome-device/examples/phone_check.rs),
// built once before the test so the pairing QR does not expire while it
// compiles. It shares the workspace's target directory with the oikome binary.
const REPO = fileURLToPath(new URL("..", import.meta.url));
const TARGET = resolve(REPO, process.env.CARGO_TARGET_DIR ?? "target");
const PHONE_CHECK = join(TARGET, "debug", "examples", "phone_check");

test.beforeAll(() => {
  test.setTimeout(900_000);
  execFileSync("cargo", ["build", "--quiet", "--workspace", "--example", "phone_check"], {
    cwd: REPO,
    env: { ...process.env, CARGO_TARGET_DIR: TARGET },
    stdio: "pipe",
  });
});

test("Sharing pairs and removes a phone through My devices", async ({ page }) => {
  test.setTimeout(240_000);
  const parent = mkdtempSync(join(tmpdir(), "oikome-devices-"));
  // Loopback counts as outside, so the phone's peer-to-peer read is the
  // away-from-home path, as in the server's cross-network tests.
  const running = await launchAcceptance({ root: join(parent, "workspace"), env: { OIKOME_P2P_LOCAL_IS_OUTSIDE: "true" } });
  try {
    await page.goto(running.loginLink);
    // A chart card on Home, which the phone's client reads once paired.
    const api = (op, body = {}) =>
      page.evaluate(async ([op, body]) => {
        const response = await fetch(`/api/${op}`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(body),
        });
        return response.json();
      }, [op, body]);
    await api("build_analysis", { space: "household", tables: ["spending"] });
    const analysis = await api("file_analysis", { space: "household" });
    const spending = analysis.tables.find((table) => table.name === "spending");
    await api("publish_home_chart", { space: "household", table: "spending", id: spending.views[0].id });
    await page.goto(`${running.base}/sharing`);
    await expect(page.getByRole("heading", { name: "My devices" })).toBeVisible();

    const created = page.waitForResponse((response) => response.url().endsWith("/api/create_device_pairing"));
    await page.getByRole("button", { name: "Add a Device" }).click();
    const outside = page.getByRole("dialog", { name: "Let people reach this computer from outside your network?" });
    await outside.getByRole("button", { name: "Allow", exact: true }).click();
    const pairing = await (await created).json();
    expect(pairing.qr).toMatch(/^oikdev1\./);
    expect(pairing.qrSvg).toContain("<svg");
    await expect(page.getByText("Keep this iPhone and the computer on the same Wi-Fi while pairing.")).toBeVisible();
    await expect(page.locator(".screen-device-qr")).toBeVisible();

    const qrFile = join(parent, "pairing.txt");
    writeFileSync(qrFile, pairing.qr);
    // phone_check prints why it failed on stdout; keep it in the error.
    const phone = spawnSync(PHONE_CHECK, [], {
      env: {
        ...process.env,
        OIKOME_PHONE_DIR: join(parent, "phone"),
        OIKOME_PAIRING_QR_FILE: qrFile,
        OIKOME_PHONE_LISTEN: "/ip4/127.0.0.1/tcp/0",
      },
      encoding: "utf8",
      timeout: 60_000,
    });
    const report = phone.stdout ?? "";
    expect(phone.status, report.replace(/^phone-check: .*/m, "phone-check: done")).toBe(0);
    expect(report).toContain('"runSql":"device_operation_not_allowed"');
    await expect(page.getByText("Added Simulator iPhone")).toBeVisible();
    await page.getByRole("button", { name: "Close", exact: true }).click();
    const device = page.locator(".screen-device-row", { hasText: "Simulator iPhone" });
    await expect(device).toBeVisible();
    await device.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(page.getByRole("button", { name: "Remove", exact: true }).last()).toBeVisible();
    await page.getByRole("button", { name: "Remove", exact: true }).last().click();
    await expect(page.getByText("No phone or tablet is paired yet.")).toBeVisible();
  } finally {
    await running.stop();
    rmSync(parent, { recursive: true, force: true });
  }
});
