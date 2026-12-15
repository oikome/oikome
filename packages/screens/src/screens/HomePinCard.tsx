// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// A collection, folder or file pinned to Home: shown as it is now, read
// through the calls its own page makes, the whole card opening it. One that
// can't be read keeps its place and says why; when it is back, so is the card.

import { lazy, Suspense, useEffect, useRef } from "react";
import type { ReactNode } from "react";
import { Icon, Menu } from "@oikome/ui";
import type { MenuItem, TileTone } from "@oikome/ui";
import { OikomeError } from "@oikome/client";
import type { FileFolder, FileItem, HomeCard, HomePin, NodeClient, SpaceSummary } from "@oikome/client";
import type { Table } from "apache-arrow";
import { fileItems, forgetPreviews, hasThumbnail, loadPreview, withoutFrontMatter, withoutTagLines } from "../content";
import type { Preview } from "../content";
import { CoverArt, collectionTitle, countOf, folderShows, fromOf } from "../covers";
import { FileArt, fileIcon } from "../FileArt";
import { useCapabilities, useClient, useLoad } from "../data";
import { bytes } from "../format";
import { folderPath, itemPath, parentOf } from "../item";
import { numeric, show } from "../parts";
import { Link, navigate } from "../router";
import { strings } from "../strings";

const MarkdownView = lazy(() => import("../MarkdownView"));

const s = strings.home;
const c = strings.collections;
/** How often a card that may have changed out of sight is read again. */
const AGAIN_MS = 30_000;
/** Rows a pinned table shows; the rest is a click away. */
const ROWS = 8;
/** Text a pinned note or text file shows at most: more never fits a card. */
const TEXT = 6000;

export type PinnedCard = HomeCard & { pin: HomePin };

/** What a pinned card shows, as read; a card that can't be read says why. */
type Shown =
  | { state: "collection"; preview: Preview }
  | { state: "folder"; folder: FileFolder }
  | { state: "file"; file: FileItem; rows?: Table }
  | { state: "gone" }
  | { state: "ended" }
  | { state: "unreachable" };

/** The file's first view, as its viewer opens it. */
function firstView(file: FileItem) {
  return file.content.views[0];
}

async function readPin(client: NodeClient, pin: HomePin, space: SpaceSummary): Promise<Shown> {
  try {
    if (!pin.path) return { state: "collection", preview: await loadPreview(client, space) };
    if (pin.kind === "folder") {
      const parent = parentOf(pin.path);
      const name = parent ? pin.path.slice(parent.length + 1) : pin.path;
      const listing = await client.listFiles({ space: space.name, folder: parent || undefined, limit: 1 });
      const folder = listing.folders.find((candidate) => candidate.name === name);
      return folder ? { state: "folder", folder } : { state: "gone" };
    }
    const file = await client.readFile({ space: space.name, path: pin.path });
    if (firstView(file) !== "table") return { state: "file", file };
    // The rows are a picture of the file: without them it shows as a file.
    const rows = await client.readFileRows({ space: space.name, path: file.path, limit: ROWS }).catch(() => undefined);
    return { state: "file", file, rows: rows?.table };
  } catch (error) {
    if (error instanceof OikomeError && error.code === "not_found" && pin.path) return { state: "gone" };
    // A collection shared with you whose owner stopped sharing it.
    if (error instanceof OikomeError && error.code === "permission_denied" && space.kind === "remote") return { state: "ended" };
    return { state: "unreachable" };
  }
}

/** Where a folder or file is: its collection, then the folders it is in. */
function whereOf(pin: HomePin, space: SpaceSummary | undefined): string {
  const parent = pin.path ? parentOf(pin.path) : "";
  return [space ? collectionTitle(space) : pin.space, ...(parent ? parent.split("/") : [])].join(" › ");
}

/** Its address: the collection, the folder in it, or the file opened over its folder. */
function addressOf(pin: HomePin): string {
  if (!pin.path) return `/collections/${encodeURIComponent(pin.space)}`;
  if (pin.kind === "folder") return folderPath(pin.space, pin.path);
  return itemPath({ collection: pin.space, table: "files", key: [pin.path] });
}

function PinTable({ table, span }: { table: Table; span: number }) {
  // As many columns as a card of its width holds.
  const fields = table.schema.fields.slice(0, Math.max(2, Math.round(span * 0.75)));
  const rows = Math.min(table.numRows, ROWS);
  return (
    <div className="oik-table-wrap screen-pin__table">
      <table className="oik-table">
        <thead>
          <tr>
            {fields.map((field) => (
              <th key={field.name} scope="col" className={numeric(field) ? "oik-num" : undefined}>
                {field.name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: rows }, (_, r) => (
            <tr key={r}>
              {fields.map((field, i) => (
                <td key={field.name} className={numeric(field) ? "oik-num" : undefined}>
                  {show(field, table.getChildAt(i)?.get(r)) ?? "—"}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function FileBody({ client, space, file, rows, span }: { client: NodeClient; space: string; file: FileItem; rows?: Table; span: number }) {
  const view = firstView(file);
  if (view === "read" && file.text != null) {
    const text = withoutTagLines(withoutFrontMatter(file.text.slice(0, TEXT))) ?? "";
    return (
      <div className="screen-pin__text">
        <Suspense fallback={<p className="screen-pin__plain">{text}</p>}>
          <MarkdownView
            text={text}
            currentPath={file.path}
            imageSrc={(path) => client.fileUrl("original", { space, path })}
            onOpen={() => {}}
            onAnchor={() => {}}
            onUnavailable={() => {}}
          />
        </Suspense>
      </div>
    );
  }
  if (view === "source" && file.text != null) {
    return (
      <div className="screen-pin__text">
        <pre className="screen-pin__source">{file.text.slice(0, TEXT)}</pre>
      </div>
    );
  }
  if (view === "table" && rows && rows.numRows > 0) return <PinTable table={rows} span={span} />;
  const shown = ["image", "pdf", "video"].includes(view ?? "") || hasThumbnail(file);
  if (shown) {
    return (
      <FileArt
        file={file}
        source={client.fileUrl("original", { space, path: file.path })}
        image={hasThumbnail(file) ? client.fileUrl("thumb", { space, path: file.path }) : undefined}
      />
    );
  }
  return (
    <div className="screen-pin__file">
      <Icon name={fileIcon(file)} />
      <span>{[file.content.format.toUpperCase(), bytes(Number(file.size))].join(" · ")}</span>
    </div>
  );
}

export function HomePinCard({
  card,
  space,
  known,
  place,
  tone,
  version,
  onRemove,
}: {
  card: PinnedCard;
  /** Its collection, when Oikome has it now. */
  space?: SpaceSummary;
  /** Whether the collections have been read: until then, none is missing. */
  known: boolean;
  /** Where its collection is kept, named. */
  place?: string;
  tone: TileTone;
  /** Changes when the collection does, to read it again. */
  version: string;
  onRemove?: () => void;
}) {
  const client = useClient();
  const capabilities = useCapabilities();
  const { pin } = card;
  const remote = space?.kind === "remote";
  const ended = remote && space.expiresAt != null && Number(space.expiresAt) * 1000 < Date.now();
  const offline = space?.inPlace?.reachable === false;
  const seen = useRef<string>(undefined);
  const shown = useLoad(async (): Promise<Shown | undefined> => {
    if (!space || ended || offline) return undefined;
    // Changed since last read: what was kept of it goes. One shared with you
    // says nothing when it changes, or when its owner's computer goes off or
    // comes back, so it is read afresh each time.
    if (remote || (seen.current !== undefined && seen.current !== version)) forgetPreviews(space.name);
    seen.current = version;
    return readPin(client, pin, space);
  }, [space?.name, space?.kind, pin.space, pin.path, version, ended, offline]);
  // Read again while Home is open: a shared collection, and one that couldn't
  // be read, so the card follows it going away and coming back.
  const again = remote || shown.data?.state === "unreachable" || shown.data?.state === "ended";
  const { reload } = shown;
  useEffect(() => {
    if (!again) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") reload();
    }, AGAIN_MS);
    return () => window.clearInterval(timer);
  }, [again, reload]);
  const state: Shown["state"] | "loading" = !known
    ? "loading"
    : !space
      ? "gone"
      : ended
        ? "ended"
        : offline
          ? "unreachable"
          : (shown.data?.state ?? (shown.error ? "unreachable" : "loading"));
  const failed = state === "gone" || state === "ended" || state === "unreachable";
  const name = !pin.path && space ? collectionTitle(space) : pin.name;
  const to = addressOf(pin);

  const holds =
    shown.data?.state === "collection"
      ? countOf(shown.data.preview)
      : shown.data?.state === "folder"
        ? folderShows(shown.data.folder, fileItems(client, pin.space, shown.data.folder.cover)).holds
        : undefined;
  const meta = (
    pin.path
      ? [whereOf(pin, space), holds]
      : remote
        ? [c.fromPerson(fromOf(space)), holds]
        : [place, holds]
  ).filter(Boolean);

  const why = !space
    ? pin.path
      ? s.pinGone(pin.space)
      : s.pinCollectionGone
    : state === "ended"
      ? s.pinShareEnded(fromOf(space))
      : state === "gone"
        ? s.pinGone(collectionTitle(space))
        : s.pinUnreachable;

  let body: ReactNode;
  if (failed) body = <p className="screen-pin__why">{why}</p>;
  else if (!shown.data || !space) body = <div className="screen-pin__loading oik-skel" role="status" aria-label={strings.explorer.loading} />;
  else if (shown.data.state === "collection") body = <CoverArt space={space} tone={tone} preview={shown.data.preview} />;
  else if (shown.data.state === "folder") body = folderShows(shown.data.folder, fileItems(client, pin.space, shown.data.folder.cover)).art;
  else if (shown.data.state === "file") {
    body = <FileBody client={client} space={pin.space} file={shown.data.file} rows={shown.data.rows} span={card.width ?? 4} />;
  }
  const kind = shown.data?.state === "file" ? firstView(shown.data.file) : undefined;
  const textual = kind === "read" || kind === "source";

  const menuItems: MenuItem[] = failed
    ? [{ label: strings.explorer.removeFromHome, onSelect: () => onRemove?.() }]
    : [
        { label: s.pinOpen, onSelect: () => navigate(to) },
        { label: strings.explorer.removeFromHome, onSelect: () => onRemove?.() },
      ];

  return (
    <section
      id={`home-card-${card.id}`}
      className={`oik-card screen-panel screen-home-chart screen-pin${failed ? " screen-pin--off" : ""}`}
      aria-label={name}
    >
      <header className="screen-home-chart__head">
        <div className="screen-home-chart__head-text">
          <h2 className="screen-home-chart__heading" translate="no">
            {failed ? (
              <span className="screen-home-chart__title"><span>{name}</span></span>
            ) : (
              <Link to={to} className="screen-home-chart__title screen-pin__open">
                <span>{name}</span>
                <Icon name="chevron" />
              </Link>
            )}
          </h2>
          {meta.length > 0 && <p className="screen-home-chart__meta" translate="no">{meta.join(" · ")}</p>}
        </div>
        {!capabilities.readOnly && onRemove && (
          <span className="screen-home-chart__menu">
            <Menu label={s.pinActions(name)} items={menuItems} />
          </span>
        )}
      </header>
      <div className={`screen-pin__body${textual ? " screen-pin__body--text" : ""}`} inert={!failed}>
        {body}
      </div>
    </section>
  );
}
