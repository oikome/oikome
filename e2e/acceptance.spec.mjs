// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { launchAcceptance } from "./acceptance-node.mjs";

test("acceptance opens real content, storages and a shared peer", async ({ page }) => {
  const notionConfigured = Boolean(process.env.OIKOME_TEST_NOTION_TOKEN && process.env.OIKOME_TEST_NOTION_PAGE);
  test.setTimeout(notionConfigured ? 240_000 : 120_000);
  const parent = mkdtempSync(join(tmpdir(), "oikome-acceptance-"));
  const openerBin = join(parent, "opener-bin");
  mkdirSync(openerBin);
  const openerLog = join(parent, "opener.log");
  if (process.platform !== "win32") {
    writeFileSync(
      join(openerBin, process.platform === "darwin" ? "open" : "xdg-open"),
      `#!/bin/sh\nprintf '%s|%s\\n' "$#" "$*" > "${openerLog}"\n`,
      { mode: 0o755 },
    );
  }
  const running = await launchAcceptance({
    root: join(parent, "workspace"),
    env: { PATH: `${openerBin}:${process.env.PATH ?? ""}` },
  });
  const pdfRequests = [];
  page.on("request", (request) => {
    if (/PdfView|pdf\.worker|\/pdf\//.test(request.url())) pdfRequests.push(request.url());
  });
  try {
    await page.goto(running.loginLink);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await page.goto(`${running.base}/collections`);
    await expect(page.locator(".screen-cover")).toHaveCount(notionConfigured ? 9 : 8);
    expect(pdfRequests).toHaveLength(0);
    const mediaCover = page.locator('a.screen-cover[href="/collections/media"]');
    await expect(mediaCover.locator(".screen-file-collage")).toBeVisible();
    await expect(mediaCover.locator(".screen-cover__empty")).toHaveCount(0);
    await expect(mediaCover).toContainText("3 files");
    await expect.poll(() => mediaCover.locator(".screen-svg-thumbnail img").evaluate((image) => image.naturalWidth)).toBe(640);
    const coverVideo = mediaCover.locator(".screen-video-thumbnail video");
    await expect.poll(() => coverVideo.evaluate((element) => element.readyState)).toBeGreaterThan(0);
    await expect.poll(() => coverVideo.evaluate((element) => element.videoWidth)).toBe(480);
    await expect(coverVideo.evaluate((element) => element.paused)).resolves.toBe(true);
    await expect(mediaCover.locator(".screen-audio-thumbnail")).toBeVisible();

    await page.goto(`${running.base}/collections/media`);
    const routeTile = page.locator("a.screen-ftile", { hasText: "route.svg" });
    await expect.poll(() => routeTile.locator(".screen-svg-thumbnail img").evaluate((image) => image.naturalWidth)).toBe(640);
    const videoTile = page.locator("a.screen-ftile", { hasText: "tram.webm" });
    await expect.poll(() => videoTile.locator("video").evaluate((element) => element.videoWidth)).toBe(480);
    await expect(videoTile.locator("video").evaluate((element) => element.paused)).resolves.toBe(true);
    await expect(page.locator("a.screen-ftile", { hasText: "field-recording.wav" }).locator(".screen-audio-thumbnail")).toBeVisible();
    await videoTile.click();
    const viewer = page.getByRole("dialog", { name: "tram.webm" });
    const video = viewer.locator("video");
    await expect.poll(() => video.evaluate((element) => element.readyState)).toBeGreaterThan(1);
    await viewer.getByRole("button", { name: "Close" }).click();
    await page.locator("a.screen-ftile", { hasText: "route.svg" }).click();
    const svg = page.getByRole("dialog", { name: "route.svg" }).locator(".screen-svg-view img");
    await expect.poll(() => svg.evaluate((element) => element.naturalWidth)).toBe(640);

    await page.goto(`${running.base}/collections/content-files`);
    await expect(page.locator(".screen-facts__source")).toHaveCSS("border-bottom-style", "solid");
    await expect(page.locator(".screen-facts__source")).toHaveCSS("white-space", "nowrap");
    const fullSource = realpathSync(join(running.files, "content-files"));
    const sourceRoot = /^\/(?:Users|home)\/[^/]+(?=\/|$)/.test(fullSource) ? "~/" : "/";
    await expect(page.locator(".screen-facts__source .screen-path-value__root")).toHaveText(sourceRoot);
    const sourceTail = page.locator(".screen-facts__source .screen-path-value__tail");
    await expect(sourceTail).toHaveText("files/content-files");
    await expect.poll(() => sourceTail.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
    await expect(page.locator(".screen-facts__source")).toHaveAttribute("title", realpathSync(join(running.files, "content-files")));
    const opened = page.waitForResponse((response) => response.url().endsWith("/api/show_folder"));
    await page.locator(".screen-facts__source").click();
    expect(await (await opened).json()).toEqual({});
    await expect(page.locator("a.screen-ftile", { hasText: "damaged.json" })).toBeVisible();
    const unsafeTile = page.locator("a.screen-ftile", { hasText: "unsafe.svg" });
    await expect(unsafeTile).toBeVisible();
    const unsafeThumbnail = unsafeTile.locator(".screen-svg-thumbnail img");
    await expect(unsafeThumbnail).toHaveAttribute("src", /^blob:/);
    await expect.poll(() => unsafeThumbnail.evaluate((image) => image.naturalWidth)).toBe(320);
    const externalTile = page.locator("a.screen-ftile", { hasText: "External.pdf" });
    const thumbnail = externalTile.locator(".screen-pdf-thumbnail__canvas");
    await expect(thumbnail).toBeVisible();
    await expect
      .poll(() =>
        thumbnail.evaluate((canvas) => {
          const context = canvas.getContext("2d");
          if (!context || !canvas.width || !canvas.height) return false;
          const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
          for (let i = 0; i < pixels.length; i += 4) if (pixels[i] < 100 && pixels[i + 3] > 0) return true;
          return false;
        }),
      )
      .toBe(true);
    await expect(externalTile.locator(".screen-pdf__toolbar")).toHaveCount(0);
    const brokenTile = page.locator("a.screen-ftile", { hasText: "Broken.pdf" });
    await expect(brokenTile.locator(".screen-pdf-thumbnail__canvas")).toHaveCount(0);
    await expect(brokenTile.locator(".screen-pdf-thumbnail .oik-icon")).toBeVisible();
    expect(pdfRequests.length).toBeGreaterThan(0);
    await page.locator("a.screen-ftile", { hasText: "Plain.txt" }).click();
    const plain = page.getByRole("dialog", { name: "Plain.txt" });
    const copyButton = plain.getByRole("button", { name: "Copy", exact: true });
    const editButton = plain.getByRole("button", { name: "Edit", exact: true });
    await expect(editButton).toBeVisible();
    expect((await copyButton.boundingBox()).x).toBeLessThan((await editButton.boundingBox()).x);
    await expect.poll(() => plain.locator(".screen-fileview__actions").evaluate((element) => element.getBoundingClientRect().left > element.parentElement.getBoundingClientRect().width / 2)).toBe(true);
    await page.keyboard.press("Escape");
    for (const name of ["example.ts", "config.yaml"]) {
      await page.locator("a.screen-ftile", { hasText: name }).click();
      const source = page.getByRole("dialog", { name });
      await expect(source.getByRole("button", { name: "Edit", exact: true })).toBeVisible();
      await expect(source.locator(".cm-content")).toBeVisible();
      await page.keyboard.press("Escape");
    }
    await page.locator("a.screen-ftile", { hasText: "rows.csv" }).click();
    const csv = page.getByRole("dialog", { name: "rows.csv" });
    await csv.getByRole("radio", { name: "Source", exact: true }).click();
    await expect(csv.locator(".cm-content")).toContainText("day,category,amount");
    await expect(csv.getByRole("button", { name: "Edit", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await page.locator("a.screen-ftile", { hasText: "Read only.txt" }).click();
    const readOnly = page.getByRole("dialog", { name: "Read only.txt" });
    await readOnly.getByRole("button", { name: "Edit", exact: true }).click();
    await expect(readOnly.getByRole("button", { name: "Save a Copy", exact: true })).toBeVisible();
    await expect(readOnly.getByRole("button", { name: "Save Original", exact: true })).toHaveCount(0);
    await expect(readOnly.getByText("The original is read-only. Save a copy to keep your changes.")).toBeVisible();
    await page.keyboard.press("Escape");
    await page.locator("a.screen-ftile", { hasText: "External.pdf" }).click();
    const pdfViewer = page.getByRole("dialog", { name: "External.pdf" });
    await expect(pdfViewer.locator(".screen-pdf__canvas")).toBeVisible();
    await expect(pdfViewer.locator(".screen-pdf__text")).toContainText("Oikome acceptance document");
    await expect(pdfViewer.locator(".screen-pdf__position").first()).toHaveText("Page 1 of 3");
    await expect(pdfViewer.getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
    await pdfViewer.getByRole("button", { name: "Next page", exact: true }).click();
    await expect(pdfViewer.locator(".screen-pdf__text")).toContainText("A second page");
    await pdfViewer.getByRole("button", { name: "Next page", exact: true }).click();
    await expect(pdfViewer.locator(".screen-pdf__text")).toContainText("中文预览");
    expect(pdfRequests.some((url) => url.includes("/pdf/cmaps/"))).toBe(true);
    await page.setViewportSize({ width: 390, height: 844 });
    await expect.poll(() => pdfViewer.locator(".screen-pdf__canvas").evaluate((canvas) => {
      const frame = canvas.parentElement?.parentElement;
      return canvas.isConnected && frame ? canvas.getBoundingClientRect().width <= frame.clientWidth : false;
    })).toBe(true);
    await page.setViewportSize({ width: 1440, height: 1000 });
    await pdfViewer.getByRole("button", { name: "Zoom in", exact: true }).click();
    await expect(pdfViewer.locator(".screen-pdf__zoom")).toContainText("125%");
    expect(pdfRequests.length).toBeGreaterThan(0);
    await page.keyboard.press("Escape");
    const originalResponse = await page.request.get(`${running.base}/files/original/content-files/External.pdf`, { headers: { Range: "bytes=0-3" } });
    expect(originalResponse.status()).toBe(206);
    expect(originalResponse.headers()["content-security-policy"]).toBe("default-src 'none'");
    expect(await originalResponse.text()).toBe("%PDF");
    await page.locator("a.screen-ftile", { hasText: "Broken.pdf" }).click();
    await expect(page.getByRole("dialog", { name: "Broken.pdf" })).toContainText("This PDF can’t be previewed. Try opening it in its default app.");
    await page.keyboard.press("Escape");
    const pdf = readFileSync(join(running.files, "content-files", "External.pdf"), "utf8");
    expect(pdf).toContain("/Type /Page");
    expect(pdf).toContain("startxref");
    expect(pdf.trimEnd().endsWith("%%EOF")).toBe(true);
    const psd = readFileSync(join(running.files, "content-files", "Portfolio.psd"));
    expect(psd.toString("ascii", 0, 4)).toBe("8BPS");
    expect(psd.readUInt16BE(10)).toBe(3);
    expect(psd.readUInt16BE(38)).toBe(0);

    // Each is files added the way an owner adds them: a household's records
    // on this computer, a reading list in a drive's folder, a folder of a
    // RustFS bucket with its subfolders. A folder keeps its own name.
    for (const [collection, heading, place, file] of [
      ["household", "household", "Local", "readings.csv"],
      ["reading-list", "reading-list", "Drive Sync Folder", "books.csv"],
      ["rustfs-archive", "archive", "RustFS Acceptance", "documents.csv"],
    ]) {
      await page.goto(`${running.base}/collections/${collection}`);
      await expect(page.getByRole("heading", { name: heading, level: 1 })).toBeVisible();
      await expect(page.locator(".screen-facts")).toContainText(place);
      await expect(page.getByText(file, { exact: true }).first()).toBeVisible();
    }
    await page.goto(`${running.base}/collections/household`);
    await expect(page.getByText("spending", { exact: true }).first()).toBeVisible();
    // The energy meter's Iceberg table and the sleep tracker's Lance dataset
    // are one item each, which opens with its rows (a date column among
    // them); its kind is in its Info, as a file's is.
    for (const [item, kind, first] of [["energy-meter", "Iceberg Table", "Oct 1, 2026"], ["sleep.lance", "Lance Dataset", "Nov 1, 2026"]]) {
      await page.getByText(item, { exact: true }).first().click();
      const opened = page.getByRole("dialog", { name: item });
      await expect(opened.getByRole("gridcell", { name: first, exact: true })).toBeVisible();
      await opened.getByRole("button", { name: "Info" }).click();
      await expect(opened.locator(".screen-fileview__facts")).toContainText(kind);
      await page.goto(`${running.base}/collections/household`);
    }
    // Last year's receipts, kept in the bucket, are a folder of it.
    await expect(page.getByText("receipts-2024", { exact: true }).first()).toBeVisible();
    // Data Analysis: the household's table files become its analysis tables
    // (a folder of monthly files read as one), each explored as charts.
    await page.getByRole("radio", { name: "Analysis", exact: true }).click();
    // The view is in the address: reloading the page stays on it.
    await expect(page).toHaveURL(/\?view=analysis$/);
    await page.reload();
    await expect(page.getByRole("radio", { name: "Analysis", exact: true })).toBeChecked();
    // The energy meter's Iceberg table and the sleep tracker's Lance dataset
    // are analysis tables as soon as they are found; the files' tables wait
    // for the owner.
    await expect(page.getByRole("radio", { name: "energy_meter", exact: true })).toBeVisible();
    await expect(page.getByRole("radio", { name: "sleep", exact: true })).toBeVisible();
    await expect(page.getByRole("radio", { name: "power_meter", exact: true })).toBeVisible();
    await expect(page.getByText("7 more can be created")).toBeVisible();
    // The owner chooses which files to analyse; nothing is chosen at first.
    // The utility bills' workbook has a table per sheet, chosen together
    // under it. Last year's receipts folder holds one file, and its table is
    // named after it.
    await page.getByRole("button", { name: "Create Analysis Tables…" }).click();
    const pick = page.getByRole("dialog", { name: "Choose Files to Analyze" });
    await expect(pick.getByText("0 of 7 selected")).toBeVisible();
    await expect(pick.getByRole("button", { name: "Create", exact: true })).toBeDisabled();
    for (const table of ["readings", "receipts", "spending", "steps", "utilities_electricity", "utilities_water", "weather"]) {
      await expect(pick.getByRole("checkbox", { name: table })).not.toBeChecked();
    }
    await pick.getByRole("checkbox", { name: "spending" }).check();
    await pick.getByRole("checkbox", { name: "utilities.xlsx" }).check();
    await expect(pick.getByRole("checkbox", { name: "utilities_water" })).toBeChecked();
    await pick.getByRole("button", { name: "Create 3 Tables" }).click();
    await expect(pick).toHaveCount(0);
    for (const table of ["energy_meter", "sleep", "spending", "utilities_electricity", "utilities_water"]) {
      await expect(page.getByRole("radio", { name: table, exact: true })).toBeVisible();
    }
    for (const table of ["readings", "receipts", "steps", "weather"]) {
      await expect(page.getByRole("radio", { name: table, exact: true })).toHaveCount(0);
    }
    await expect(page.getByText("4 more can be created")).toBeVisible();
    // A file's analysis table can be removed: the table goes, its file
    // stays, and it can be chosen again.
    await page.getByRole("radio", { name: "utilities_water", exact: true }).click();
    await page.getByRole("button", { name: "Remove Analysis Table…" }).click();
    const stop = page.getByRole("dialog", { name: "Remove the analysis table utilities_water?" });
    await expect(stop).toContainText("household.utilities_water");
    await stop.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(page.getByRole("radio", { name: "utilities_water", exact: true })).toHaveCount(0);
    await expect(page.getByText("5 more can be created")).toBeVisible();
    // The workbook's other sheet keeps its table and its name, listed again
    // too; the sheet removed is offered under its own name and made again.
    await page.reload();
    await expect(page.getByRole("radio", { name: "utilities_electricity", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Create Analysis Tables…" }).click();
    const again = page.getByRole("dialog", { name: "Choose Files to Analyze" });
    await again.getByRole("checkbox", { name: "utilities_water" }).check();
    await again.getByRole("button", { name: "Create 1 Table" }).click();
    await expect(again).toHaveCount(0);
    await expect(page.getByRole("radio", { name: "utilities_water", exact: true })).toBeVisible();
    await expect(page.getByRole("radio", { name: "utilities_electricity", exact: true })).toBeVisible();
    await expect(page.getByText("5 more can be created")).toHaveCount(0);
    // A chart is described in the panel beside it (its dimensions along and
    // across, the time first, its metrics, filters) and what is chosen takes effect at once;
    // what it shows is computed by the node. Read as a table, its rows are
    // there to check.
    const panel = page.getByRole("group", { name: "Chart settings" });
    const result = page.locator(".screen-explorer__table");
    const where = page.getByRole("navigation", { name: "Drill path" });
    const chartType = (label) => panel.getByLabel("Chart Type").selectOption({ label });
    // The time is a dimension along the chart (a table's rows), at a grain.
    const time = (column) => panel.getByRole("button", { name: `Grain of ${column}` });
    const grain = async (column, name) => {
      await time(column).click();
      await page.getByRole("menuitemradio", { name, exact: true }).click();
    };
    const add = async (button, column) => {
      await panel.getByRole("button", { name: button }).click();
      await page.getByRole("menuitem", { name: column, exact: true }).click();
    };
    // A click on a group offers what can be done with it: zoom a period in,
    // or break the group down by another column.
    const point = async (text, item) => {
      await result.locator(".screen-explorer__drillable", { hasText: text }).first().click();
      await page.getByRole("menuitem", { name: item, exact: true }).click();
    };
    // This node loads DuckDB's iceberg and lance extensions from the shared
    // folder, so both are read. A table starts with a new chart, nothing
    // chosen: its rows. The time chosen, it is by month.
    for (const [table, kind, month] of [["energy_meter", "Iceberg table", "2026-10"], ["sleep", "Lance dataset", "2026-11"]]) {
      await page.getByRole("radio", { name: table, exact: true }).click();
      await expect(page.locator(".screen-analysis__about")).toContainText(kind);
      // A table starts on its default chart: over its first column of time,
      // by month, as columns; + New Chart is always there for another.
      await expect(page.getByRole("button", { name: "Actions for Default Chart" })).toBeVisible();
      await expect(page.getByRole("button", { name: "New Chart" })).toBeVisible();
      await expect(time(table === "energy_meter" ? "read_on" : "night")).toContainText("Month");
      await expect(panel.getByRole("group", { name: "X-Axis" })).toBeVisible();
      await expect(panel.getByLabel("Chart Type")).toHaveValue("column");
      await expect(page.locator(".screen-explorer__chart canvas")).toBeVisible();
      await chartType("Table");
      await expect(result).toContainText(month);
      if (table === "energy_meter") {
        // A metric is an aggregate function of a column, chosen with what
        // it means; the same column may be totalled more than one way.
        await panel.getByRole("button", { name: "Add Metric" }).click();
        const adding = page.getByRole("dialog", { name: "Add Metric" });
        await adding.getByLabel("Aggregate Function").selectOption({ label: "AVG · Average" });
        await adding.getByLabel("Column").selectOption({ label: "kwh" });
        await expect(adding).toContainText("Will add: AVG(kwh)");
        await adding.getByRole("button", { name: "Add", exact: true }).click();
        await expect(panel.getByRole("group", { name: "Metrics" })).toContainText("AVG(kwh)");
        await expect(result.locator("thead")).toContainText("AVG(kwh)");
        // Fields move as BI tools move them: dragged onto another (before
        // it), or with Alt+↑ and Alt+↓; the table follows.
        const heads = () => result.locator("thead th").allInnerTexts();
        const metricChips = panel.getByRole("group", { name: "Metrics" }).locator(".screen-explorer__chip");
        // Dropped on the upper half of a field, it goes before it, a line
        // showing where while it is dragged; on the lower half of the last, after it.
        await metricChips.nth(1).dragTo(metricChips.nth(0), { targetPosition: { x: 20, y: 4 } });
        await expect.poll(async () => (await heads()).slice(1)).toEqual(["AVG(kwh)", "COUNT(*)"]);
        await metricChips.nth(0).dragTo(metricChips.nth(1), { targetPosition: { x: 20, y: 26 } });
        await expect.poll(async () => (await heads()).slice(1)).toEqual(["COUNT(*)", "AVG(kwh)"]);
        await metricChips.nth(1).dragTo(metricChips.nth(0), { targetPosition: { x: 20, y: 4 } });
        await expect.poll(async () => (await heads()).slice(1)).toEqual(["AVG(kwh)", "COUNT(*)"]);
        await panel.getByRole("button", { name: "How kwh is totalled" }).press("Alt+ArrowDown");
        await expect.poll(async () => (await heads()).slice(1)).toEqual(["COUNT(*)", "AVG(kwh)"]);
        // Time is one dimension seen at a grain: rolled up to the year, then
        // zoomed into a quarter at a time, each zoom a filter on its period
        // that the panel shows; the path above steps back.
        await grain("read_on", "Year");
        await expect(result.locator("tbody tr")).toHaveCount(1);
        await point("2026", "Drill Down to 2026");
        await expect(result.locator("tbody tr")).toHaveCount(4);
        await expect(where).toContainText("2026");
        // The period kept is a filter: its field in the panel, what it keeps in the filter bar.
        await expect(panel.getByRole("group", { name: "Filter Fields" })).toContainText("read_on");
        await expect(page.getByRole("group", { name: "Filters", exact: true })).toContainText("read_on: 2026");
        await point("2026Q4", "Drill Down to 2026Q4");
        await expect(result.locator("tbody")).toContainText("2026-10");
        // Its days are the finest grain, and its other columns are numbers,
        // nothing to drill down by: no row offers a click, no hint says so.
        await point("2026-10", "Drill Down to 2026-10");
        await expect(result.locator("tbody tr").first()).toContainText("2026-10-01");
        await expect(result.locator(".screen-explorer__drillable")).toHaveCount(0);
        await expect(page.getByText("Click an item")).toHaveCount(0);
        await where.getByRole("button", { name: "All" }).click();
        await expect(result.locator("tbody tr")).toHaveCount(1);
      }
      // A dataset is always analysed, and is not copied from here.
      await expect(page.getByRole("button", { name: "Remove Analysis Table…" })).toHaveCount(0);
      await expect(page.getByRole("button", { name: "Copy to Oikome…" })).toHaveCount(0);
    }
    // The household's ledger: two years of it, by month, in time's own
    // order unless ordered by a metric, as BI tools sort an axis.
    await page.getByRole("radio", { name: "spending", exact: true }).click();
    await expect(page.locator(".screen-analysis__about")).toContainText("household.spending");
    await expect(time("date")).toBeVisible();
    await chartType("Table");
    await expect(panel.getByRole("group", { name: "Rows" })).toContainText("date (Month)");
    await expect(result.locator("tbody tr").first()).toContainText("2025-01");
    await expect(result.locator("tbody tr").last()).toContainText("2026-11");
    // No order of one's own: in time's own order.
    const order = panel.getByRole("group", { name: "Order" });
    await expect(order).toContainText("By Time");
    const filterBar = page.getByRole("group", { name: "Filters", exact: true });
    // Compared as Quick BI compares (同环比): by the month, the month before
    // or the same month last year, each saying what it is compared with;
    // shown as the difference as a share unless chosen otherwise. The twelve
    // months of 2025 have no month a year before, and the chart says so.
    await panel.getByRole("button", { name: "Number of Rows" }).click();
    await expect(page.getByRole("menuitemradio", { name: /^Month over Month/ })).toContainText("vs. the month before");
    await expect(page.getByRole("menuitemradio", { name: /^Same Day Last Week/ })).toHaveCount(0);
    await page.getByRole("menuitemradio", { name: /^Same Month Last Year/ }).click();
    await expect(result.locator("thead")).toContainText("COUNT(*) (Same Month Last Year - % Difference)");
    await expect(page.locator(".screen-explorer__missing")).toContainText("12 months have no data from the same month last year to compare with.");
    // Then its value, the same month last year's own count.
    await panel.getByRole("button", { name: "Number of Rows" }).click();
    await page.getByRole("menuitemradio", { name: /^Value/ }).click();
    await expect(result.locator("thead")).toContainText("COUNT(*) (Same Month Last Year - Value)");
    await expect(result.locator("tbody tr").first().locator("td").last()).toHaveText("–");
    await expect(result.locator("tbody tr").last().locator("td").last()).not.toHaveText("–");
    await panel.getByRole("button", { name: "Number of Rows" }).click();
    await page.getByRole("menuitemradio", { name: "None" }).click();
    await expect(result.locator("thead")).not.toContainText("Same Month Last Year");
    await expect(page.locator(".screen-explorer__missing")).toHaveCount(0);
    // The months ordered by how many rows each has, the top five kept; then
    // back in time's own order, all of them.
    const firstTwo = async () => {
      const cells = result.locator("tbody tr td:last-child");
      return [Number(await cells.nth(0).innerText()), Number(await cells.nth(1).innerText())];
    };
    // An order of its own, as BI tools have one: what by, then which way
    // (a metric starts largest first).
    await add("Add Sort", "COUNT(*)");
    await expect(order.getByLabel("Direction")).toHaveValue("desc");
    // Ten of them, then a number of one's own; 1000, as at first, is chosen.
    await expect(panel.getByLabel("Row Limit", { exact: true })).toHaveValue("1000");
    await panel.getByLabel("Row Limit", { exact: true }).selectOption({ label: "10" });
    await expect(result.locator("tbody tr")).toHaveCount(10);
    await panel.getByLabel("Row Limit", { exact: true }).selectOption({ label: "Custom" });
    await panel.getByLabel("Custom Row Limit").fill("5");
    await panel.getByLabel("Custom Row Limit").press("Enter");
    await expect(result.locator("tbody tr")).toHaveCount(5);
    const [most, next] = await firstTwo();
    expect(most).toBeGreaterThanOrEqual(next);
    // All of them, however many: no limit at all.
    await panel.getByLabel("Row Limit", { exact: true }).selectOption({ label: "All" });
    await expect(result.locator("tbody tr")).toHaveCount(23);
    await panel.getByLabel("Row Limit", { exact: true }).selectOption({ label: "1000" });
    await order.getByRole("button", { name: "Remove COUNT(*)" }).click();
    await expect(result.locator("tbody tr").first()).toContainText("2025-01");
    // The time's range is a filter: here one of its own, the days chosen
    // from the app's calendar, either end open.
    // In the filter bar above the chart, as Metabase's and Notion's filters
    // are, set in a popover by its pill.
    const timeRange = filterBar.getByRole("button", { name: "Time range of date", exact: true });
    await expect(timeRange).toContainText("All Time");
    await timeRange.click();
    const ownDays = page.getByRole("dialog", { name: "Time range of date" });
    await ownDays.getByLabel("Time Range").selectOption({ label: "Custom Range" });
    const pickDay = async (end, day) => {
      await ownDays.getByRole("button", { name: new RegExp(`^${end} `) }).click();
      // The month and the year chosen at once, as the date pickers of BI tools have them.
      const calendar = page.getByRole("dialog", { name: end });
      await calendar.getByLabel("Year", { exact: true }).selectOption(day.slice(0, 4));
      await calendar.getByLabel("Month", { exact: true }).selectOption(String(Number(day.slice(5, 7)) - 1));
      await calendar.locator(`[data-day="${day}"]`).click();
      await expect(calendar).toHaveCount(0);
    };
    await pickDay("From", "2025-08-01");
    await pickDay("To", "2025-08-31");
    await ownDays.getByRole("button", { name: "Done" }).click();
    await expect(timeRange).toContainText("2025-08-01 to 2025-08-31");
    await expect(result.locator("tbody tr")).toHaveCount(1);
    await expect(result.locator("tbody tr").first()).toContainText("2025-08");
    // The last few months, counted back from the latest date in the data
    // rather than today, as Power BI's relative dates can be; Enter is Done.
    await timeRange.click();
    await ownDays.getByLabel("Time Range").selectOption({ label: "Last N…" });
    await ownDays.getByLabel("Number", { exact: true }).fill("3");
    await ownDays.getByLabel("Unit", { exact: true }).selectOption({ label: "Months" });
    await ownDays.getByRole("checkbox", { name: "Count from the latest date in the data" }).check();
    await ownDays.getByLabel("Number", { exact: true }).press("Enter");
    await expect(ownDays).toHaveCount(0);
    await expect(timeRange).toContainText("date: Last 3 Months (from latest date)");
    await expect(result.locator("tbody tr").last()).toContainText("2026-11");
    await expect.poll(() => result.locator("tbody tr").count()).toBeLessThanOrEqual(4);
    // Taken off the chart, the time's range stays, a filter on its column;
    // put back, it is the time's range again.
    await panel.getByRole("button", { name: "Remove date" }).click();
    await expect(filterBar.getByRole("button", { name: "Filter date" })).toContainText("date: Last 3 Months (from latest date)");
    await add("Add to Rows", "date");
    await expect(timeRange).toContainText("date: Last 3 Months (from latest date)");
    await expect(filterBar.getByRole("button", { name: "Filter date" })).toHaveCount(0);
    await timeRange.click();
    await ownDays.getByLabel("Time Range").selectOption({ label: "All Time" });
    await ownDays.getByRole("button", { name: "Done" }).click();
    await expect(result.locator("tbody tr").first()).toContainText("2025-01");
    await expect(result.locator("tbody tr").last()).toContainText("2026-11");
    // A dimension takes effect at once: every month and category together,
    // ordered by the metric over all of them.
    await add("Add to Rows", "category");
    await expect(result.locator("thead")).toContainText("category");
    await expect.poll(() => result.locator("tbody tr").count()).toBeGreaterThan(23);
    await add("Add Sort", "COUNT(*)");
    await expect.poll(async () => {
      const [most, next] = await firstTwo();
      return most >= next && most > 0;
    }).toBe(true);
    // As columns over time, each category a colour of its own: the same
    // dimension, laid across instead of along.
    await chartType("Column Chart");
    await panel.getByRole("button", { name: "Remove category" }).click();
    await add("Add to Color", "category");
    await expect(panel.getByRole("group", { name: "Color" })).toContainText("category");
    await expect(page.locator(".screen-explorer__chart canvas")).toBeVisible();
    // The chart and its panel on the whole screen, as a video player has it,
    // and back.
    await page.getByRole("button", { name: "Full Screen" }).click();
    await page.getByRole("button", { name: "Exit Full Screen" }).click();
    await expect(page.getByRole("button", { name: "Full Screen" })).toBeVisible();
    // The app's policy is as strict as ever: charts need no script from
    // blob: URLs and no WebAssembly, and neither runs.
    const refused = await page.evaluate(async () => {
      const script = document.createElement("script");
      script.src = URL.createObjectURL(new Blob(["window.ranFromBlob = true"], { type: "text/javascript" }));
      document.head.append(script);
      await new Promise((resolve) => setTimeout(resolve, 300));
      let compiled = true;
      try {
        new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
      } catch {
        compiled = false;
      }
      return { ranFromBlob: window.ranFromBlob === true, compiled, frames: window.frames.length };
    });
    expect(refused).toEqual({ ranFromBlob: false, compiled: false, frames: 0 });
    // A pie has only its slices: what was across joins them.
    await chartType("Pie Chart");
    await expect(panel.getByRole("group", { name: "Color" })).toHaveCount(0);
    await expect(panel.getByRole("group", { name: "Slices" })).toContainText("category");
    await expect(page.locator(".screen-explorer__chart canvas")).toBeVisible();
    // A funnel too: its dimension's values are its stages.
    await chartType("Funnel Chart");
    await expect(panel.getByRole("group", { name: "Color" })).toHaveCount(0);
    await expect(panel.getByRole("group", { name: "Stages" })).toContainText("category");
    await expect(page.locator(".screen-explorer__chart canvas")).toBeVisible();
    // A group broken down: its month and category kept as filters, grouped
    // by another column instead; and again. The path steps back.
    await chartType("Table");
    await point("Groceries", "Drill Down by subcategory");
    await expect(where).toContainText("Groceries");
    await expect(filterBar.getByRole("button", { name: "Filter category" })).toContainText("category: Groceries");
    await expect(result.locator("thead")).toContainText("subcategory");
    await point("Supermarket", "Drill Down by merchant");
    await expect(result.locator("thead")).toContainText("merchant");
    await where.getByRole("button", { name: "All" }).click();
    await expect(result.locator("thead")).toContainText("category");
    await page.getByRole("button", { name: "Discard Changes" }).click();
    await expect(panel.getByLabel("Chart Type")).toHaveValue("column");
    // A chart of one's own, Untitled until it is saved: without the time,
    // members as columns, filtered by ticked values and by a range, ordered, the top
    // groups picked by their own totals.
    await page.getByRole("button", { name: "New Chart" }).click();
    await expect(page.locator(".screen-explorer__view--untitled")).toHaveText("Untitled");
    await panel.getByRole("button", { name: "Remove date" }).click();
    await chartType("Table");
    await add("Add to Rows", "category");
    await add("Add to Columns", "member");
    await expect(result.locator("thead")).toContainText("Rosh");
    await add("Add Filter", "city");
    const ticking = page.getByRole("dialog", { name: "Filter city" });
    await ticking.getByRole("checkbox", { name: "Porto" }).check();
    await ticking.getByRole("button", { name: "Done" }).click();
    await expect(result.locator("tbody")).toContainText("Eating out");
    await expect(result.locator("tbody")).not.toContainText("Utilities");
    // A filter added and cancelled is not added.
    await add("Add Filter", "subcategory");
    await page.getByRole("dialog", { name: "Filter subcategory" }).getByRole("button", { name: "Cancel" }).click();
    await expect(panel.getByRole("group", { name: "Filter Fields" })).not.toContainText("subcategory");
    await expect(filterBar.getByRole("button", { name: "Filter subcategory" })).toHaveCount(0);
    await add("Add Filter", "amount");
    const ranging = page.getByRole("dialog", { name: "Filter amount" });
    // A number's condition by its symbol, as Notion and Airtable write one;
    // what is not a number is said, and not taken.
    await ranging.getByLabel("Condition").selectOption({ label: ">" });
    await ranging.getByLabel("Value").fill("one");
    await expect(ranging).toContainText("Enter a number, such as 1200 or -3.5.");
    await expect(ranging.getByRole("button", { name: "Done" })).toBeDisabled();
    await ranging.getByLabel("Value").fill("1");
    await ranging.getByLabel("Value").press("Enter");
    await expect(ranging).toHaveCount(0);
    // Any condition, as BI tools ask for one: merchants whose name contains
    // some text, whatever its case; then the groups by a metric's total.
    await add("Add Filter", "merchant");
    const naming = page.getByRole("dialog", { name: "Filter merchant" });
    await naming.getByLabel("Condition").selectOption({ label: "Contains" });
    await naming.getByLabel("Text").fill("CANTINHO");
    await naming.getByRole("button", { name: "Done" }).click();
    await expect(filterBar.getByRole("button", { name: "Filter merchant" })).toContainText("merchant: Contains “CANTINHO”");
    await expect(filterBar.getByRole("button", { name: "Filter amount" })).toContainText("amount > 1");
    await expect(result.locator("tbody")).toContainText("Eating out");
    await expect(result.locator("tbody")).not.toContainText("Leisure");
    await add("Add Filter", "COUNT(*)");
    const counting = page.getByRole("dialog", { name: "Filter COUNT(*)" });
    await expect(counting.getByLabel("Condition")).toHaveValue("ge");
    await counting.getByLabel("Value").fill("100");
    await counting.getByRole("button", { name: "Done" }).click();
    await expect(page.getByText("No rows match.")).toBeVisible();
    await panel.getByRole("button", { name: "Remove COUNT(*)" }).click();
    await panel.getByRole("button", { name: "Remove merchant" }).click();
    await expect(result.locator("tbody")).toContainText("Leisure");
    // A metric shown another way, as Excel's Show Values As has it: each
    // member's share of its category's total, as a percentage; then cleared.
    await panel.getByRole("button", { name: "Number of Rows" }).click();
    await page.getByRole("menuitemradio", { name: "% of Row Total" }).click();
    await expect(result.locator("thead")).toContainText("COUNT(*) (% of Row Total)");
    await expect(result.locator("tbody")).toContainText("%");
    await panel.getByRole("button", { name: "Number of Rows" }).click();
    await page.getByRole("menuitemradio", { name: "None" }).click();
    await expect(result.locator("thead")).not.toContainText("% of Row Total");
    await add("Add Sort", "COUNT(*)");
    await panel.getByLabel("Row Limit", { exact: true }).selectOption({ label: "Custom" });
    await panel.getByLabel("Custom Row Limit").fill("5");
    await panel.getByLabel("Custom Row Limit").press("Enter");
    await expect.poll(() => result.locator("tbody tr").count()).toBeLessThanOrEqual(5);
    // The query that ran is there to read, its values bound, not written in.
    await page.getByRole("button", { name: "Show SQL" }).click();
    const query = page.getByRole("dialog", { name: "DuckDB Query" });
    await expect(query.locator(".screen-explorer__sql")).toContainText("WITH top AS");
    await expect(query.locator(".screen-explorer__sql")).not.toContainText("Porto");
    await expect(query.locator(".screen-explorer__params")).toContainText("'Porto'");
    await query.getByRole("button", { name: "Done" }).click();
    // A new chart is named the first time it is saved.
    await page.getByRole("button", { name: "Save…" }).click();
    const saving = page.getByRole("dialog", { name: "Save Chart" });
    await saving.getByLabel("Chart name").fill("Porto trip");
    await saving.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("button", { name: "Actions for Porto trip" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
    // Saved again, it is kept where it is, with nothing to name or choose.
    await chartType("Column Chart");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
    await expect(page.getByRole("dialog")).toHaveCount(0);
    // Reloading the page finds the saved chart as it was kept.
    await page.reload();
    await page.getByRole("radio", { name: "spending", exact: true }).click();
    await page.getByRole("button", { name: "Porto trip", exact: true }).click();
    await expect(panel.getByLabel("Chart Type")).toHaveValue("column");
    await expect(filterBar.getByRole("button", { name: "Filter city" })).toContainText("city: Porto");
    // Kept as it was set: > is not read back as ≥.
    await expect(filterBar.getByRole("button", { name: "Filter amount" })).toContainText("amount > 1");
    await page.getByRole("button", { name: "Actions for Porto trip" }).click();
    await page.getByRole("menuitem", { name: "Remove Chart…" }).click();
    await page.getByRole("dialog", { name: "Remove the chart Porto trip?" }).getByRole("button", { name: "Remove", exact: true }).click();
    await expect(page.getByRole("button", { name: "Actions for Porto trip" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Actions for Default Chart" })).toBeVisible();
    // The chart a table starts with is an ordinary one: removed, the table
    // has none, says so, and stays so.
    await page.getByRole("button", { name: "Actions for Default Chart" }).click();
    await page.getByRole("menuitem", { name: "Remove Chart…" }).click();
    await page.getByRole("dialog", { name: "Remove the chart Default Chart?" }).getByRole("button", { name: "Remove", exact: true }).click();
    await expect(page.getByText("This table has no charts yet.")).toBeVisible();
    await page.reload();
    await page.getByRole("radio", { name: "spending", exact: true }).click();
    await expect(page.getByText("This table has no charts yet.")).toBeVisible();
    // A smart plug's readings, as another program wrote them to Iceberg: each
    // column read as its own type, the timestamp's periods to the second.
    await page.getByRole("radio", { name: "power_meter", exact: true }).click();
    for (const [column, type] of [["read_at", "timestamp"], ["circuit", "text"], ["watts", "integer"], ["kwh", "number"], ["price", "decimal"], ["peak", "boolean"]]) {
      await expect(page.getByLabel(`Type of ${column}`)).toHaveValue(type);
    }
    await page.getByRole("radio", { name: "spending", exact: true }).click();
    // A column's type can be changed: charts read it so; back as DuckDB read it.
    const itemsType = page.getByLabel("Type of items");
    await expect(itemsType).toHaveValue("integer");
    // Only what it can become: a number is no date.
    await expect(itemsType.locator("option", { hasText: "Date" })).toHaveCount(0);
    await itemsType.selectOption({ label: "String" });
    await expect(page.getByText("BIGINT to VARCHAR")).toBeVisible();
    await itemsType.selectOption({ label: "Integer" });
    await expect(page.getByText("BIGINT to VARCHAR")).toHaveCount(0);
    // A decimal's size: its digits in all and after the point, typed; a size
    // its values do not fit (rent is 950.00) is refused and put back.
    const amountType = page.getByLabel("Type of amount");
    await amountType.selectOption({ label: "Decimal" });
    await expect(page.getByText("DOUBLE to DECIMAL(18, 2)")).toBeVisible();
    const precision = page.getByLabel("Precision of amount");
    await precision.fill("12");
    await precision.press("Enter");
    await expect(page.getByText("DOUBLE to DECIMAL(12, 2)")).toBeVisible();
    await precision.fill("3");
    await precision.press("Enter");
    await expect(page.getByText("Some values of amount do not fit DECIMAL(3, 2).")).toBeVisible();
    await expect(precision).toHaveValue("12");
    await amountType.selectOption({ label: "Double" });
    await expect(page.getByText("DOUBLE to DECIMAL(12, 2)")).toHaveCount(0);
    // The trams taken, an Iceberg table in the bucket, are one item of the
    // archive, not its files.
    await page.goto(`${running.base}/collections/rustfs-archive`);
    await expect(page.getByText("transit", { exact: true }).first()).toBeVisible();
    await expect(page.getByText("metadata", { exact: true })).toHaveCount(0);
    await page.goto(`${running.base}/collections/notes`);
    await expect(page.getByText("Lisbon, slowly").first()).toBeVisible();
    // The project's own documents, as a knowledge base: the agent protocol
    // at the top and the design documents in their folder, read in full.
    await page.goto(`${running.base}/collections/oikome-docs`);
    await expect(page.locator("a.screen-ftile", { hasText: "AGENTS.md" })).toBeVisible();
    await page.locator(".screen-cover--button", { hasText: "docs" }).click();
    await page.locator("a.screen-ftile").filter({ has: page.getByTitle("architecture.md", { exact: true }) }).click();
    const architecture = page.getByRole("dialog", { name: "architecture.md" });
    await expect(architecture.getByRole("heading", { name: "Oikome — Architecture" })).toBeVisible();
    await page.keyboard.press("Escape");
    await page.goto(`${running.base}/collections/photos`);
    await expect(page.locator(".screen-facts")).toContainText("NAS Mounted Folder");
    await page.locator("a.screen-ftile", { hasText: "Tram 28E.jpg" }).click();
    const photo = page.getByRole("dialog", { name: "Tram 28E.jpg" }).locator("img").first();
    await expect.poll(() => photo.evaluate((element) => element.naturalWidth)).toBeGreaterThan(512);
    await page.keyboard.press("Escape");
    // A camera's RAW file: an installed preview plugin, run in the sandbox, shows
    // the picture stored in it, as its thumbnail and when opened, and says so.
    const rawTile = page.locator("a.screen-ftile", { hasText: "DSC_0042.NEF" });
    await expect.poll(() => rawTile.locator("img").first().evaluate((element) => element.naturalWidth)).toBeGreaterThan(0);
    await rawTile.click();
    const rawFile = page.getByRole("dialog", { name: "DSC_0042.NEF" });
    await expect.poll(() => rawFile.locator("img").first().evaluate((element) => element.naturalWidth)).toBeGreaterThan(512);
    await rawFile.getByRole("button", { name: "Info" }).click();
    await expect(rawFile.locator(".screen-fileview__facts")).toContainText("shown by Stored Picture");
    await expect(rawFile.locator(".screen-fileview__facts")).toContainText("RAW Image");
    await page.keyboard.press("Escape");
    await page.goto(`${running.base}/collections/rustfs-archive`);
    await expect(page.getByText("scans", { exact: true }).first()).toBeVisible();
    await expect(page.getByText("tickets", { exact: true }).first()).toBeVisible();
    // Backups go to a folder standing for an external disk; one was made.
    await page.goto(`${running.base}/settings`);
    const backup = page.locator(".oik-group").filter({ has: page.getByText("Backup", { exact: true }) });
    await expect(backup.getByText("backup-disk", { exact: false }).first()).toBeVisible();
    await expect(backup.getByText("Done", { exact: true }).first()).toBeVisible();
    await expect(backup.getByRole("button", { name: "Back Up Now" })).toBeVisible();
    await page.goto(`${running.base}/sharing`);
    await expect(page.getByText("Acceptance Peer").first()).toBeVisible();

    await page.goto(running.peerLoginLink);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await page.goto(`${running.peerBase}/collections/photos-from-acceptance`);
    await expect(page.getByRole("heading", { name: "photos-from-acceptance", level: 1 })).toBeVisible();
    await expect(page.locator(".screen-facts")).toContainText("Oikome Acceptance");
    await expect(page.locator(".screen-facts")).toContainText("View live");

    if (notionConfigured) {
      await page.goto(`${running.base}/sources`);
      const notionRow = page.locator("tbody tr", { hasText: "Notion" }).first();
      await expect(notionRow).toBeVisible();
      await expect(notionRow).toContainText(/\d+ pages?/);
      await notionRow.locator("a.screen-source__name").click();
      await expect(page.getByRole("heading", { name: "Notion", level: 1 })).toBeVisible();
      await expect(page.locator(".screen-facts")).not.toContainText("notion / notion");
      await expect(page.getByRole("button", { name: "Change Pages…" })).toBeVisible();
      await expect(page.getByRole("button", { name: "Update API Token…" })).toBeVisible();
      await page.getByRole("button", { name: "Change Pages…" }).click();
      const picker = page.getByRole("dialog", { name: "Change Pages…" });
      await expect(picker.getByRole("checkbox").first()).toBeVisible({ timeout: 30_000 });
      await picker.getByRole("button", { name: "Cancel" }).click();
      await page.getByRole("button", { name: "Update API Token…" }).click();
      await expect(page.getByLabel("Internal connection API token")).toBeVisible();
      await page.getByRole("button", { name: "Cancel" }).click();
      await page.getByRole("button", { name: "Sync Now" }).click();
      await expect(page.locator(".screen-facts")).toContainText("Up to date", { timeout: 120_000 });
      await page.goto(`${running.base}/collections/Notion`);
      const notionFile = page.locator('a.screen-ftile[href*="item="]').first();
      await expect(notionFile).toBeVisible();
      await notionFile.click();
      const notionViewer = page.getByRole("dialog");
      await expect(notionViewer).toBeVisible();
      await expect(notionViewer.getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
      await notionViewer.getByRole("button", { name: "Info" }).click();
      await expect(notionViewer).toContainText("From Notion");
    }
  } finally {
    await running.stop();
    rmSync(parent, { recursive: true, force: true });
  }
});

test("first run really starts empty and creates the ordinary examples through the UI", async ({ page }) => {
  test.setTimeout(120_000);
  const parent = mkdtempSync(join(tmpdir(), "oikome-acceptance-first-"));
  const running = await launchAcceptance({ root: join(parent, "first"), firstRun: true });
  try {
    await page.goto(running.loginLink);
    await expect(page.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
    await page.getByLabel("Name", { exact: true }).fill("Acceptance First Run");
    await page.getByRole("button", { name: "Continue" }).click();
    // Continue adds the examples and reads their folders, which a debug node
    // on a shared CI runner takes longer than expect's 5 seconds to do.
    await expect(page.getByRole("heading", { name: "Save Your Recovery Key" })).toBeVisible({
      timeout: 30_000,
    });
    await page.getByLabel("I've stored it somewhere safe").check();
    await page.getByRole("button", { name: "Continue" }).click();
    await page.getByRole("button", { name: "Get Started" }).click();
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await page.goto(`${running.base}/collections`);
    await expect(page.locator(".screen-cover")).toHaveCount(4);
  } finally {
    await running.stop();
    rmSync(parent, { recursive: true, force: true });
  }
});

test("restarting is clean and an unmarked directory is never replaced", async ({ page }) => {
  test.setTimeout(120_000);
  const parent = mkdtempSync(join(tmpdir(), "oikome-acceptance-repeat-"));
  const root = join(parent, "acceptance");
  try {
    for (let visit = 0; visit < 2; visit++) {
      const running = await launchAcceptance({ root, firstRun: true });
      try {
        await page.goto(running.loginLink);
        await expect(page.getByRole("heading", { name: "Welcome to Oikome" })).toBeVisible();
      } finally {
        await running.stop();
      }
    }
    const personal = join(parent, "personal");
    mkdirSync(personal);
    writeFileSync(join(personal, "keep.txt"), "do not replace");
    await expect(launchAcceptance({ root: personal, firstRun: true })).rejects.toThrow("refusing to replace it");
    expect(readFileSync(join(personal, "keep.txt"), "utf8")).toBe("do not replace");
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});
