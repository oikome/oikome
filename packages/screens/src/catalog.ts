// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The plugin catalog (plugin management, M10) as the screens use it: a
// catalog plugin's words in the language in use, its downloads, whether it
// is new, the catalog's notices, and how many updates wait, for the
// sidebar's Plugins.

import { useEffect, useState } from "react";
import type { CatalogNotice, CatalogPlugin, Plugin, PluginCategory, PluginKind } from "@oikome/client";
import type { IconName } from "@oikome/ui";
import { useClient } from "./data";
import { language, locale } from "./i18n/languages";
import { strings } from "./strings";

/** Sent by a page that changed plugins, so the sidebar's count follows at once. */
export const PLUGINS_CHANGED = "oikome:plugins-changed";

export function pluginsChanged() {
  window.dispatchEvent(new Event(PLUGINS_CHANGED));
}

/** How long a plugin counts as new after it is listed: 14 days. */
const NEW_FOR_MS = 14 * 24 * 60 * 60 * 1000;

export function isNew(plugin: CatalogPlugin, now = Date.now()): boolean {
  return now - plugin.listedAtMs < NEW_FOR_MS;
}

/** The language's own words of `words` by language tag, else `english`. */
function inUse<T>(words: Record<string, T> | undefined): T | undefined {
  if (!words) return undefined;
  const code = language();
  const base = code.split("-")[0]!;
  return words[code] ?? (base !== code ? words[base] : undefined);
}

/** A catalog plugin with its name, description and reads in the language in use. */
export function catalogInLanguage(plugin: CatalogPlugin): CatalogPlugin {
  const text = inUse(plugin.translations);
  if (!text) return plugin;
  return {
    ...plugin,
    name: text.name ?? plugin.name,
    description: text.description ?? plugin.description,
    reads: plugin.reads.map((read, i) => text.reads?.[i] ?? read),
  };
}

/** Why the catalog says what it says, in the language in use when it has it. */
export function noticeText(notice: CatalogNotice): string {
  return inUse(notice.translations) ?? notice.reason;
}

/** A category's name in the language in use. */
export function categoryName(categories: PluginCategory[], id: string): string {
  const names = categories.find((item) => item.id === id)?.names;
  if (!names) return id;
  return inUse(names) ?? names.en ?? id;
}

/** "18.2k downloads", the way the language shortens numbers. */
export function downloadsText(n: number): string {
  const text = new Intl.NumberFormat(locale(), { notation: "compact", maximumFractionDigits: 1 }).format(n);
  return strings.plugins.downloads(n, text);
}

/** The glyph of what a plugin mostly is. */
export function kindIcon(kinds: PluginKind[]): IconName {
  if (kinds.includes("sources")) return "download";
  if (kinds.includes("cards")) return "home";
  if (kinds.includes("mcpClients")) return "ai";
  return "plugin";
}

/** What an installed plugin offers, as the catalog names kinds. */
export function kindsOf(plugin: Plugin): PluginKind[] {
  const kinds: PluginKind[] = [];
  if (plugin.capabilities.sources.length > 0) kinds.push("sources");
  if (plugin.capabilities.cards.length > 0) kinds.push("cards");
  if (plugin.capabilities.preview.length > 0) kinds.push("preview");
  if (plugin.capabilities.mcpClients.length > 0) kinds.push("mcpClients");
  return kinds;
}

/** Installed plugins whose update waits for the owner. */
export function waiting(plugins: Plugin[]): Plugin[] {
  return plugins.filter((plugin) => plugin.installed && plugin.management?.update);
}

/**
 * How many plugin updates wait for the owner (none: undefined), for the
 * sidebar; looked at again on each page and when a page changed plugins.
 */
export function useWaitingUpdates(enabled: boolean, path: string): number | undefined {
  const client = useClient();
  const [count, setCount] = useState<number>();
  useEffect(() => {
    if (!enabled) return;
    let stopped = false;
    const look = () => {
      client
        .listPlugins()
        .then((plugins) => {
          if (!stopped) setCount(waiting(plugins).length || undefined);
        })
        .catch(() => undefined);
    };
    look();
    window.addEventListener(PLUGINS_CHANGED, look);
    return () => {
      stopped = true;
      window.removeEventListener(PLUGINS_CHANGED, look);
    };
  }, [client, enabled, path]);
  return count;
}

const SEEN_COMMUNITY = "oikome.plugins.communityNoticeSeen";

/** Whether the owner was told about community plugins once already. */
export function communityNoticeSeen(): boolean {
  try {
    return window.localStorage.getItem(SEEN_COMMUNITY) === "1";
  } catch {
    return false;
  }
}

export function rememberCommunityNotice() {
  try {
    window.localStorage.setItem(SEEN_COMMUNITY, "1");
  } catch {
    // Without storage it is asked again next time.
  }
}
