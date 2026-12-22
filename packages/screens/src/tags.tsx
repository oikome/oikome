// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The address and small marks shared by tag pages, file tiles and the viewer.

import { useLayoutEffect, useRef, useState } from "react";
import { Icon, Tag } from "@oikome/ui";
import { strings } from "./strings";

/** The page of every file carrying a tag. */
export function tagPath(name: string): string {
  return `/collections/tags/${encodeURIComponent(name)}`;
}

/** The page of every tag: the tag pages' address with no tag, so no collection's name can take it. */
export function tagsPath(): string {
  return "/collections/tags/";
}

/** A file's tags, in the same chips a note's tags use. */
export function TagChips({
  tags,
  fit = false,
}: {
  tags: readonly string[];
  /** Keep the chips on one line, folding those that do not fit into +N. */
  fit?: boolean;
}) {
  if (tags.length === 0) return null;
  if (fit) return <FittedTagChips tags={tags} />;
  return (
    <span className="screen-tags screen-file-tags">
      {tags.map((tag) => (
        <Tag key={tag}>{tag}</Tag>
      ))}
    </span>
  );
}

/**
 * A one-line row that shows every tag when they fit, otherwise the most that
 * fit plus a +N chip. The +N chip names the hidden tags on hover and focus.
 */
function FittedTagChips({ tags }: { tags: readonly string[] }) {
  const host = useRef<HTMLSpanElement>(null);
  const [shown, setShown] = useState(tags.length);
  const [width, setWidth] = useState(0);
  const signature = tags.join("\u0000");

  useLayoutEffect(() => {
    setShown(tags.length);
    const box = host.current;
    if (!box || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      setShown(tags.length);
      setWidth(entry.contentRect.width);
    });
    observer.observe(box);
    return () => observer.disconnect();
  }, [signature]);

  useLayoutEffect(() => {
    const box = host.current;
    if (!box || shown === 0) return;
    if (box.scrollWidth > box.clientWidth + 0.5) setShown(shown - 1);
  }, [shown, signature, width]);

  const hidden = tags.slice(shown);
  const hiddenNames = hidden.join(", ");
  return (
    <span ref={host} className="screen-tags screen-file-tags screen-file-tags--fit">
      {tags.slice(0, shown).map((tag) => (
        <Tag key={tag}>{tag}</Tag>
      ))}
      {hidden.length > 0 && (
        <span
          className="oik-tag screen-file-tags__more"
          tabIndex={0}
          title={hiddenNames}
          aria-label={hiddenNames}
        >
          +{hidden.length}
        </span>
      )}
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
