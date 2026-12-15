// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The address and small marks shared by tag pages, file tiles and the viewer.

import { Icon, Tag } from "@oikome/ui";
import { strings } from "./strings";

/** The page of every file carrying a tag. */
export function tagPath(name: string): string {
  return `/collections/tags/${encodeURIComponent(name)}`;
}

/** A file's tags, in the same chips a note's tags use. */
export function TagChips({ tags }: { tags: readonly string[] }) {
  if (tags.length === 0) return null;
  return (
    <span className="screen-tags screen-file-tags">
      {tags.map((tag) => (
        <Tag key={tag}>#{tag}</Tag>
      ))}
    </span>
  );
}

/** A favorite's heart, when the file has one. */
export function FavoriteMark({ favorite }: { favorite: boolean }) {
  if (!favorite) return null;
  return (
    <span className="screen-favorite screen-favorite--on">
      <Icon name="heart" label={strings.tags.favorite} />
    </span>
  );
}
