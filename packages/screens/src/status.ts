// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// What the Status page knows before anyone has looked at it: the live
// conditions that deserve the owner's attention, the six areas they touch,
// and the owner's "ignore until it changes" choices. Everything here is
// read from the node's own lists; there is no separate status API to drift
// from them.

import type {
  BackupInfo,
  BackupItem,
  Device,
  Network,
  NodeClient,
  Plugin,
  SourceSummary,
  StorageSummary,
} from "@oikome/client";
import { ago, bytes, dayAndTime, listNames } from "./format";
import { strings } from "./strings";
import { notifyDesktopStatus } from "./desktop";

export type StatusSeverity = "attention" | "watch";
export type StatusAreaKey = "storage" | "sources" | "backup" | "network" | "plugins" | "devices";

export interface StatusIssue {
  /** Stable while the same thing is wrong; a second failure of the same thing is still the same place. */
  id: string;
  /** The part of its condition that must change before an ignored issue comes back. */
  fingerprint: string;
  severity: StatusSeverity;
  area: StatusAreaKey;
  eyebrow: string;
  title: string;
  detail: string;
  action: string;
  to: string;
  affected: string;
  advice: string;
  lastGood?: string;
  ignored: boolean;
}

export interface StatusArea {
  key: StatusAreaKey;
  label: string;
  value: string;
  note?: string;
  severity?: StatusSeverity;
  to: string;
}

export interface StatusData {
  issues: StatusIssue[];
  areas: StatusArea[];
}

export interface StatusInputs {
  sources: SourceSummary[];
  storages: StorageSummary[];
  backup: BackupInfo;
  plugins: Plugin[];
  devices: Device[];
  network: Network;
  /** Newest first, by the same places as `backup.places`. */
  backups: BackupItem[][];
}

const HOUR = 60 * 60 * 1000;
const DAY = 24 * HOUR;
const GB = 1_000_000_000;

/** Attach the owner's choices and name the records whose issue has gone or changed. */
function withIgnored(issues: StatusIssue[], ignored: { id: string; fingerprint: string }[]): { stale: string[] } {
  const seen = new Map(ignored.map((entry) => [entry.id, entry.fingerprint]));
  const present = new Set(issues.map((issue) => issue.id));
  for (const issue of issues) {
    issue.ignored = seen.get(issue.id) === issue.fingerprint;
  }
  return {
    stale: ignored
      .filter((entry) => !present.has(entry.id) || issues.find((issue) => issue.id === entry.id)?.fingerprint !== entry.fingerprint)
      .map((entry) => entry.id),
  };
}

function areaLabel(area: StatusAreaKey): string {
  return strings.status.area[area];
}

function storageLabel(storage: StorageSummary): string {
  return storage.name === null ? strings.settings.thisComputer : storage.label;
}

function reachLabel(network: Network): string {
  const r = strings.settings.reachable;
  switch (network.reachable) {
    case "direct":
      return r.direct;
    case "through_contact":
      return r.through_contact(network.through ?? "");
    case "local_only":
      return r.local_only;
    case "opening":
      return r.opening;
    case "router_refused":
      return r.router_refused;
    case "shared_address":
      return r.shared_address;
  }
}

/** The issues and the six area summaries, before applying ignore choices. */
export function buildStatus(input: StatusInputs, now = Date.now()): StatusIssue[] {
  const s = strings.status;
  const issues: StatusIssue[] = [];
  const push = (issue: Omit<StatusIssue, "ignored">) => issues.push({ ...issue, ignored: false });

  for (const source of input.sources) {
    if (source.paused || source.pluginOff || source.networkRequired) continue;
    if (source.progress || source.notion?.progress) continue;
    if (source.failedAtMs === null) continue;
    const reason = source.failureReason;
    const file = source.place.split(/[\\/]/).filter(Boolean).pop() ?? source.name;
    const fileSource = source.kind === "csv" || source.kind === "flomo-export";
    push({
      id: `source:${source.name}`,
      fingerprint: `failed:${source.failedAtMs}:${source.failure ?? ""}:${source.failureReason ?? ""}`,
      severity: "attention",
      area: "sources",
      eyebrow: `${areaLabel("sources")} · ${ago(source.failedAtMs, now)}`,
      title: s.sourceFailed(source.name),
      detail: reason === "notion_token_rejected"
        ? s.sourceSignInRejected
        : fileSource ? s.sourceFileUnreadable(file) : s.sourceSyncFailed,
      action: s.openSources,
      to: `/sources/${encodeURIComponent(source.name)}`,
      affected: s.sourceAffected(source.space),
      advice: reason === "notion_token_rejected" ? s.sourceSignInAdvice : fileSource ? s.sourceFileAdvice : s.sourceAdvice,
    });
  }

  for (const storage of input.storages) {
    if (storage.totalBytes === null || storage.freeBytes === null || storage.totalBytes <= 0) continue;
    const free = storage.freeBytes;
    const ratio = free / storage.totalBytes;
    const attention = ratio < 0.05 || free < 5 * GB;
    const watch = ratio < 0.2 || free < 20 * GB;
    if (!attention && !watch) continue;
    const severity: StatusSeverity = attention ? "attention" : "watch";
    const label = storageLabel(storage);
    push({
      id: `storage:${storage.name ?? "this-computer"}`,
      fingerprint: `${severity}:${storage.totalBytes}:${storage.freeBytes < 5 * GB ? "under-5g" : storage.freeBytes < 20 * GB ? "under-20g" : "below-20-percent"}`,
      severity,
      area: "storage",
      eyebrow: `${areaLabel("storage")} · ${label}`,
      title: s.storageAlmostFull(label),
      detail: s.storageDetail(bytes(free), bytes(storage.totalBytes)),
      action: s.manageStorage,
      to: `/places/${encodeURIComponent(storage.name ?? "this-computer")}`,
      affected: s.storageAffected(label),
      advice: s.storageAdvice,
    });
  }

  let backupFailed = false;
  for (const [i, place] of input.backup.places.entries()) {
    const result = place.lastBackup;
    if (!result || result.error === null) continue;
    backupFailed = true;
    const last = input.backups[i]?.[0];
    push({
      id: `backup:${i}`,
      fingerprint: `failed:${result.atMs}:${result.error}`,
      severity: "attention",
      area: "backup",
      eyebrow: `${areaLabel("backup")} · ${ago(result.atMs, now)}`,
      title: s.backupFailed,
      detail: s.backupFailedPlain(place.label),
      action: s.openBackup,
      to: "/settings?backup=1",
      affected: s.backupAffected(place.label),
      advice: s.backupAdvice(place.label),
      lastGood: last ? ago(last.madeAtMs, now) : undefined,
    });
  }

  if (input.backup.enabled && !input.backup.running && input.backup.nextAtMs !== null && input.backup.nextAtMs < now && !backupFailed) {
    const late = now - input.backup.nextAtMs;
    const interval = input.backup.schedule?.every === "weekly" ? 7 * DAY : DAY;
    const severity: StatusSeverity | undefined = late >= interval ? "attention" : late >= DAY ? "watch" : undefined;
    if (severity) {
      const last = input.backups.flat()[0];
      push({
        id: "backup:late",
        fingerprint: `${severity}:${input.backup.nextAtMs}`,
        severity,
        area: "backup",
        eyebrow: `${areaLabel("backup")} · ${ago(input.backup.nextAtMs, now)}`,
        title: s.backupLate,
        detail: s.backupLateDetail(dayAndTime(input.backup.nextAtMs, now)),
        action: s.openBackup,
        to: "/settings?backup=1",
        affected: s.backupAffected(strings.dataBackup.thisComputer),
        advice: s.backupLateAdvice,
        lastGood: last ? ago(last.madeAtMs, now) : undefined,
      });
    }
  }

  for (const plugin of input.plugins) {
    if (!plugin.installed || !plugin.management) continue;
    const update = plugin.management.update;
    if (update?.needsApproval) {
      push({
        id: `plugin:${plugin.id}:update`,
        fingerprint: `update:${update.version}:${update.newDomains.join(",")}`,
        severity: "watch",
        area: "plugins",
        eyebrow: `${areaLabel("plugins")} · ${plugin.name}`,
        title: s.pluginUpdateTitle,
        detail: update.newDomains.length > 0
          ? s.pluginUpdateDetail(listNames(update.newDomains))
          : s.pluginUpdateDetailGeneric,
        action: s.review,
        to: "/plugins",
        affected: s.pluginAffected(plugin.name),
        advice: s.pluginUpdateAdvice,
      });
      continue;
    }
    if (plugin.management.state === "blocked" || plugin.management.state === "notCompatible") {
      push({
        id: `plugin:${plugin.id}:stopped`,
        fingerprint: `stopped:${plugin.management.state}:${plugin.management.blocked?.reason ?? ""}`,
        severity: "attention",
        area: "plugins",
        eyebrow: `${areaLabel("plugins")} · ${plugin.name}`,
        title: s.pluginStopped(plugin.name),
        detail: plugin.management.state === "blocked" ? s.pluginBlockedDetail : s.pluginNotCompatibleDetail,
        action: s.review,
        to: "/plugins",
        affected: s.pluginAffected(plugin.name),
        advice: s.pluginStoppedAdvice,
      });
    }
  }

  return issues;
}

function areaOf(issues: StatusIssue[], key: StatusAreaKey): StatusIssue[] {
  return issues.filter((issue) => issue.area === key);
}

function worst(issues: StatusIssue[]): StatusSeverity | undefined {
  if (issues.some((issue) => issue.severity === "attention")) return "attention";
  if (issues.length > 0) return "watch";
  return undefined;
}

/** The six tiles under By area. Ignored issues still show here: this is what is true, not what is asking. */
export function buildAreas(input: StatusInputs, issues: StatusIssue[]): StatusArea[] {
  const s = strings.status;
  const area = (key: StatusAreaKey, value: string, to: string, extra?: { note?: string | null }): StatusArea => {
    const own = areaOf(issues, key);
    const severity = worst(own);
    return {
      key,
      label: areaLabel(key),
      value,
      note: extra?.note === null ? undefined : (extra?.note ?? (own.length > 0 ? s.areaIssueCount(own.length) : s.upToDate)),
      severity,
      to,
    };
  };
  const devices = [...input.devices].sort((a, b) => b.lastSeenMs - a.lastSeenMs);
  const schedule = input.backup.schedule;
  return [
    area("storage", s.placeCount(input.storages.length), "/settings"),
    area("sources", s.sourceCount(input.sources.length), "/sources"),
    area("backup", !input.backup.enabled || !schedule
      ? s.backupOff
      : schedule.every === "weekly" ? strings.dataBackup.weekly : strings.dataBackup.daily, "/settings?backup=1",
      !input.backup.enabled || !schedule ? { note: null } : undefined),
    area("network", reachLabel(input.network), "/settings?section=network"),
    area("plugins", s.installedCount(input.plugins.filter((p) => p.installed).length), "/plugins"),
    area("devices", s.deviceCount(input.devices.length), "/sharing", {
      note: devices[0] ? s.lastSeen(ago(devices[0].lastSeenMs)) : undefined,
    }),
  ];
}

/** Load every source of status from the node's ordinary lists, then apply ignore choices. */
export async function loadStatus(client: NodeClient, now = Date.now()): Promise<StatusData> {
  const [sources, storages, backup, plugins, devices, network, ignored] = await Promise.all([
    client.listSources(),
    client.listStorages(),
    client.backupInfo(),
    client.listPlugins(),
    client.listDevices(),
    client.network(),
    client.listStatusIgnores(),
  ]);
  const backups = await Promise.all(
    backup.places.map((_, i) => client.listBackups({ place: i }).catch((): BackupItem[] => [])),
  );
  const input: StatusInputs = { sources, storages, backup, plugins, devices, network, backups };
  const issues = buildStatus(input, now);
  const { stale } = withIgnored(issues, ignored);
  if (stale.length > 0) {
    await Promise.allSettled(stale.map((id) => client.unignoreStatus({ id })));
  }
  return { issues, areas: buildAreas(input, issues) };
}

export const EMPTY_STATUS: StatusData = { issues: [], areas: [] };


const NOTIFIED_KEY = "oikome.status.notified";

function readNotified(): Record<string, string> {
  try {
    const text = localStorage.getItem(NOTIFIED_KEY);
    if (!text) return {};
    const value: unknown = JSON.parse(text);
    if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
    return Object.fromEntries(Object.entries(value).filter(([, v]) => typeof v === "string")) as Record<string, string>;
  } catch {
    return {};
  }
}

function writeNotified(record: Record<string, string>) {
  try {
    if (Object.keys(record).length === 0) localStorage.removeItem(NOTIFIED_KEY);
    else localStorage.setItem(NOTIFIED_KEY, JSON.stringify(record));
  } catch {
    // With storage disabled a notification may repeat while Oikome stays open.
  }
}

/**
 * Tell the desktop app about new Needs attention issues. It decides whether
 * its window is in front; only issues it actually showed are remembered, so
 * a focused window sees them later if the issue is still unresolved. A
 * changed fingerprint is a new condition; a missing issue is forgotten, so
 * if it comes back it can notify again.
 */
export async function notifyNewAttention(issues: StatusIssue[]): Promise<void> {
  if (!window.__TAURI__?.core) return;
  const present = new Map(issues.map((issue) => [issue.id, issue.fingerprint]));
  const notified = readNotified();
  let changed = false;
  for (const id of Object.keys(notified)) {
    if (present.get(id) !== notified[id]) {
      delete notified[id];
      changed = true;
    }
  }
  if (changed) writeNotified(notified);
  if (document.hasFocus()) return;
  const fresh = issues.filter((issue) =>
    issue.severity === "attention" && !issue.ignored && notified[issue.id] !== issue.fingerprint,
  );
  if (fresh.length === 0) return;
  const shown = await notifyDesktopStatus(fresh.map((issue) => ({ id: issue.id, title: issue.title, detail: issue.detail }))).catch(() => []);
  if (shown.length === 0) return;
  const ids = new Set(shown);
  for (const issue of fresh) if (ids.has(issue.id)) notified[issue.id] = issue.fingerprint;
  writeNotified(notified);
}
