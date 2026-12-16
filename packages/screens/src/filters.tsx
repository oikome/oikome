// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The address, conditions and suggested name of a saved filter collection.

import type { SavedFilter } from "@oikome/client";
import { strings } from "./strings";

/** The page of a saved filter collection. */
export function filterPath(name: string): string {
  return `/collections/filters/${encodeURIComponent(name)}`;
}

/** What a saved filter selects, besides the source collection. */
export function filterConditions(filter: SavedFilter): string[] {
  const s = strings.filters;
  const parts: string[] = [];
  if (filter.folder) parts.push(s.folder(filter.folder));
  for (const tag of filter.tags) parts.push(s.tag(tag));
  if (filter.favorite) parts.push(s.favorites);
  parts.push(filter.updated ? s.keepUpdated : s.onlyTheseFiles);
  return parts;
}

/** A saved filter's conditions as one line, for a collection card. */
export function filterSummary(filter: SavedFilter): string {
  return [`${strings.filters.from} ${filter.source}`, ...filterConditions(filter)].join(" · ");
}

/** A sensible name for a new filter collection the person can change. */
export function suggestFilterName(source: string, tags: string[], favorite: boolean): string {
  if (tags.length === 1) return `${source} · ${tags[0]}`;
  const parts = [...tags];
  if (favorite) parts.push(strings.filters.favorites.toLocaleLowerCase());
  return parts.length > 0 ? `${source} · ${parts.join(" + ")}` : source;
}
