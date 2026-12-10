// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Browse (plugin management, M10): the catalog the data center keeps, read
// without the network. Three groups (From Oikome, Popular, New) with See
// All pages, then every plugin 24 to a page; a search or a filter shows
// what matches instead. Where Browse stands is in the address, so Back and
// a reload find it there.

import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Button, Dialog, ErrorText, Icon, Select, Status, Tile, useToast } from "@oikome/ui";
import type { BrowsePlugins, CatalogPlugin, PluginCategory, PluginKind, PluginSort } from "@oikome/client";
import { asSentence, useAction, useClient, useLoad } from "../data";
import { Pager, ScreenHeader } from "../parts";
import { strings } from "../strings";
import { dateFromMs } from "../format";
import { locale } from "../i18n/languages";
import { Link, navigate, useLocation } from "../router";
import { inLanguage } from "../plugins";
import {
  catalogInLanguage,
  categoryName,
  communityNoticeSeen,
  downloadsText,
  isNew,
  kindIcon,
  pluginsChanged,
  rememberCommunityNotice,
} from "../catalog";

const s = strings.plugins;
const PAGE = 24;
const KINDS: PluginKind[] = ["sources", "cards", "preview", "mcpClients"];
const SORTS: PluginSort[] = ["downloads", "added", "updated", "name"];

export type GroupKey = "oikome" | "popular" | "new";
export const GROUP_KEYS: GroupKey[] = ["oikome", "popular", "new"];

/** A group on Browse: what it asks the catalog for and how many it shows there. */
const GROUPS: Record<GroupKey, { request: BrowsePlugins; size: number; counted: boolean }> = {
  oikome: { request: { publisher: "oikome", sort: "downloads" }, size: 3, counted: true },
  popular: { request: { sort: "downloads" }, size: 6, counted: false },
  new: { request: { newOnly: true, sort: "added" }, size: 3, counted: true },
};

export function groupTitle(key: GroupKey): string {
  return key === "oikome" ? s.fromOikome : key === "popular" ? s.popular : s.newGroup;
}

/** Browse's address for these settings, keeping only those not at their default. */
export function browsePath(params: URLSearchParams): string {
  const kept = new URLSearchParams({ tab: "browse" });
  for (const key of ["q", "kind", "category", "publisher", "sort", "page"]) {
    const value = params.get(key);
    if (value && !(key === "page" && value === "1") && !(key === "sort" && value === "downloads")) kept.set(key, value);
  }
  return `/plugins?${kept}`;
}

/** A setting read from the address, if it is one of `allowed`. */
function oneOf<T extends string>(value: string | null, allowed: readonly T[]): T | undefined {
  return allowed.find((item) => item === value);
}

function pageOf(query: URLSearchParams): number {
  const page = Number(query.get("page"));
  return Number.isInteger(page) && page > 1 ? page : 1;
}

function kindOptions() {
  return [{ value: "", label: s.allKinds }, ...KINDS.map((kind) => ({ value: kind, label: s.kinds[kind]! }))];
}

function categoryOptions(categories: PluginCategory[]) {
  return [
    { value: "", label: s.allCategories },
    ...categories.map((category) => ({ value: category.id, label: categoryName(categories, category.id) })),
  ];
}

/** Listed by the catalog, not only one of Oikome's own it doesn't list (no dates, no downloads). */
function inCatalog(plugin: CatalogPlugin): boolean {
  return !plugin.builtIn || plugin.listedAtMs > 0;
}

/**
 * Adding a catalog plugin: Oikome's own come with Oikome; a community one
 * is added after the owner was told once what community plugins are.
 */
function useAdd(onChanged: () => void) {
  const client = useClient();
  const toast = useToast();
  const action = useAction();
  const [asking, setAsking] = useState<CatalogPlugin>();
  const add = async (plugin: CatalogPlugin) => {
    const added = await action.run(
      () =>
        plugin.builtIn
          ? client.installPlugin({ builtIn: plugin.id })
          : client.installCatalogPlugin({ id: plugin.id, version: plugin.version }),
      asSentence,
    );
    if (added) {
      toast(s.added(inLanguage(added).name));
      onChanged();
    }
    return Boolean(added);
  };
  const start = async (plugin: CatalogPlugin) => {
    if (!plugin.official && !communityNoticeSeen()) {
      setAsking(plugin);
      return false;
    }
    return add(plugin);
  };
  const notice = asking && (
    <Dialog
      title={s.communityNoticeTitle}
      closeLabel={strings.common.cancel}
      onClose={() => setAsking(undefined)}
      closeButton={false}
      footer={
        <>
          <Button onClick={() => setAsking(undefined)}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            autoFocus
            onClick={() => {
              const plugin = asking;
              rememberCommunityNotice();
              setAsking(undefined);
              void add(plugin);
            }}
          >
            {s.continue}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.communityNoticeBody}</p>
      <p className="oik-dialog__text">{s.communityNoticeChoose}</p>
    </Dialog>
  );
  return { start, busy: action.busy, error: action.error, notice };
}

/** The Browse tab. */
export function Browse({ round, checkedAt, onChanged }: { round: number; checkedAt?: number; onChanged: () => void }) {
  const client = useClient();
  const { query } = useLocation();
  const words = query.get("q") ?? "";
  const kind = oneOf(query.get("kind"), KINDS);
  const category = query.get("category") || undefined;
  const sort = oneOf(query.get("sort"), SORTS) ?? "downloads";
  const page = pageOf(query);
  const filtered = Boolean(words.trim() || kind || category);
  const [typed, setTyped] = useState(words);
  const [open, setOpen] = useState<CatalogPlugin>();
  const adding = useAdd(onChanged);

  const go = (changes: Record<string, string | undefined>, replace = false) => {
    const next = new URLSearchParams(query);
    for (const [key, value] of Object.entries(changes)) {
      if (value) next.set(key, value);
      else next.delete(key);
    }
    // Another search or filter starts at its first page.
    if (!("page" in changes)) next.delete("page");
    navigate(browsePath(next), { replace, keepScroll: replace });
  };

  // The address follows the search box a moment after typing stops.
  const latest = useRef(go);
  latest.current = go;
  useEffect(() => {
    if (typed === words) return;
    const timer = window.setTimeout(() => latest.current({ q: typed.trim() ? typed : undefined }, true), 250);
    return () => window.clearTimeout(timer);
  }, [typed, words]);
  // Back and Forward bring their own search.
  useEffect(() => setTyped(words), [words]);

  const all = useLoad(
    () =>
      client.browsePlugins({
        query: words.trim() || undefined,
        kind,
        category,
        sort,
        page,
        perPage: PAGE,
      }),
    [words, kind, category, sort, page, round],
  );
  const groups = useLoad(
    async () =>
      filtered
        ? undefined
        : Promise.all(GROUP_KEYS.map((key) => client.browsePlugins({ ...GROUPS[key].request, perPage: GROUPS[key].size }))),
    [filtered, round],
  );
  const categories = all.data?.categories ?? [];
  const total = all.data?.total ?? 0;

  return (
    <>
      <div className="screen-catalog-tools">
        <label className="screen-catalog-search">
          <Icon name="search" />
          <span className="oik-visually-hidden">{s.searchLabel}</span>
          <input
            type="search"
            value={typed}
            placeholder={s.searchLabel}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && typed) {
                e.preventDefault();
                setTyped("");
              }
            }}
          />
        </label>
        <span className="screen-catalog-filters">
          <Select label={s.kindLabel} hideLabel value={kind ?? ""} onChange={(value) => go({ kind: value })} options={kindOptions()} />
          <Select
            label={s.category}
            hideLabel
            value={category ?? ""}
            onChange={(value) => go({ category: value })}
            options={categoryOptions(categories)}
          />
          <Select
            label={s.sortLabel}
            hideLabel
            value={sort}
            onChange={(value) => go({ sort: value })}
            options={SORTS.map((item) => ({ value: item, label: s.sorts[item]! }))}
          />
        </span>
      </div>
      {all.error && <ErrorText>{all.error}</ErrorText>}
      {adding.error && <ErrorText>{adding.error}</ErrorText>}

      {filtered ? (
        <p className="screen-catalog-count">
          <span>{words.trim() ? s.matches(total, words.trim()) : s.pluginCount(total)}</span>
          <Button
            variant="quiet"
            onClick={() => {
              setTyped("");
              go({ q: undefined, kind: undefined, category: undefined });
            }}
          >
            {words.trim() && !kind && !category ? s.clearSearch : s.clearFilters}
          </Button>
        </p>
      ) : (
        all.data && <p className="screen-catalog-count">{checkedAt === undefined ? s.catalogNotRead : s.countLine(total)}</p>
      )}

      {!filtered &&
        groups.data?.map((group, i) => {
          const key = GROUP_KEYS[i]!;
          if (group.plugins.length === 0) return null;
          return (
            <section key={key} className="screen-section" aria-labelledby={`catalog-${key}`}>
              <header className="screen-catalog-head">
                <h2 id={`catalog-${key}`} className="oik-label screen-section-label">
                  {groupTitle(key)}
                  {GROUPS[key].counted && <span className="screen-group-count">{group.total}</span>}
                </h2>
                {group.total > group.plugins.length && (
                  <Link to={`/plugins/${key}`} className="screen-catalog-more" label={s.seeAllOf(groupTitle(key))}>
                    {s.seeAll}
                    <Icon name="chevron" />
                  </Link>
                )}
              </header>
              <Cards plugins={group.plugins} onOpen={setOpen} onAdd={adding.start} busy={adding.busy} />
            </section>
          );
        })}
      <section className="screen-section" aria-labelledby="catalog-all">
        {!filtered && (
          <h2 id="catalog-all" className="oik-label screen-section-label">
            {s.allPlugins}
          </h2>
        )}
        {all.data && all.data.plugins.length === 0 && filtered && <p className="screen-panel__empty">{s.noMatches}</p>}
        {!all.data && !all.error && <span className="oik-skel oik-skel--line" aria-hidden="true" />}
        {all.data && (
          <Cards plugins={all.data.plugins} onOpen={setOpen} onAdd={adding.start} busy={adding.busy} />
        )}
        <Pager
          offset={(page - 1) * PAGE}
          size={PAGE}
          total={total}
          busy={all.loading}
          onPage={(offset) => go({ page: String(offset / PAGE + 1) })}
        />
      </section>

      {open && (
        <Details
          plugin={open}
          categories={categories}
          busy={adding.busy}
          error={adding.error}
          onClose={() => setOpen(undefined)}
          onAdd={async () => {
            if (await adding.start(open)) setOpen(undefined);
            else if (!communityNoticeSeen()) setOpen(undefined);
          }}
        />
      )}
      {adding.notice}
    </>
  );
}

/** A See All page: one group, filtered by type and category, 24 to a page. */
export function PluginGroup({ group }: { group: GroupKey }) {
  const client = useClient();
  const { query } = useLocation();
  const kind = oneOf(query.get("kind"), KINDS);
  const category = query.get("category") || undefined;
  const page = pageOf(query);
  const [round, setRound] = useState(0);
  const [open, setOpen] = useState<CatalogPlugin>();
  const found = useLoad(
    () => client.browsePlugins({ ...GROUPS[group].request, kind, category, page, perPage: PAGE }),
    [group, kind, category, page, round],
  );
  const adding = useAdd(() => {
    setRound((n) => n + 1);
    pluginsChanged();
  });
  const categories = found.data?.categories ?? [];
  const go = (changes: Record<string, string | undefined>) => {
    const next = new URLSearchParams(query);
    for (const [key, value] of Object.entries(changes)) {
      if (value) next.set(key, value);
      else next.delete(key);
    }
    if (!("page" in changes)) next.delete("page");
    if (next.get("page") === "1") next.delete("page");
    const search = next.toString();
    navigate(`/plugins/${group}${search ? `?${search}` : ""}`);
  };
  const lede = s.groupLede[group] ? `${s.groupLede[group]} ${s.reviewed}` : s.reviewed;
  return (
    <>
      <ScreenHeader title={groupTitle(group)} lede={lede} />
      <div className="screen-catalog-tools">
        <span className="screen-catalog-filters screen-catalog-filters--start">
          <Select label={s.kindLabel} hideLabel value={kind ?? ""} onChange={(value) => go({ kind: value })} options={kindOptions()} />
          <Select
            label={s.category}
            hideLabel
            value={category ?? ""}
            onChange={(value) => go({ category: value })}
            options={categoryOptions(categories)}
          />
        </span>
        {found.data && <span className="screen-catalog-total">{s.pluginCount(found.data.total)}</span>}
      </div>
      {(found.error ?? adding.error) && <ErrorText>{found.error ?? adding.error}</ErrorText>}
      {found.data && found.data.plugins.length === 0 && <p className="screen-panel__empty">{s.noMatches}</p>}
      {!found.data && !found.error && <span className="oik-skel oik-skel--line" aria-hidden="true" />}
      {found.data && (
        <Cards plugins={found.data.plugins} onOpen={setOpen} onAdd={adding.start} busy={adding.busy} />
      )}
      {found.data && (
        <Pager
          offset={(page - 1) * PAGE}
          size={PAGE}
          total={found.data.total}
          busy={found.loading}
          onPage={(offset) => go({ page: String(offset / PAGE + 1) })}
        />
      )}
      {open && (
        <Details
          plugin={open}
          categories={categories}
          busy={adding.busy}
          error={adding.error}
          onClose={() => setOpen(undefined)}
          onAdd={async () => {
            if (await adding.start(open)) setOpen(undefined);
            else if (!communityNoticeSeen()) setOpen(undefined);
          }}
        />
      )}
      {adding.notice}
    </>
  );
}

function Cards({
  plugins,
  busy,
  onOpen,
  onAdd,
}: {
  plugins: CatalogPlugin[];
  busy: boolean;
  onOpen: (plugin: CatalogPlugin) => void;
  onAdd: (plugin: CatalogPlugin) => Promise<boolean>;
}) {
  return (
    <ul className="screen-catalog-cards">
      {plugins.map((raw) => {
        const plugin = catalogInLanguage(raw);
        return (
          <li key={plugin.id} className="oik-card screen-catalog-card">
            <div className="screen-catalog-card__head">
              <Tile icon={kindIcon(plugin.kinds)} tone="stone" />
              <span className="screen-plugin-name__text">
                <span className="screen-catalog-card__name">
                  <button
                    type="button"
                    className="screen-catalog-card__open"
                    aria-label={s.detailsFor(plugin.name)}
                    onClick={() => onOpen(raw)}
                  >
                    {plugin.name}
                  </button>
                  {isNew(plugin) && <span className="oik-tag screen-tag-inline">{s.newTag}</span>}
                </span>
                <span className="screen-plugin-name__by">{s.by(plugin.by)}</span>
              </span>
              <span className="screen-catalog-card__action">
                {plugin.installedVersion ? (
                  <Status kind="ok">{s.installed}</Status>
                ) : (
                  <Button aria-label={s.addFor(plugin.name)} disabled={busy} onClick={() => void onAdd(raw)}>
                    {s.add}
                  </Button>
                )}
              </span>
            </div>
            <p className="screen-catalog-card__what">{plugin.description}</p>
            <p className="screen-catalog-card__meta">
              {inCatalog(plugin) && (
                <span className="screen-plugin-net">
                  <Icon name="download" />
                  {downloadsText(plugin.downloads)}
                </span>
              )}
              {plugin.kinds.map((kind) => (
                <span key={kind}>{s.kind[kind]}</span>
              ))}
              {plugin.domains.length > 0 && (
                <span className="screen-plugin-net">
                  <Icon name="globe" />
                  {s.internet}
                </span>
              )}
            </p>
          </li>
        );
      })}
    </ul>
  );
}

/** Where a plugin's source is, as a link when it is a web address. */
function SourceLink({ source }: { source: string }) {
  let url: URL | undefined;
  try {
    url = new URL(source);
  } catch {
    url = undefined;
  }
  if (!url || url.protocol !== "https:") return <span translate="no">{source}</span>;
  const shown = `${url.host}${url.pathname.replace(/\/$/, "")}`;
  return (
    <a className="oik-link" href={url.href} target="_blank" rel="noopener noreferrer" translate="no">
      {shown}
    </a>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="screen-catalog-fact">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** A catalog plugin in full: what it is, what it may read and reach, and what is new. */
function Details({
  plugin: raw,
  categories,
  busy,
  error,
  onClose,
  onAdd,
}: {
  plugin: CatalogPlugin;
  categories: PluginCategory[];
  busy: boolean;
  error?: string;
  onClose: () => void;
  onAdd: () => void;
}) {
  const plugin = catalogInLanguage(raw);
  const installed = Boolean(plugin.installedVersion);
  const meta = [s.by(plugin.by), plugin.official ? s.fromOikome : s.community];
  if (plugin.category) meta.push(categoryName(categories, plugin.category));
  const reads: string[] = [];
  if (plugin.kinds.includes("cards")) reads.push(plugin.reads.length > 0 ? s.wants(plugin.reads.join(", ")) : s.nothing);
  if (plugin.kinds.includes("sources")) reads.push(s.readsSource);
  if (plugin.kinds.includes("preview")) reads.push(s.readsPreview);
  if (plugin.kinds.includes("mcpClients")) reads.push(s.readsClient);
  return (
    <Dialog
      title={plugin.name}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        installed ? (
          <Button onClick={onClose}>{strings.common.close}</Button>
        ) : (
          <>
            <Button onClick={onClose}>{strings.common.cancel}</Button>
            <Button variant="primary" disabled={busy} onClick={onAdd}>
              {s.add}
            </Button>
          </>
        )
      }
    >
      <span className="screen-plugin-name">
        <Tile icon={kindIcon(plugin.kinds)} tone="stone" />
        <span className="screen-plugin-name__text">
          <span className="screen-plugin-name__name">{plugin.name}</span>
          <span className="screen-plugin-name__by">{meta.join(" · ")}</span>
        </span>
        {installed && (
          <span className="screen-catalog-card__action">
            <Status kind="ok">{s.installed}</Status>
          </span>
        )}
      </span>
      {plugin.description && <p className="oik-dialog__text">{plugin.description}</p>}
      <dl className="screen-catalog-facts">
        <Fact label={s.version}>
          <span translate="no">{plugin.version}</span>
        </Fact>
        {inCatalog(plugin) && <Fact label={s.updated}>{dateFromMs(plugin.updatedAtMs)}</Fact>}
        {inCatalog(plugin) && (
          <Fact label={s.downloadsLabel}>{new Intl.NumberFormat(locale()).format(plugin.downloads)}</Fact>
        )}
        {plugin.minAppVersion && <Fact label={s.needs}>{s.needsOikome(plugin.minAppVersion)}</Fact>}
      </dl>
      <div className="screen-lend-field">
        <span className="oik-field__label">{s.readsLabel}</span>
        {reads.map((line) => (
          <p key={line} className="screen-help">
            {line}
          </p>
        ))}
      </div>
      <div className="screen-lend-field">
        <span className="oik-field__label">{s.network.sites}</span>
        {plugin.domains.length > 0 ? (
          <>
            <ul className="screen-plugin-sites">
              {plugin.domains.map((domain) => (
                <li key={domain} translate="no">
                  {domain}
                </li>
              ))}
            </ul>
            <p className="screen-help">{s.askedFirst}</p>
          </>
        ) : (
          <p className="screen-help">{s.noSites}</p>
        )}
      </div>
      {plugin.notes.trim() && (
        <div className="screen-lend-field">
          <span className="oik-field__label">{s.whatsNewIn(plugin.version)}</span>
          <p className="screen-plugin-notes">{plugin.notes.trim()}</p>
        </div>
      )}
      <div className="screen-lend-field">
        <span className="oik-field__label">{s.about}</span>
        {plugin.builtIn && <p className="screen-plugin-about">{s.comesWithOikome}</p>}
        {inCatalog(plugin) && <p className="screen-plugin-about">{s.listedOn(dateFromMs(plugin.listedAtMs))}</p>}
        {plugin.source && (
          <p className="screen-plugin-about">
            {s.sourceCode}
            <SourceLink source={plugin.source} />
          </p>
        )}
      </div>
      {error && <ErrorText>{error}</ErrorText>}
    </Dialog>
  );
}
