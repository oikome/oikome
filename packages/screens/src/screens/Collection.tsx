// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// One collection on a page of its own: what is in it, shown as what it is
// (photos, notes or a table), who can see it, and where it is kept. One
// shared with you says whom it is from, what you get and until when, and
// can be left.

import { useEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent, ReactNode } from "react";
import {
  Avatar,
  AvatarStack,
  Banner,
  Button,
  Card,
  Checkbox,
  ConfirmDialog,
  EmptyState,
  ErrorText,
  Icon,
  Menu,
  Popover,
  Segmented,
  Select,
  Tag,
  collectionTones,
  useToast,
} from "@oikome/ui";
import type { FileFolder, FileItem, FileSort, SpaceSummary } from "@oikome/client";
import type { Table } from "apache-arrow";
import {
  chronological,
  fileItems,
  forgetPreviews,
  itemsOf,
  loadPreview,
  shapeOf,
  tagsOf,
  pictureUrl,
  showsPicture,
  withoutTagLines,
} from "../content";
import type { Item, Shape } from "../content";
import { FolderCover, collectionTitle, countOf, fromOf, itemDate, sharedNames } from "../covers";
import { useAction, useCapabilities, useClient, useLoad } from "../data";
import { usePins } from "../pins";
import { bytes, dateFromSeconds, dayAndTime, homeRelative, listNames, monthAndDay } from "../format";
import { SORT_KEYS, SortHeader, nextOrder, sortBy, useLayout, useOrder } from "../order";
import type { Layout, SortKey } from "../order";
import { since } from "./Sources";
import { SeriesView } from "../series";
import { Marquee, PathText, RowsTable, ScreenHeader } from "../parts";
import { ItemDialog, folderPath, itemPath } from "../item";
import type { ItemNav } from "../item";
import { Palette } from "../palette";
import { FileArt, fileIcon } from "../FileArt";
import { FileView, fileKindLabel } from "../viewer";
import { AddFiles } from "../import";
import { Link, navigate, plainClick, previousPage, useLocation } from "../router";
import { strings } from "../strings";
import { ShareDialog } from "./ShareDialog";
import { byName } from "./Contacts";
import { SaveDialog } from "./SaveDialog";
import { DatasetAnalysisDialog } from "./DatasetAnalysisDialog";
import { KnowledgeView } from "./Knowledge";
import { AnalysisView } from "./Analysis";
import { placeOf, storageLabel } from "./Collections";
import { placePath } from "./Place";
import { EditTagsDialog } from "../tag-dialogs";
import { FavoriteMark, TagChips } from "../tags";
import { SaveFilterDialog } from "../filter-dialogs";
import { filterPath } from "../filters";

const s = strings.collections;
const tg = strings.tags;
/** Rows a page reads: fewer of photos, which are large. */
const PAGE_ROWS = 100;
const PAGE_PHOTOS = 24;

/** An item the address names: `?table=…&item=…`, one `item` per key column. */
export interface ItemQuery {
  table: string | null;
  key: string[];
}

export function Collection({ name, item, folder: openFolder = "" }: { name: string; item?: ItemQuery; folder?: string }) {
  const client = useClient();
  const capabilities = useCapabilities();
  const toast = useToast();
  const spaces = useLoad(() => client.listSpaces(), []);
  const shares = useLoad(() => client.listShares(), []);
  const contacts = useLoad(() => client.listContacts(), []);
  const groups = useLoad(() => client.listGroups(), []);
  const groupShares = useLoad(() => client.listGroupShares(), []);
  const storages = useLoad(() => client.listStorages(), []);
  const sources = useLoad(() => client.listSources(), []);
  const [confirming, setConfirming] = useState(false);
  const [contentsKey, setContentsKey] = useState(0);
  const sync = useAction();
  const [sharing, setSharing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [analyzing, setAnalyzing] = useState(false);
  // A folder collection shows its files, what an AI can read of them, or
  // its analysis. Which one is in the address (`?view=`), so reloading the
  // page, or a link to it, opens the same one.
  const { path, query } = useLocation();
  const asked = query.get("view");
  const view: "files" | "knowledge" | "analysis" = !capabilities.readOnly && (asked === "knowledge" || asked === "analysis") ? asked : "files";
  const setView = (next: "files" | "knowledge" | "analysis") => {
    const to = new URLSearchParams(query);
    if (next === "files") to.delete("view");
    else to.set("view", next);
    if (next !== "analysis") {
      to.delete("home_card");
      to.delete("chart");
    }
    const search = to.toString();
    navigate(search ? `${path}?${search}` : path, { replace: true, keepScroll: true });
  };
  const [searching, setSearching] = useState(false);
  const [importing, setImporting] = useState(false);
  const remove = useAction();
  const pins = usePins();
  // Removing or leaving it takes its cards off Home too, unless unchecked.
  const [unpinToo, setUnpinToo] = useState(true);

  const list = spaces.data ?? [];
  const space = list.find((x) => x.name === name);
  // What it holds, from the same first rows its cover reads; one shared
  // with you is read from its owner's computer, which may be off.
  const preview = useLoad(async () => (space ? loadPreview(client, space) : undefined), [space?.name, space?.kind]);
  const mine = list.filter((x) => x.kind !== "remote");
  const toneOf = collectionTones(list.map((x) => x.name));
  const names = sharedNames(shares.data).get(name) ?? [];
  const reload = () => {
    spaces.reload();
    shares.reload();
    groupShares.reload();
  };

  if (spaces.error) return <ErrorText>{spaces.error}</ErrorText>;
  if (!spaces.data) return <div className="screen-page-skeleton oik-skel" aria-hidden="true" />;
  if (!space) {
    return (
      <Card>
        <EmptyState
          title={strings.notFound.title}
          action={<Link to="/collections">{strings.nav.collections}</Link>}
        />
      </Card>
    );
  }
  const local = space.kind !== "remote";
  const from = fromOf(space);
  const kind = preview.data?.shape.view;
  const place = storages.data?.find((x) => x.name === space.storage);
  const where = space.storage === null ? s.thisComputer : (place?.label ?? space.storage);
  const source = sources.data?.find((x) => x.name === space.name);
  const folder = space.inPlace;
  const saved = preview.data?.table?.name === "_oikome_files";
  const folderPlace = folder ? storages.data?.find((x) => x.name === folder.place) : undefined;
  // In a folder of it, the menu pins that folder, and says so.
  // A folder of it is named in the title, as a file manager names the folder
  // it shows; the line above names the collection, the way back to it.
  const folderName = openFolder ? openFolder.split("/").pop() : undefined;
  // In a folder of it, the menu pins that folder, and says so.
  const pinItem = openFolder ? pins.item(space.name, openFolder, folderName) : pins.item(space.name);
  // Where a folder viewed in place is: its path, on this computer or a NAS.
  const folderWhere = folder
    ? folder.place
      ? `${storages.data?.find((x) => x.name === folder.place)?.label ?? folder.place}: ${folder.path || "/"}`
      : homeRelative(folder.path)
    : undefined;
  const keptPlace = storages.data?.find((x) => x.name === placeOf(space));
  const keptOnLabel = folder
    ? folderPlace
      ? storageLabel(folderPlace)
      : (folder.place ?? s.thisComputer)
    : place?.encrypted
      ? `${where} · ${strings.settings.encrypted}`
      : where;
  const keptOn = keptPlace && !capabilities.readOnly ? <Link to={placePath(keptPlace)}>{keptOnLabel}</Link> : keptOnLabel;
  const readAgain = async () => {
    if (sync.busy) return;
    const done = await sync.run(() => client.refreshSpace({ space: space.name }));
    forgetPreviews(space.name);
    spaces.reload();
    preview.reload();
    setContentsKey((k) => k + 1);
    if (done) toast(s.readNow(space.name));
  };
  const syncNow = async () => {
    if (!source) return;
    const done = await sync.run(() => client.pullSource({ source: source.name }));
    forgetPreviews(space.name);
    sources.reload();
    preview.reload();
    setContentsKey((k) => k + 1);
    if (done) toast(strings.sources.synced(space.name));
  };

  return (
    <>
      {/* Come from a chart on Home: the way back to it, as Metabase's Back
          to dashboard is, until another table or page is opened here. */}
      {view === "analysis" && query.get("home_card") && (
        <Link to="/" className="screen-home-back">
          <Icon name="back" />
          <span>{strings.explorer.backHome}</span>
        </Link>
      )}
      <ScreenHeader
        mono={!folder}
        labelAsIs={!!folder || !local}
        label={
          folder ? (
            <>
              {folderName && (
                <>
                  <Link to={folderPath(space.name, "")}>
                    <span translate="no">{collectionTitle(space)}</span>
                  </Link>
                  {" · "}
                </>
              )}
              {s.viewedOn(folderPlace ? storageLabel(folderPlace) : (folder.place ?? s.thisComputer))}
            </>
          ) : local ? (
            kind ? s.kinds[kind] : s.fromYouShort
          ) : (
            s.sharedWithYouFrom(from)
          )
        }
        title={<span translate="no">{folderName ?? collectionTitle(space)}</span>}
      >
        {/* Searching and sharing are the whole collection's: in a folder of
            it they say so, so they aren't taken for the folder's. */}
        {local && (
          <Button icon="search" onClick={() => setSearching(true)}>
            {folderName ? <span className="screen-header__named">{s.searchInNamed(collectionTitle(space))}</span> : s.searchIn}
          </Button>
        )}
        {!capabilities.readOnly && (local ? (
          <Button variant="primary" onClick={() => setSharing(true)}>
            {folderName ? <span className="screen-header__named">{s.shareNamed(collectionTitle(space))}</span> : s.share}
          </Button>
        ) : (
          <Button onClick={() => setConfirming(true)}>{s.leave}</Button>
        ))}
        {!capabilities.readOnly && !local && pinItem && (
          <Menu label={strings.common.moreActions(space.name)} items={[pinItem]} />
        )}
        {!capabilities.readOnly && source && (
          <Button icon="sync" disabled={sync.busy} spinning={sync.busy} onClick={syncNow}>
            {strings.sources.syncNow}
          </Button>
        )}
        {!capabilities.readOnly && folder && !folder.place && (
          <Button icon="upload" onClick={() => setImporting(true)}>
            {s.addFiles}
          </Button>
        )}
        {!capabilities.readOnly && local && (
          <Menu
            label={strings.common.moreActions(space.name)}
            items={[
              // At the collection's top it is beside when the folder was last
              // read, unless a source fills it and its sync is shown there.
              ...(folder && (folderName || source) ? [{ label: s.readAgain, onSelect: () => void readAgain() }] : []),
              ...(source
                ? [
                    {
                      label: strings.sources.showFiles,
                      onSelect: () => void sync.run(() => client.showSourceFiles({ source: source.name })),
                    },
                  ]
                : []),
              ...(folder && !folder.place
                ? [
                    {
                      label: strings.sources.showFiles,
                      onSelect: () => void sync.run(() => client.showFolder({ space: space.name })),
                    },
                  ]
                : []),
              ...(pinItem ? [pinItem] : []),
              { label: strings.save.menu, onSelect: () => setSaving(true) },
              ...(!folder && !saved && preview.data?.table ? [{ label: strings.analysis.menu, onSelect: () => setAnalyzing(true) }] : []),
              { label: s.remove, destructive: true, onSelect: () => setConfirming(true) },
            ]}
          />
        )}
      </ScreenHeader>

      {/* The facts are the whole collection's, shown on its own page. */}
      {folderName ? null : local ? (
        <dl className="oik-card screen-facts screen-facts--collection">
          <div>
            <dt className="oik-label">{s.factHolds}</dt>
            <dd>{countOf(preview.data) ?? s.noData}</dd>
          </div>
          <div>
            <dt className="oik-label">{s.factFrom}</dt>
            {source && !capabilities.readOnly ? (
              <dd className="screen-facts__from">
                <Link to={`/sources/${encodeURIComponent(source.name)}`} className="oik-link">
                  <Marquee title={source.place}>
                    <span translate="no">
                      <PathText path={homeRelative(source.place)} />
                    </span>
                  </Marquee>
                </Link>
                <span className="screen-facts__note">
                  {source.failedAtMs != null
                    ? strings.sources.failedAgo(since(source.failedAtMs))
                    : source.pulledAtMs != null
                      ? strings.sources.syncedAgo(since(source.pulledAtMs))
                      : strings.sources.waiting}
                </span>
              </dd>
            ) : folder ? (
              <dd className="screen-facts__from">
                {folder.place || capabilities.readOnly ? (
                  <Marquee>
                    <span translate="no">
                      <PathText path={folderWhere ?? ""} />
                    </span>
                  </Marquee>
                ) : (
                  <button
                    type="button"
                    className="oik-link screen-facts__source"
                    title={folder.path}
                    translate="no"
                    disabled={sync.busy}
                    onClick={() => void sync.run(() => client.showFolder({ space: space.name }))}
                  >
                    <Marquee>
                      <PathText path={folderWhere ?? ""} />
                    </Marquee>
                  </button>
                )}
                <span className="screen-facts__note screen-facts__note--action">
                  <span className="screen-facts__status">
                    {[s.readWhereItIs, folder.scannedAtMs != null ? s.readAgo(since(folder.scannedAtMs)) : null]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                  {!capabilities.readOnly && (
                    <>
                      <span aria-hidden="true">&nbsp;·&nbsp;</span>
                      <button
                        type="button"
                        className="oik-link screen-facts__again"
                        disabled={sync.busy}
                        onClick={() => void readAgain()}
                      >
                        {sync.busy ? s.reading : s.readAgain}
                      </button>
                    </>
                  )}
                </span>
              </dd>
            ) : (
              <dd>{space.example ? s.fromExample : s.fromYou}</dd>
            )}
          </div>
          <div>
            <dt className="oik-label">{s.factStored}</dt>
            <dd>
              <Marquee>{keptOn}</Marquee>
            </dd>
          </div>
          <div>
            <dt className="oik-label">{s.factWho}</dt>
            <dd className="screen-facts__who">
              <AvatarStack names={names} label={s.whoSentence(names)} you={strings.common.you} />
              <Marquee>{listNames([strings.common.you, ...names])}</Marquee>
              {!capabilities.readOnly && <Link to="/sharing">{s.manage}</Link>}
            </dd>
          </div>
        </dl>
      ) : (
        <dl className="oik-card screen-facts">
          <div>
            <dt className="oik-label">{s.factHolds}</dt>
            <dd>{countOf(preview.data) ?? "—"}</dd>
          </div>
          <div>
            <dt className="oik-label">{s.factSharedBy}</dt>
            <dd className="screen-facts__who">
              <Avatar name={from} small />
              <span>{from}</span>
            </dd>
          </div>
          <div>
            <dt className="oik-label">{s.factYouGet}</dt>
            <dd>{s.youGetLive}</dd>
          </div>
          <div>
            <dt className="oik-label">{s.factUntil}</dt>
            <dd>{space.expiresAt != null ? dateFromSeconds(space.expiresAt) : "—"}</dd>
          </div>
        </dl>
      )}

      {!capabilities.readOnly && sharing && (
        <ShareDialog
          collection={space.name}
          spaces={mine}
          contacts={byName(contacts.data ?? [])}
          groups={groups.data ?? []}
          shares={shares.data ?? []}
          groupShares={groupShares.data ?? []}
          toneOf={toneOf}
          publicAllowed={saved}
          onClose={() => setSharing(false)}
          onChange={reload}
        />
      )}
      {!capabilities.readOnly && saving && (
        <SaveDialog
          space={space}
          onClose={() => setSaving(false)}
          onSaved={() => {
            forgetPreviews();
            spaces.reload();
          }}
        />
      )}
      {!capabilities.readOnly && analyzing && preview.data?.table && (
        <DatasetAnalysisDialog space={space.name} table={preview.data.table.name} onClose={() => setAnalyzing(false)} />
      )}
      {!capabilities.readOnly && confirming && (
        <ConfirmDialog
          title={local ? s.removeTitle(space.name) : s.leaveTitle(space.name)}
          body={
            <>
              {local ? s.removeBody : s.leaveBody(from)}
              {pins.anyIn(space.name) && (
                <span className="screen-explorer__remove-home">
                  <Checkbox label={s.unpinToo} checked={unpinToo} onChange={setUnpinToo} />
                </span>
              )}
            </>
          }
          confirmLabel={local ? s.removeYes : s.leave}
          cancelLabel={strings.common.cancel}
          busy={remove.busy}
          error={remove.error}
          onConfirm={async () => {
            const unpin = unpinToo && pins.anyIn(space.name);
            const done = await remove.run(() => client.dropSpace({ space: space.name, unpin }));
            if (done) {
              toast(local ? strings.toast.removed(space.name) : s.left(space.name));
              forgetPreviews(space.name);
              // The removed collection's page is gone: Back skips it.
              navigate("/collections", { replace: true });
            }
          }}
          onCancel={() => {
            setConfirming(false);
            remove.clear();
          }}
        />
      )}

      {searching && <Palette scope={space.name} onClose={() => setSearching(false)} />}
      {!capabilities.readOnly && importing && (
        <AddFiles
          target={{
            space: space.name,
            folder: folder ? openFolder : undefined,
            label: folder && openFolder ? `${space.name}/${openFolder}` : space.name,
          }}
          onClose={() => setImporting(false)}
          onAdded={() => {
            spaces.reload();
            preview.reload();
            setContentsKey((key) => key + 1);
          }}
        />
      )}

      {sync.error && <ErrorText>{sync.error}</ErrorText>}
      {!capabilities.readOnly && local && folder && (
        <div className="screen-toolbar screen-view-switch">
          <Segmented
            label={strings.knowledge.viewLabel}
            value={view}
            onChange={(value) => setView(value === "knowledge" || value === "analysis" ? value : "files")}
            options={[
              { value: "files", label: strings.knowledge.views.files },
              { value: "knowledge", label: strings.knowledge.views.knowledge },
              { value: "analysis", label: strings.knowledge.views.analysis },
            ]}
          />
        </div>
      )}
      {(() => {
        const facts = {
          cameFrom: source
            ? homeRelative(source.place)
            : folderWhere
              ? folderWhere
              : space.example
                ? s.fromExample
                : s.fromYou,
          cameFromPath: folder
            ? (path: string) => {
                const root = folder.path.replace(/[\\/]+$/, "");
                const full = `${root}/${path}`;
                const shown = folder.place
                  ? `${folderPlace ? storageLabel(folderPlace) : folder.place}: ${full}`
                  : homeRelative(full);
                return (
                  <span title={full} translate="no">
                    {shown}
                  </span>
                );
              }
            : undefined,
          keptOn,
          who: listNames([strings.common.you, ...names]),
        };
        if (local && folder && view === "knowledge")
          return <KnowledgeView space={space.name} />;
        if (local && folder && view === "analysis")
          return (
            <AnalysisView
              space={space.name}
              table={query.get("table")}
              chart={query.get("chart")}
              homeCard={query.get("home_card")}
            />
          );
        return folder || saved ? (
          <FolderContents
            key={`${space.name}:${contentsKey}`}
            space={space}
            item={item}
            facts={facts}
            folder={openFolder}
            placeLabel={folder ? (folderPlace ? storageLabel(folderPlace) : (folder.place ?? s.thisComputer)) : strings.save.savedCollection}
          />
        ) : (
          <Contents key={`${space.name}:${contentsKey}`} space={space} item={item} facts={facts} onImport={() => setImporting(true)} />
        );
      })()}
    </>
  );
}

/** What an item's own view says of its collection. */
interface Facts {
  cameFrom: ReactNode;
  cameFromPath?: (path: string) => ReactNode;
  keptOn: ReactNode;
  who: string;
}

function Contents({ space, item, facts, onImport }: { space: SpaceSummary; item?: ItemQuery; facts: Facts; onImport: () => void }) {
  const client = useClient();
  const capabilities = useCapabilities();
  // A shared collection is read from its owner's computer, which can be off
  // or may have stopped sharing; say so instead of the node's message.
  const unreadable = space.kind === "remote" ? () => s.cantRead : undefined;
  const tables = useLoad(() => client.listTables({ space: space.name }), [space.name], unreadable);
  // An address that names an item opens its table.
  const [table, setTable] = useState<string | undefined>(item?.table ?? undefined);
  const [offset, setOffset] = useState(0);
  const [pageSize, setPageSize] = useState(PAGE_ROWS);

  useEffect(() => {
    if (!tables.data) return;
    if (!table || !tables.data.some((t) => t.name === table)) setTable(tables.data[0]?.name);
  }, [tables.data, table]);

  const rows = useLoad(
    async () =>
      table
        ? { ...(await client.readRows({ space: space.name, table, limit: pageSize, offset })), at: offset }
        : undefined,
    [space.name, table, offset, pageSize],
    unreadable,
  );
  const shape = useMemo(() => (rows.data ? shapeOf(rows.data.table) : undefined), [rows.data]);
  // Photos are read a page of fewer at a time; the first read tells.
  useEffect(() => {
    if (shape?.view === "photos" && pageSize !== PAGE_PHOTOS && offset === 0) setPageSize(PAGE_PHOTOS);
  }, [shape, pageSize, offset]);
  // Readings open at the latest ones; Previous goes back in time.
  const summary = tables.data?.find((t) => t.name === table);
  const total = Number(summary?.rows ?? 0);
  const [atLatest, setAtLatest] = useState(false);
  useEffect(() => {
    if (shape?.view === "series" && !atLatest && offset === 0 && total > pageSize) {
      setAtLatest(true);
      setOffset(total - pageSize);
    }
  }, [shape, atLatest, offset, total, pageSize]);
  const count = rows.data?.table.numRows ?? 0;

  // Photos and notes read in the order they happened, as a diary does.
  const items = useMemo(() => {
    if (!rows.data || !shape) return [];
    const all = itemsOf(rows.data.table, shape);
    return shape.view === "photos" || shape.view === "notes" ? chronological(all) : all;
  }, [rows.data, shape]);
  // Each item of a table with a key has an address of its own.
  const keyOf = (it: Item): string[] | undefined => {
    const columns = summary?.key ?? [];
    if (!rows.data || columns.length === 0 || space.kind === "remote") return undefined;
    const parts = columns.map((c) => rows.data!.table.getChild(c)?.get(it.row) as unknown);
    if (parts.some((v) => v === null || v === undefined || v instanceof Uint8Array)) return undefined;
    return parts.map((v) => String(v));
  };
  const linkOf = (it: Item): string | undefined => {
    const key = keyOf(it);
    return key && table ? itemPath({ collection: space.name, table, key }) : undefined;
  };
  const open = (it: Item | undefined, replace: boolean) => {
    const to = it && linkOf(it);
    if (to) navigate(to, { replace, keepScroll: true });
  };

  // Past the first or last item of a page, the next page opens at its first
  // (or the one before at its last) once it has been read.
  const [turning, setTurning] = useState<{ at: number; to: "first" | "last" }>();
  useEffect(() => {
    if (!turning || rows.data?.at !== turning.at) return;
    setTurning(undefined);
    open(turning.to === "first" ? items[0] : items[items.length - 1], true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [turning, rows.data, items]);
  const turn = (at: number, to: "first" | "last") => {
    setTurning({ at, to });
    setOffset(at);
  };

  // The item the address names: moved through when it is on this page.
  const itemTable = item && item.key.length > 0 && space.kind !== "remote" ? (item.table ?? tables.data?.[0]?.name) : undefined;
  const here =
    itemTable === table && (shape?.view === "photos" || shape?.view === "notes")
      ? items.findIndex((it) => {
          const key = keyOf(it);
          return key !== undefined && key.length === item!.key.length && key.every((k, i) => k === item!.key[i]);
        })
      : -1;
  const more = count === pageSize && (total === 0 || offset + count < total);
  const galleryItems = shape?.view === "photos" ? items.filter((it) => it.image) : [];
  const galleryIndex = galleryItems.findIndex((it) => {
    const key = keyOf(it);
    return key !== undefined && key.length === item?.key.length && key.every((part, i) => part === item.key[i]);
  });
  const nav: ItemNav | undefined =
    here >= 0
      ? {
          position: offset + here + 1,
          total: Math.max(total, offset + count),
          previous: here > 0 ? () => open(items[here - 1], true) : offset > 0 ? () => turn(Math.max(0, offset - pageSize), "last") : undefined,
          next: here < items.length - 1 ? () => open(items[here + 1], true) : more ? () => turn(offset + pageSize, "first") : undefined,
          gallery: {
            index: galleryIndex,
            items: galleryItems.map((it) => ({ src: it.image!, alt: it.text ?? "" })),
            open: (index) => open(galleryItems[index], true),
          },
        }
      : undefined;

  if (tables.error) return <ErrorText>{tables.error}</ErrorText>;
  if (tables.data && tables.data.length === 0) {
    return (
      <Card>
        <EmptyState
          icon="table"
          title={s.nothingYetTitle}
          body={s.nothingYetBody}
          action={
            !capabilities.readOnly ? (
              <Button icon="upload" onClick={onImport}>
                {s.addFiles}
              </Button>
            ) : undefined
          }
        />
      </Card>
    );
  }
  return (
    <div className="screen-contents">
      {tables.data && tables.data.length > 1 && table && (
        <div className="screen-toolbar">
          <Select
            inline
            label={s.tableLabel}
            value={table}
            onChange={(value) => {
              setTable(value);
              setOffset(0);
              setPageSize(PAGE_ROWS);
            }}
            options={tables.data.map((t) => ({ value: t.name, label: t.name }))}
          />
        </div>
      )}
      {rows.error && <ErrorText>{rows.error}</ErrorText>}
      {!rows.data && !rows.error && <div className="screen-page-skeleton oik-skel" aria-hidden="true" />}
      {rows.data && shape && table && (
        <View table={rows.data.table} shape={shape} items={items} label={table} linkOf={linkOf} onOpen={(it) => open(it, false)} />
      )}
      {rows.data && count === 0 && <p className="screen-muted">{s.noRows}</p>}
      {/* Paging only when there is more than one page. */}
      {(offset > 0 || count === pageSize) && (
        <div className="screen-pager">
          <span className="screen-muted">{s.rows(offset + 1, offset + count)}</span>
          <span>
            <Button
              variant="quiet"
              disabled={offset === 0}
              onClick={() => setOffset(Math.max(0, offset - pageSize))}
            >
              {s.previous}
            </Button>
            <Button variant="quiet" disabled={count < pageSize} onClick={() => setOffset(offset + pageSize)}>
              {s.next}
            </Button>
          </span>
        </div>
      )}
      {itemTable && (
        <ItemDialog
          item={{ collection: space.name, table: itemTable, key: item!.key }}
          known={
            rows.data && shape && itemTable === table
              ? { shape, columns: rows.data.table.schema.fields.map((f) => f.name) }
              : undefined
          }
          cameFrom={facts.cameFrom}
          keptOn={facts.keptOn}
          who={facts.who}
          nav={nav}
          onClose={() => {
            // Back where it was opened from on this page; else this page,
            // without the item, in its place.
            const page = `/collections/${encodeURIComponent(space.name)}`;
            if (previousPage()?.split("?")[0] === page) window.history.back();
            else navigate(page, { replace: true, keepScroll: true });
          }}
        />
      )}
    </div>
  );
}

function View({
  table,
  shape,
  items,
  label,
  linkOf,
  onOpen,
}: {
  /** The rows read, for a table or readings; photos and notes need only items. */
  table?: Table;
  shape: Shape;
  items: Item[];
  label: string;
  linkOf: (item: Item) => string | undefined;
  onOpen: (item: Item) => void;
}) {
  // A plain click opens the item over the page; others keep the browser's.
  const opener = (it: Item) => (e: MouseEvent<HTMLAnchorElement>) => {
    if (!plainClick(e)) return;
    e.preventDefault();
    onOpen(it);
  };
  if (shape.view === "photos") {
    return (
      <div className="screen-photos" aria-label={label}>
        {items.map((it) => (
          <Photo key={it.row} item={it} href={linkOf(it)} onOpen={opener(it)} />
        ))}
      </div>
    );
  }
  if (shape.view === "notes") {
    return (
      <div className="screen-notes" aria-label={label}>
        {items.map((it) => {
          const href = linkOf(it);
          const tags = tagsOf(it.text);
          const body = (
            <>
              {itemDate(it) && <span className="screen-note__date">{itemDate(it)}</span>}
              <p className="screen-note__text">{withoutTagLines(it.text)}</p>
              {tags.length > 0 && (
                <span className="screen-tags">
                  {tags.map((tag) => (
                    <Tag key={tag}>#{tag}</Tag>
                  ))}
                </span>
              )}
            </>
          );
          return (
            <article key={it.row} className="screen-note">
              {href ? (
                <a className="screen-note__link" href={href} onClick={opener(it)}>
                  {body}
                </a>
              ) : (
                body
              )}
            </article>
          );
        })}
      </div>
    );
  }
  if (!table) return null;
  if (shape.view === "series") {
    return (
      <>
        <SeriesView table={table} shape={shape} />
        <div className="screen-table-card">
          <RowsTable table={table} label={label} />
        </div>
      </>
    );
  }
  return (
    <div className="screen-table-card">
      <RowsTable table={table} label={label} />
    </div>
  );
}

function Photo({
  item,
  href,
  onOpen,
}: {
  item: Item;
  href?: string;
  onOpen: (e: MouseEvent<HTMLAnchorElement>) => void;
}) {
  const day = item.when === undefined ? undefined : monthAndDay(item.when, item.whenKind !== "moment");
  const meta = [item.detail, day].filter(Boolean).join(" · ");
  const picture = item.image ? (
    <img src={item.image} alt={item.text ?? ""} decoding="async" />
  ) : (
    <div className="screen-photo__missing" />
  );
  return (
    <figure className="screen-photo">
      {href ? (
        <a className="screen-photo__link" href={href} onClick={onOpen} aria-label={s.open(item.text ?? s.kinds.photos)}>
          {picture}
        </a>
      ) : (
        picture
      )}
      <figcaption>
        <span className="screen-photo__line">
          {item.text && <span className="screen-photo__title">{item.text}</span>}
          {meta && (
            <span className="screen-photo__meta" title={itemDate(item)}>
              {meta}
            </span>
          )}
        </span>
        {item.credit && <span className="screen-photo__credit">{item.credit}</span>}
      </figcaption>
    </figure>
  );
}

/** Files of a folder viewed in place are read a page at a time. */
const FOLDER_PAGE = 120;

/** The node's names for the orders a folder's files come in. */
const FILE_SORTS: Record<SortKey, FileSort> = { name: "name", changed: "modified", size: "size", kind: "kind" };

/** One thing in a folder, as a tile or a row: a folder, else a file. */
type Entry =
  | { folder: FileFolder }
  | { file: FileItem; item?: Item };

/**
 * A folder viewed in place, browsed as in a file manager: its folders
 * first, as covers like the collections outside, then its files, each
 * showing some of itself, in the order picked, as covers or a list. Each
 * folder has its own address, named in the top crumb. Every file opens at
 * its own address and ← → move through all the folder's files; a data file
 * opens as a table read where it is.
 */
function FolderContents({
  space,
  item,
  facts,
  folder,
  placeLabel,
}: {
  space: SpaceSummary;
  item?: ItemQuery;
  facts: Facts;
  /** The folder open, from the address; `""` is the top. */
  folder: string;
  /** The place it is on, named. */
  placeLabel: string;
}) {
  const client = useClient();
  const opened = item?.table === "files" && item.key.length === 1 ? item.key[0] : undefined;
  const [limit, setLimit] = useState(FOLDER_PAGE);
  // Another folder starts at its first page.
  useEffect(() => setLimit(FOLDER_PAGE), [folder]);
  const [order, setOrder] = useOrder("folder", { key: "name", descending: false });
  const [layout, setLayout] = useLayout("folder");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [editingTags, setEditingTags] = useState(false);
  const [savingFilter, setSavingFilter] = useState(false);
  const [favoriteOnly, setFavoriteOnly] = useState(false);
  const [tagFilter, setTagFilter] = useState<string[]>([]);
  const [filterOpen, setFilterOpen] = useState(false);
  const [draftFavorite, setDraftFavorite] = useState(false);
  const [draftTags, setDraftTags] = useState<string[]>([]);
  const filterAnchor = useRef<HTMLSpanElement>(null);
  const lastSelected = useRef<string | undefined>(undefined);
  const rangeSelect = useRef(false);
  const allTags = useLoad(() => client.listTags(), []);
  const favorite = useAction();
  const tagFilterKey = tagFilter.join("\u0000");
  const listing = useLoad(
    () =>
      client.listFiles({
        space: space.name,
        folder,
        limit,
        sort: FILE_SORTS[order.key],
        descending: order.descending,
        ...(tagFilter.length > 0 ? { tags: tagFilter } : {}),
        ...(favoriteOnly ? { favorite: true } : {}),
      }),
    [space.name, folder, limit, order.key, order.descending, favoriteOnly, tagFilterKey],
  );
  const files = listing.data?.files ?? [];
  const selectedFiles = useMemo(() => files.filter((file) => selected.has(file.path)), [files, selected]);
  const allSelected = files.length > 0 && files.every((file) => selected.has(file.path));
  const allFavorite = selectedFiles.length > 0 && selectedFiles.every((file) => file.favorite);
  // Every file opens over the page; a photo's item carries its thumbnail.
  const openable = useMemo(() => fileItems(client, space.name, files), [client, space.name, files]);
  const itemOf = new Map(openable.map((it) => [it.path, it]));
  // Folders first, in the same order; all of one kind, they go by name then.
  const folders = sortBy(
    listing.data?.folders ?? [],
    order,
    (f, key) => (key === "changed" ? f.modifiedMs : key === "size" ? Number(f.size) : key === "name" ? f.name : null),
    (f) => f.name,
  );
  const entries: Entry[] = [
    ...folders.map((f) => ({ folder: f })),
    ...files.map((f) => ({ file: f, item: itemOf.get(f.path) })),
  ];
  // A new folder, or a new page of files, never keeps a selection the
  // listing no longer holds.
  useEffect(() => {
    setSelected(new Set());
    lastSelected.current = undefined;
  }, [folder, space.name]);
  useEffect(() => {
    const live = new Set(files.map((file) => file.path));
    setSelected((current) => {
      if ([...current].every((path) => live.has(path))) return current;
      return new Set([...current].filter((path) => live.has(path)));
    });
  }, [files]);
  // Shift marks a run of files. Escape clears the selection; the browser
  // keeps its own Select All while someone is typing or a dialog is open.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      const typing =
        target instanceof HTMLElement &&
        target.closest("input, textarea, select, [contenteditable='true'], dialog[open], .oik-popover") !== null;
      if (typing || document.querySelector("dialog[open], .pswp--open")) return;
      if (event.key === "Escape" && selected.size > 0) {
        event.preventDefault();
        setSelected(new Set());
        lastSelected.current = undefined;
        return;
      }
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "a" && files.length > 0) {
        event.preventDefault();
        setSelected(new Set(files.map((file) => file.path)));
        lastSelected.current = undefined;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [files, selected.size]);
  const clearSelection = () => {
    setSelected(new Set());
    lastSelected.current = undefined;
  };
  const clearOnBlank = (event: MouseEvent<HTMLDivElement>) => {
    if (selected.size === 0) return;
    const target = event.target;
    if (!(target instanceof Element)) return;
    if (
      target.closest(
        "a, button, input, label, select, textarea, [contenteditable='true'], dialog, [role='dialog'], [role='menu'], [role='toolbar'], .oik-popover",
      )
    )
      return;
    clearSelection();
  };
  const toggleSelected = (path: string, checked: boolean, range: boolean) => {
    const anchor = lastSelected.current;
    lastSelected.current = path;
    rangeSelect.current = false;
    setSelected((current) => {
      const next = new Set(current);
      if (range && anchor) {
        const paths = files.map((file) => file.path);
        const from = paths.indexOf(anchor);
        const to = paths.indexOf(path);
        if (from >= 0 && to >= 0) {
          for (let index = Math.min(from, to); index <= Math.max(from, to); index++) {
            const part = paths[index]!;
            if (checked) next.add(part);
            else next.delete(part);
          }
          return next;
        }
      }
      if (checked) next.add(path);
      else next.delete(path);
      return next;
    });
  };
  const activeFilters = (favoriteOnly ? 1 : 0) + tagFilter.length;
  const filterTags = [...new Set([...(allTags.data ?? []).map((tag) => tag.name), ...tagFilter])].sort((a, b) =>
    a.localeCompare(b, undefined, { numeric: true }),
  );
  const openFilters = () => {
    setDraftFavorite(favoriteOnly);
    setDraftTags(tagFilter);
    setFilterOpen(true);
  };
  const applyFilters = () => {
    setFavoriteOnly(draftFavorite);
    setTagFilter(draftTags);
    setLimit(FOLDER_PAGE);
    clearSelection();
    setFilterOpen(false);
  };
  const clearFilters = () => {
    setFavoriteOnly(false);
    setTagFilter([]);
    setDraftFavorite(false);
    setDraftTags([]);
    setLimit(FOLDER_PAGE);
    clearSelection();
  };
  const markFavorite = async () => {
    if (selectedFiles.length === 0) return;
    const done = await favorite.run(() =>
      client.setFavorite({
        space: space.name,
        paths: selectedFiles.map((file) => file.path),
        favorite: !allFavorite,
      }),
    );
    if (done !== undefined) {
      clearSelection();
      listing.reload();
    }
  };
  const linkOf = (it: Item) =>
    it.path ? itemPath({ collection: space.name, table: "files", key: [it.path] }) : undefined;
  const open = (it: Item | undefined, replace: boolean) => {
    const to = it && linkOf(it);
    if (to) navigate(to, { replace, keepScroll: true });
  };
  // Into a folder: an address of its own, so Back comes out again.
  const into = (name: string) => navigate(folderPath(space.name, folder ? `${folder}/${name}` : name));
  const here = opened ? openable.findIndex((it) => it.path === opened) : -1;
  const galleryFiles = files.filter((file) => showsPicture(file) && file.content.format !== "svg");
  const galleryIndex = galleryFiles.findIndex((file) => file.path === opened);
  const nav: ItemNav | undefined =
    here >= 0
      ? {
          position: here + 1,
          total: openable.length,
          previous: here > 0 ? () => open(openable[here - 1], true) : undefined,
          next: here < openable.length - 1 ? () => open(openable[here + 1], true) : undefined,
          gallery: {
            index: galleryIndex,
            items: galleryFiles.map((file) => ({
              src: pictureUrl(client, space.name, file),
              alt: file.title ?? file.name,
            })),
            open: (index) => open(itemOf.get(galleryFiles[index]?.path), true),
          },
        }
      : undefined;
  const offline = space.inPlace?.reachable === false;

  // A plain click opens the file over the page; others keep the browser's.
  const opener = (it: Item) => (e: MouseEvent<HTMLAnchorElement>) => {
    if (!plainClick(e)) return;
    e.preventDefault();
    open(it, false);
  };
  const nameOf = (entry: Entry) => ("folder" in entry ? entry.folder.name : entry.file.name);
  const iconOf = (entry: Entry) => ("folder" in entry ? "folder" : fileIcon(entry.file));
  const metaOf = (entry: Entry) =>
    "folder" in entry ? s.folderFiles(Number(entry.folder.files)) : bytes(Number(entry.file.size));
  const changedOf = (entry: Entry) => {
    const ms = "folder" in entry ? entry.folder.modifiedMs : entry.file.modifiedMs;
    return ms != null ? dayAndTime(Number(ms)) : "—";
  };

  return (
    <div className="screen-contents" onClick={clearOnBlank}>
      {offline && <Banner title={s.offlineTitle(placeLabel)} body={s.offlineBody} />}
      <div className="screen-toolbar screen-folder-bar">
        <span className="screen-folder-bar__tools">
          <Menu
            label={s.sortBy}
            trigger={{ icon: "sort", text: s.sorts[order.key] }}
            items={SORT_KEYS.map((key) => ({
              label: s.sorts[key],
              checked: order.key === key,
              onSelect: () => {
                setOrder(nextOrder(order, key));
                setLimit(FOLDER_PAGE);
              },
            }))}
          />
          <Segmented
            label={s.layout}
            value={layout}
            onChange={(value) => setLayout(value as Layout)}
            options={[
              { value: "covers", label: s.layouts.covers, icon: "grid" },
              { value: "list", label: s.layouts.list, icon: "rows" },
            ]}
          />
          <span ref={filterAnchor}>
            <Button icon="sliders" aria-expanded={filterOpen} onClick={openFilters}>
              {activeFilters > 0 ? `${tg.filter} (${activeFilters})` : tg.filter}
            </Button>
          </span>
          {activeFilters > 0 && (
            <Button variant="quiet" onClick={clearFilters}>
              {tg.clearFilters}
            </Button>
          )}
        </span>
        {selected.size > 0 && (
          <span className="screen-folder-bar__tools screen-selection-bar" role="toolbar" aria-label={tg.selectionActions}>
            <span className="screen-muted">{s.selectedPaths(selected.size)}</span>
            <Button icon="tag" onClick={() => setEditingTags(true)}>
              {tg.title}
            </Button>
            <Button icon="heart" disabled={favorite.busy} onClick={() => void markFavorite()}>
              {allFavorite ? tg.unfavorite : tg.favorite}
            </Button>
            <Button variant="quiet" onClick={clearSelection}>
              {tg.clearSelection}
            </Button>
          </span>
        )}
      </div>
      {filterOpen && (
        <Popover
          anchor={() => filterAnchor.current}
          label={tg.filterTitle}
          onSubmit={applyFilters}
          onClose={() => setFilterOpen(false)}
          footer={
            <>
              <Button onClick={clearFilters}>{tg.clearFilters}</Button>
              {activeFilters > 0 && listing.data && !listing.loading && (
                <Button
                  icon="plus"
                  onClick={() => {
                    setFilterOpen(false);
                    setSavingFilter(true);
                  }}
                >
                  {strings.filters.saveAs}
                </Button>
              )}
              <Button variant="primary" type="submit">
                {strings.common.done}
              </Button>
            </>
          }
        >
          <div className="screen-tag-filter">
            <Checkbox label={tg.favoritesOnly} checked={draftFavorite} onChange={setDraftFavorite} />
            <span className="oik-label">{tg.title}</span>
            {filterTags.length === 0 ? (
              <p className="screen-help">{tg.noTags}</p>
            ) : (
              filterTags.map((name) => (
                <Checkbox
                  key={name}
                  label={`#${name}`}
                  checked={draftTags.includes(name)}
                  onChange={(checked) =>
                    setDraftTags((current) =>
                      checked ? [...new Set([...current, name])] : current.filter((tag) => tag !== name),
                    )
                  }
                />
              ))
            )}
          </div>
        </Popover>
      )}
      {listing.error && <ErrorText>{listing.error}</ErrorText>}
      {favorite.error && <ErrorText>{favorite.error}</ErrorText>}
      {!listing.data && !listing.error && <div className="screen-page-skeleton oik-skel" aria-hidden="true" />}
      {listing.data && entries.length > 0 && layout === "covers" && (
        <>
          {folders.length > 0 && (
            <div className="screen-covers screen-subfolders">
              {folders.map((sub) => (
                <FolderCover
                  key={sub.name}
                  folder={sub}
                  items={fileItems(client, space.name, sub.cover)}
                  onOpen={() => into(sub.name)}
                />
              ))}
            </div>
          )}
          {files.length > 0 && (
            <ul
              className={selected.size > 0 ? "screen-ftiles screen-ftiles--selecting" : "screen-ftiles"}
              aria-label={s.files}
            >
              {entries.flatMap((entry) => {
                if (!("file" in entry)) return [];
                const name = entry.file.name;
                const art = (
                  <FileArt
                    file={entry.file}
                    image={entry.item?.image}
                    source={client.fileUrl("original", { space: space.name, path: entry.file.path })}
                  />
                );
                const body = (
                  <>
                    {art}
                    <span className="screen-ftile__heading">
                      <span className="screen-ftile__name" translate="no" title={name}>
                        {name}
                      </span>
                      <FavoriteMark favorite={entry.file.favorite} />
                    </span>
                    <span className="screen-ftile__meta">{metaOf(entry)}</span>
                    <TagChips fit tags={entry.file.tags} />
                  </>
                );
                const href = entry.item ? linkOf(entry.item) : undefined;
                return [
                  <li
                    key={entry.file.path}
                    className={
                      selected.has(entry.file.path)
                        ? "screen-ftile-item screen-ftile-item--selected"
                        : "screen-ftile-item"
                    }
                  >
                    <span
                      className="screen-ftile__select"
                      onClickCapture={(event) => {
                        rangeSelect.current = event.shiftKey;
                      }}
                    >
                      <Checkbox
                        label={<span className="oik-visually-hidden">{tg.selectFile(name)}</span>}
                        checked={selected.has(entry.file.path)}
                        onChange={(checked) =>
                          toggleSelected(entry.file.path, checked, rangeSelect.current)
                        }
                      />
                    </span>
                    {href && entry.item ? (
                      <a
                        className="screen-ftile"
                        href={href}
                        onClick={(event) => {
                          if (selected.size === 0) {
                            if (entry.item) opener(entry.item)(event);
                            return;
                          }
                          if (event.metaKey || event.ctrlKey || event.altKey || event.button !== 0) return;
                          event.preventDefault();
                          toggleSelected(
                            entry.file.path,
                            !selected.has(entry.file.path),
                            event.shiftKey,
                          );
                        }}
                      >
                        {body}
                      </a>
                    ) : (
                      <div className="screen-ftile screen-ftile--still">{body}</div>
                    )}
                  </li>,
                ];
              })}
            </ul>
          )}
        </>
      )}
      {listing.data && entries.length > 0 && layout === "list" && (
        <div className="screen-table-card oik-table-wrap">
          <table className="oik-table screen-rows-table" aria-label={s.files}>
            <thead>
              <tr>
                <th scope="col" className="screen-select-cell">
                  <Checkbox
                    label={<span className="oik-visually-hidden">{tg.selectAll}</span>}
                    checked={allSelected}
                    indeterminate={selected.size > 0 && !allSelected}
                    onChange={(checked) => {
                      setSelected(checked ? new Set(files.map((file) => file.path)) : new Set());
                      lastSelected.current = undefined;
                    }}
                  />
                </th>
                <SortHeader label={s.sorts.name} sortKey="name" order={order} onSort={setOrder} />
                <SortHeader
                  label={s.sorts.kind}
                  sortKey="kind"
                  order={order}
                  onSort={setOrder}
                  className="screen-wide-only"
                />
                <th scope="col">{tg.title}</th>
                <SortHeader label={s.sorts.size} sortKey="size" order={order} onSort={setOrder} className="oik-num" />
                <SortHeader
                  label={s.colModified}
                  sortKey="changed"
                  order={order}
                  onSort={setOrder}
                  className="screen-wide-only"
                />
              </tr>
            </thead>
            <tbody>
              {entries.map((entry) => {
                const name = nameOf(entry);
                const it = "file" in entry ? entry.item : undefined;
                const file = "file" in entry ? entry.file : undefined;
                const href = it ? linkOf(it) : undefined;
                const go = "folder" in entry ? () => into(name) : it ? () => open(it, false) : undefined;
                return (
                  <tr
                    key={"folder" in entry ? `d:${name}` : `f:${entry.file.path}`}
                    className={[
                      go ? "screen-rows-table__row" : "",
                      file && selected.has(file.path) ? "screen-rows-table__row--selected" : "",
                    ].filter(Boolean).join(" ") || undefined}
                    onClick={(e) => {
                      if (go && !(e.target as HTMLElement).closest("a, button, input, label")) go();
                    }}
                  >
                    <td className="screen-select-cell">
                      {file && (
                        <span
                          onClickCapture={(event) => {
                            rangeSelect.current = event.shiftKey;
                          }}
                        >
                          <Checkbox
                            label={<span className="oik-visually-hidden">{tg.selectFile(name)}</span>}
                            checked={selected.has(file.path)}
                            onChange={(checked) => toggleSelected(file.path, checked, rangeSelect.current)}
                          />
                        </span>
                      )}
                    </td>
                    <td>
                      <span className="screen-rows-table__name">
                        {it?.image ? (
                          <img className="screen-rows-table__thumb" src={it.image} alt="" decoding="async" loading="lazy" />
                        ) : (
                          <Icon name={iconOf(entry)} />
                        )}
                        {"folder" in entry ? (
                          <button type="button" className="screen-rows-table__link screen-rows-table__button" onClick={go} translate="no">
                            {name}
                          </button>
                        ) : href && it ? (
                          <a className="screen-rows-table__link" href={href} onClick={opener(it)} translate="no">
                            {name}
                          </a>
                        ) : (
                          <span translate="no">{name}</span>
                        )}
                        {file && <FavoriteMark favorite={file.favorite} />}
                      </span>
                    </td>
                    <td className="screen-wide-only">
                      {"folder" in entry ? s.folderKind : fileKindLabel(entry.file.name, entry.file.kind, entry.file.content.mediaType, entry.file.content.format)}
                    </td>
                    <td>
                      <TagChips tags={file?.tags ?? []} />
                    </td>
                    <td className="oik-num oik-table__one-line">{metaOf(entry)}</td>
                    <td className="screen-wide-only oik-table__one-line">{changedOf(entry)}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {listing.data && entries.length === 0 && <p className="screen-none">{s.emptyFolder}</p>}
      {listing.data && Number(listing.data.total) > files.length && (
        <div className="screen-pager">
          <span className="screen-muted">{s.folderFiles(Number(listing.data.total))}</span>
          <Button variant="quiet" onClick={() => setLimit((n) => n + FOLDER_PAGE)}>
            {s.showMore}
          </Button>
        </div>
      )}
      {editingTags && selectedFiles.length > 0 && (
        <EditTagsDialog
          space={space.name}
          files={selectedFiles}
          onClose={() => setEditingTags(false)}
          onSaved={() => {
            listing.reload();
            allTags.reload();
          }}
        />
      )}
      {savingFilter && listing.data && (
        <SaveFilterDialog
          source={space.name}
          folder={folder}
          tags={tagFilter}
          favorite={favoriteOnly}
          count={Number(listing.data.total)}
          onClose={() => setSavingFilter(false)}
          onSaved={(saved) => {
            setSavingFilter(false);
            navigate(filterPath(saved.name));
          }}
        />
      )}
      {opened && (
        <FileView
          space={space.name}
          path={opened}
          file={files.find((file) => file.path === opened)}
          facts={facts}
          placeLabel={placeLabel}
          local={!space.inPlace?.place}
          nav={nav}
          onChanged={listing.reload}
          onClose={() => {
            // Back to the folder it was opened from.
            const page = `/collections/${encodeURIComponent(space.name)}`;
            if (previousPage()?.split("?")[0] === page) window.history.back();
            else navigate(folderPath(space.name, folder), { replace: true, keepScroll: true });
          }}
        />
      )}
    </div>
  );
}
