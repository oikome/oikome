// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Home: the data center at a glance (what it holds, where, who reads it),
// what came in last, a photo from what it keeps, and the one thing that
// needs doing.

import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Avatar, Button, Checkbox, Dialog, ErrorText, Icon, Status, Tile, collectionTones, useToast } from "@oikome/ui";
import type { IconName, TileTone } from "@oikome/ui";
import type {
  AccessItem,
  HomeCard,
  HomeChart,
  HomePin,
  NodeInfo,
  Plugin,
  PluginCardCapability,
  SpaceSummary,
  StorageSummary,
} from "@oikome/client";
import { firstLine, latest, loadPreview } from "../content";
import type { Item, Preview } from "../content";
import { collectionTitle, countOf, fromOf, itemDate } from "../covers";
import { AddCardDialog, CardGrid, settle } from "../arrange";
import type { CardChoice, CollectionChoice } from "../arrange";
import { LatestCard, TotalsCard, hasLatest, hasTotals } from "../cards";
import { asSentence, useAction, useCapabilities, useClient, useLoad } from "../data";
import { reducedMotion, useCountUp } from "../motion";
import { inLanguage, PluginCard, pluginCardKey, pluginSupportsPlatform, previewColumnTypes } from "../plugins";
import { ago, bytes, shortId } from "../format";
import { ScreenHeader } from "../parts";
import { HomeChartCard, homeChartWidth } from "./HomeChartCard";
import type { HomeChartAnalysis } from "./HomeChartCard";
import { HomePinCard } from "./HomePinCard";
import type { PinnedCard } from "./HomePinCard";
import { HomeStartCard } from "./HomeStartCard";
import { placeOf, storageLabel } from "./Collections";
import { Link, navigate, useLocation } from "../router";
import { strings } from "../strings";
import { sentence, who } from "./Activity";
import { locale } from "../i18n/languages";

const s = strings.home;
/** Items in Recently Added, and lines of Activity, on Home. */
const RECENT = 5;
/** Get Started's card. */
const START = "start";
const LOG = 5;

const today = () => new Intl.DateTimeFormat(locale(), { weekday: "long", month: "long", day: "numeric" });
const dateShort = (ms: number) => new Intl.DateTimeFormat(locale(), { month: "short", day: "numeric" }).format(new Date(ms));

interface Recent {
  space: SpaceSummary;
  view: Preview["shape"]["view"];
  item: Item;
}

const PIN_ICONS: Record<HomePin["kind"], IconName> = {
  collection: "collection",
  folder: "folder",
  file: "note",
};

const PLACE_ICONS: Record<StorageSummary["type"], IconName> = {
  disk: "computer",
  webdav: "nas",
  folder: "folder",
  drive: "drive",
  s3: "bucket",
  gdrive: "drive",
  dropbox: "drive",
};

export function Home({ info, onInfo }: { info: NodeInfo; onInfo: (info: NodeInfo) => void }) {
  const client = useClient();
  const capabilities = useCapabilities();
  const { query } = useLocation();
  const spaces = useLoad(() => client.listSpaces(), []);
  const shares = useLoad(() => client.listShares(), []);
  const storages = useLoad(() => client.listStorages(), []);
  const sources = useLoad(() => client.listSources(), []);
  const plugins = useLoad(async () => (await client.listPlugins()).map(inLanguage), []);
  // Home and Activity read the same log, including your own and plugin reads.
  const log = useLoad(() => client.listAccess({ limit: LOG }), []);
  const reads = useLoad(() => client.countReadsByOthers({ days: 7 }), []);
  const [previews, setPreviews] = useState<Map<string, Preview>>();
  const [editing, setEditing] = useState(false);
  const [adding, setAdding] = useState(false);
  const [granting, setGranting] = useState<{ plugin: Plugin; card: PluginCardCapability; choice: CardChoice }>();
  // The arrangement as last changed here, until the node has it.
  const [placed, setPlaced] = useState<HomeCard[]>();
  const saves = useRef<{ sending: boolean; next?: HomeCard[] }>({ sending: false });
  const arrange = useAction();
  const toast = useToast();

  useEffect(() => {
    let current = true;
    client.nodeInfo().then((latest) => {
      if (current) onInfo(latest);
    }).catch(() => {
      // The info already passed to Home remains usable if this refresh fails.
    });
    return () => {
      current = false;
    };
  }, [client, onInfo]);

  const list = spaces.data ?? [];
  const mine = list.filter((space) => space.kind !== "remote");
  const toneOf = collectionTones(list.map((space) => space.name));

  useEffect(() => {
    if (!spaces.data) return;
    let current = true;
    const local = spaces.data.filter((space) => space.kind !== "remote");
    Promise.all(local.map((space) => loadPreview(client, space).catch(() => undefined))).then(
      (loaded) => {
        if (!current) return;
        const map = new Map<string, Preview>();
        loaded.forEach((preview, i) => preview && map.set(local[i]!.name, preview));
        setPreviews(map);
      },
    );
    return () => {
      current = false;
    };
  }, [client, spaces.data]);

  // What each collection keeps: the files of a folder viewed in place, the
  // rows of any other.
  const items = previews
    ? mine.reduce(
        (n, space) =>
          n + (space.inPlace ? Number(space.inPlace.files) : Number(previews.get(space.name)?.table?.rows ?? 0)),
        0,
      )
    : undefined;
  const active = (shares.data ?? []).filter((x) => x.status === "active");
  const people = new Set(active.map((x) => x.did)).size;
  // A share with a group counts once, however many are in it (#38).
  const activeShares = new Set(active.map((x) => x.groupShare ?? x.id)).size;
  const places = storages.data ?? [];
  const sourceList = sources.data ?? [];
  const failing = sourceList.filter((x) => x.failedAtMs != null).length;
  const preferred = places.find((x) => x.isDefault);

  // The newest few things across collections, by their own dates.
  const all: Recent[] = previews
    ? mine.flatMap((space) => {
        const preview = previews.get(space.name);
        if (!preview) return [];
        // Readings come every hour: only the latest one stands for them.
        const items =
          preview.shape.view === "series"
            ? [latest(preview.items)].filter((x) => x !== undefined)
            : (preview.recent ?? preview.items);
        return items.map((item) => ({ space, view: preview.shape.view, item }));
      })
    : [];
  const recent = [...all].sort((a, b) => (b.item.when ?? 0) - (a.item.when ?? 0)).slice(0, RECENT);
  // One photo from what is kept: the latest one.
  const photo = latest(all.filter((r) => r.item.image).map((r) => r.item));
  const photoFrom = all.find((r) => r.item === photo)?.space;


  // Home's cards: the owner's arrangement, or a first one made from what is
  // kept. Widths are columns of twelve; each row of the first one fills.
  // On a phone, only cards of packages that support its system.
  const shownOn = capabilities.platform;
  const installed = (plugins.data ?? []).filter(
    (plugin) => plugin.installed && (!shownOn || pluginSupportsPlatform(plugin, shownOn)),
  );
  const pluginCards = installed.flatMap((plugin) =>
    plugin.capabilities.cards.map((card) => ({
      plugin,
      card,
      choice: {
        id: pluginCardKey(plugin, card),
        label: card.name,
        icon: "plugin",
        width: card.width,
      } satisfies CardChoice,
    })),
  );
  const totals = mine.filter((space) => hasTotals(previews?.get(space.name)));
  const readings = mine.filter((space) => hasLatest(previews?.get(space.name)));
  const available: CardChoice[] = [
    ...(capabilities.readOnly ? [] : [{ id: START, label: s.start.card, icon: "check", width: 12 } satisfies CardChoice]),
    { id: "recent", label: s.cardRecent, icon: "note", width: 8 },
    { id: "photo", label: s.cardPhoto, icon: "photo", width: 4 },
    ...totals.map((space): CardChoice => ({
      id: `totals:${space.name}`,
      label: s.cardTotals(space.name),
      icon: "table",
      width: 7,
    })),
    ...readings.map((space): CardChoice => ({
      id: `latest:${space.name}`,
      label: s.cardLatest(space.name),
      icon: "activity",
      width: 5,
    })),
    { id: "activity", label: s.cardActivity, icon: "person-plus", width: 7 },
    { id: "places", label: s.cardPlaces, icon: "nas", width: 5 },
    ...pluginCards.map(({ choice }) => choice),
  ];
  const choiceOf = (id: string): CardChoice | undefined => {
    const direct = available.find((card) => card.id === id);
    if (direct) return direct;
    const kept = order.find((card) => card.id === id);
    if (kept?.pin) return { id, label: pinName(kept.pin), icon: PIN_ICONS[kept.pin.kind], width: kept.width ?? 4 };
    const chart = kept?.chart;
    return chart ? { id, label: chart.name || strings.explorer.defaultChart, icon: "activity" as const, width: homeChartWidth(chart) } : undefined;
  };
  // Where a collection is kept, as Collections names it.
  const placeName = (space: SpaceSummary) => {
    const name = placeOf(space);
    const storage = places.find((place) => place.name === name);
    return storage ? storageLabel(storage) : (name ?? strings.collections.thisComputer);
  };
  // A pinned collection by the name its page has; a folder or file by its own.
  const pinName = (pin: HomePin) => {
    const space = pin.path ? undefined : list.find((candidate) => candidate.name === pin.space);
    return space ? collectionTitle(space) : pin.name;
  };
  const first = [
    ...(capabilities.readOnly ? [] : [START]),
    "recent",
    "photo",
    ...(totals[0] ? [`totals:${totals[0].name}`] : []),
    ...(readings[0] ? [`latest:${readings[0].name}`] : []),
    "activity",
    "places",
    ...pluginCards.filter(({ plugin }) => plugin.homeByDefault).map(({ choice }) => choice.id),
  ].map((id): HomeCard => ({ id, width: null }));
  const arranged: HomeCard[] = placed ?? info.homeCards ?? first;
  // The phone reads; what Get Started asks for is done on a computer.
  const order = shownOn
    ? arranged.filter(
        (card) =>
          card.id !== START &&
          (!card.id.startsWith("plugin:") || pluginCards.some(({ choice }) => choice.id === card.id)),
      )
    : arranged;
  const chartCards = order.filter((card): card is HomeCard & { chart: HomeChart } => Boolean(card.chart));
  const chartSpaces = [...new Set(chartCards.map((card) => card.chart.space))].sort();
  const chartSpaceKey = chartSpaces.join("\u0000");
  const [chartVersions, setChartVersions] = useState<Record<string, number>>({});
  const chartVersionKey = chartSpaces.map((space) => `${space}:${chartVersions[space] ?? 0}`).join("\u0000");
  const chartAnalyses = useLoad(async () => {
    const loaded = await Promise.all(chartSpaces.map(async (space): Promise<[string, HomeChartAnalysis]> => {
      try {
        return [space, { data: await client.fileAnalysis({ space }) }];
      } catch (error) {
        return [space, { error }];
      }
    }));
    return new Map(loaded);
  }, [chartSpaceKey, chartVersionKey]);
  const retrySpace = (space: string) => setChartVersions((versions) => ({ ...versions, [space]: (versions[space] ?? 0) + 1 }));
  const lastPulled = useRef<Map<string, number | null> | undefined>(undefined);
  useEffect(() => {
    if (!sources.data) return;
    const next = new Map(sources.data.map((source) => [source.space, source.pulledAtMs]));
    const previous = lastPulled.current;
    lastPulled.current = next;
    if (!previous) return;
    for (const [space, pulled] of next) {
      if (previous.get(space) !== pulled && chartSpaces.includes(space)) retrySpace(space);
    }
  }, [sources.data, chartSpaceKey]);
  useEffect(() => {
    if (chartSpaces.length === 0) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") sources.reload();
    }, 30_000);
    return () => window.clearInterval(timer);
  }, [chartSpaceKey, sources.reload]);
  const pinCards = order.filter((card): card is PinnedCard => Boolean(card.pin));
  // Pinned collections are read as they are now: while Home is open, what
  // changed in them is read again.
  useEffect(() => {
    if (pinCards.length === 0) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") spaces.reload();
    }, 30_000);
    return () => window.clearInterval(timer);
  }, [pinCards.length > 0, spaces.reload]);
  // A card asked for by the address (View after publishing or pinning):
  // brought into view and pointed out, once.
  const requestedCard = query.get("card") ?? query.get("chart");
  const cardKey = order.map((card) => card.id).join("\u0000");
  const pointedOut = useRef<string>(undefined);
  useEffect(() => {
    if (!requestedCard || pointedOut.current === requestedCard || !order.some((card) => card.id === requestedCard)) return;
    const element = document.getElementById(`home-card-${requestedCard}`);
    if (!element) return;
    pointedOut.current = requestedCard;
    element.scrollIntoView({ block: "center", behavior: reducedMotion() ? "auto" : "smooth" });
    element.classList.add("is-highlighted");
    window.setTimeout(() => element.classList.remove("is-highlighted"), 1800);
  }, [requestedCard, cardKey]);
  const shown = settle(
    order.map((card) => ({ id: card.id, width: card.width, own: choiceOf(card.id)?.width ?? 6, fill: !card.chart && !card.pin })),
  );
  const spaceOf = (id: string) => mine.find((space) => space.name === id.slice(id.indexOf(":") + 1));

  /**
   * Keep a change at once, shown before the node answers. Changes go to the
   * node one at a time, the newest last; one it turns down puts back what
   * it has.
   */
  const save = async (cards: HomeCard[]) => {
    // Shown at once as arranged, each chart and pin still known by its card.
    const known = new Map(order.map((card) => [card.id, card]));
    setPlaced(cards.map((card) => ({ ...known.get(card.id), ...card })));
    saves.current.next = cards;
    if (saves.current.sending) return;
    saves.current.sending = true;
    let kept: NodeInfo | undefined;
    let next: HomeCard[] | undefined;
    while ((next = saves.current.next)) {
      const cards = next;
      saves.current.next = undefined;
      kept = await arrange.run(() => client.setHomeCards({ cards }));
      if (!kept) {
        saves.current.next = undefined;
        break;
      }
    }
    saves.current.sending = false;
    if (kept) onInfo(kept);
    setPlaced(undefined);
    return kept !== undefined;
  };
  const removeChartCard = async (card: HomeCard & { chart: HomeChart }) => {
    const removed = await save(order.filter((candidate) => candidate.id !== card.id));
    if (removed) toast(strings.explorer.removedFromHome(card.chart.name || strings.explorer.defaultChart));
  };
  const closeStart = async () => {
    const removed = await save(order.filter((candidate) => candidate.id !== START));
    if (removed) toast(s.start.removed);
  };
  const removePinCard = async (card: PinnedCard) => {
    const removed = await save(order.filter((candidate) => candidate.id !== card.id));
    if (removed) toast(s.removed(pinName(card.pin)));
  };
  const chartDeleted = (chart: HomeChart) => {
    void client.nodeInfo().then((next) => {
      onInfo(next);
      toast(strings.explorer.removed(chart.name || strings.explorer.defaultChart));
    });
  };
  // A change the node turned down goes back, and says why.
  const failed = arrange.error;
  const clearFailure = arrange.clear;
  useEffect(() => {
    if (!failed) return;
    toast(failed);
    clearFailure();
  }, [failed, toast, clearFailure]);

  // Escape ends arranging, as Done does.
  useEffect(() => {
    if (!editing || adding) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setEditing(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editing, adding]);
  const renderCard = (id: string): ReactNode => {
    if (id === START) {
      return <HomeStartCard mine={spaces.data ? mine : undefined} onAdded={spaces.reload} onClose={() => void closeStart()} />;
    }
    if (id === "recent") {
      return (
        <Panel title={s.recent} link={{ to: "/collections", label: s.allCollections }}>
                {!previews ? (
                  <div className="screen-panel__skeleton oik-skel" aria-hidden="true" />
                ) : recent.length === 0 ? (
                  <p className="screen-panel__empty">{s.nothingRecent}</p>
                ) : (
                  <ul className="screen-list">
                    {recent.map((r, i) => (
                      <RecentRow key={i} recent={r} tone={toneOf(r.space.name)} />
                    ))}
                  </ul>
                )}
              </Panel>
      );
    }
    if (id === "photo") {
      return photo?.image && photoFrom ? (
              <Link
                to={`/collections/${encodeURIComponent(photoFrom.name)}`}
                className="oik-card screen-memory screen-lift"
              >
                <img src={photo.image} alt="" decoding="async" />
                <span className="screen-memory__cap">
                  <span className="oik-label oik-label--asis">{s.fromPhotos(photoFrom.name)}</span>
                  <span className="screen-memory__title">{photo.text ?? photoFrom.name}</span>
                  {itemDate(photo) && <span className="screen-memory__meta">{itemDate(photo)}</span>}
                </span>
              </Link>
            ) : (
              <Panel title={s.backedUp}>
                <p className="screen-panel__empty">
                  {info.recoveryKeySaved ? s.keySaved : strings.backup.bannerBody}
                </p>
              </Panel>
            );
    }
    if (id === "activity") {
      return (
        <Panel title={s.activity} link={{ to: "/activity", label: s.allActivity }}>
                {!log.data ? (
                  <div className="screen-panel__skeleton oik-skel" aria-hidden="true" />
                ) : log.data.length === 0 ? (
                  <p className="screen-panel__empty">{s.noActivity}</p>
                ) : (
                  <ul className="screen-list">
                    {log.data.slice(0, LOG).map((item) => (
                      <LogRow key={item.id} item={item} />
                    ))}
                  </ul>
                )}
              </Panel>
      );
    }
    if (id === "places") {
      return (
        <Panel title={strings.nav.places} link={{ to: capabilities.readOnly ? "/this-phone" : "/settings", label: s.manage }}>
                <ul className="screen-list">
                  {places.map((place) => (
                    <PlaceRow key={place.name ?? ""} place={place} />
                  ))}
                </ul>
              </Panel>
      );
    }
    if (id.startsWith("chart:")) {
      const card = chartCards.find((candidate) => candidate.id === id);
      if (card) {
        return (
          <HomeChartCard
            card={card}
            analysis={chartAnalyses.data?.get(card.chart.space)}
            revision={chartVersions[card.chart.space] ?? 0}
            onRetry={() => retrySpace(card.chart.space)}
            onRemove={capabilities.readOnly ? undefined : () => void removeChartCard(card)}
            onDeleted={capabilities.readOnly ? undefined : () => chartDeleted(card.chart)}
          />
        );
      }
    }
    if (id.startsWith("pin:")) {
      const card = pinCards.find((candidate) => candidate.id === id);
      if (card) {
        const space = list.find((candidate) => candidate.name === card.pin.space);
        return (
          <HomePinCard
            card={card}
            space={space}
            known={spaces.data !== undefined}
            place={space && space.kind !== "remote" ? placeName(space) : undefined}
            tone={toneOf(card.pin.space)}
            version={`${space?.changedAtMs ?? ""}:${space?.sizeBytes ?? ""}:${space?.inPlace?.scannedAtMs ?? ""}`}
            onRemove={capabilities.readOnly ? undefined : () => void removePinCard(card)}
          />
        );
      }
    }
    if (id.startsWith("plugin:")) {
      const found = pluginCards.find(({ choice }) => choice.id === id);
      // A plugin turned off keeps its place, its card saying why.
      if (found && found.plugin.management && found.plugin.management.state !== "ready") {
        return (
          <Panel title={found.card.name}>
            <p className="screen-panel__empty">
              {s.pluginOffCard} <Link to="/plugins">{strings.sources.openPlugins}</Link>
            </p>
          </Panel>
        );
      }
      if (found) return <PluginCard plugin={found.plugin} card={found.card} />;
    } else {
      const space = spaceOf(id);
      if (space && id.startsWith("totals:")) return <TotalsCard space={space} />;
      if (space && id.startsWith("latest:")) return <LatestCard space={space} preview={previews?.get(space.name)} />;
    }
    return (
      <Panel title={choiceOf(id)?.label ?? s.unavailableCard}>
        <p className="screen-panel__empty">{s.unavailableCardBody}</p>
      </Panel>
    );
  };

  return (
    <>
      <ScreenHeader
        label={today().format(new Date())}
        title={s.greeting(new Date().getHours())}
        lede={info.recoveryKeySaved ? s.allWell : s.allWellBut}
      >
        {!capabilities.readOnly && (editing ? (
          <Button variant="primary" icon="check" onClick={() => setEditing(false)}>
            {s.arrangeDone}
          </Button>
        ) : (
          <Button icon="drag" disabled={!previews || !plugins.data} onClick={() => setEditing(true)}>
            {s.arrange}
          </Button>
        ))}
        {!capabilities.readOnly && (
          <Button
            variant={editing ? "secondary" : "primary"}
            icon="plus"
            onClick={() => navigate("/collections?new=1")}
          >
            {strings.collections.newCollection}
          </Button>
        )}
      </ScreenHeader>

      <section className="oik-card screen-hero" aria-label={s.center}>
        <div className="screen-hero__text">
          <span className="oik-label">{s.center}</span>
          <div className="screen-hero__title">
            <Status kind="ok">{s.running}</Status>
            <span className="screen-hero__id" translate="no">
              {[info.host, `${shortId(info.did).slice(0, 4)}…${shortId(info.did).slice(-4)}`].filter(Boolean).join(" · ")}
            </span>
          </div>
        </div>
        <ol className="screen-pipe">
          {sourceList.length > 0 ? (
            <Stage
              done={failing === 0}
              bad={failing > 0}
              label={strings.nav.sources}
              value={`${sourceList.length - failing} / ${sourceList.length}`}
            />
          ) : (
            <Stage done label={s.statCollections} value={String(mine.length)} />
          )}
          <Stage done label={s.stored} value={s.placesCount(places.length)} />
          <Stage done={people > 0} half={people === 0} label={s.shared} value={s.peopleCount(people)} />
          <Stage
            done={info.recoveryKeySaved}
            bad={!info.recoveryKeySaved}
            label={s.backedUp}
            value={info.recoveryKeySavedAtMs ? dateShort(info.recoveryKeySavedAtMs) : s.notYet}
          />
        </ol>
      </section>

      {!capabilities.readOnly && !info.recoveryKeySaved && (
        <section className="oik-card screen-callout" aria-labelledby="backup">
          <Tile icon="key" tone="apricot" />
          <div className="screen-callout__text">
            <h2 id="backup" className="screen-callout__title">
              {strings.backup.bannerTitle}
            </h2>
            <p>{strings.backup.bannerBody}</p>
          </div>
          <Button variant="primary" onClick={() => navigate("/settings?backup=1")}>
            {strings.backup.backUpNow}
          </Button>
        </section>
      )}

      <div className="screen-kpis">
        <Figure
          to="/collections"
          icon="collection"
          tone="rose"
          label={s.statItems}
          count={items}
          note={s.inCollections(mine.length)}
        />
        <Figure
          to={capabilities.readOnly ? "/this-phone" : "/activity"}
          icon="person-plus"
          tone="sage"
          label={s.statReads}
          count={reads.data?.count}
          note={shares.data ? s.activeShares(activeShares) : undefined}
        />
        <Figure
          to={capabilities.readOnly ? "/this-phone" : "/settings"}
          icon={preferred ? PLACE_ICONS[preferred.type] : "computer"}
          tone="lavender"
          // The room left on the place, not what the whole disk has used:
          // most of that is not Oikome's.
          label={
            preferred?.freeBytes != null
              ? s.statFree(placeLabel(preferred))
              : s.statStored(preferred ? placeLabel(preferred) : strings.storage.thisComputer)
          }
          value={
            storages.data
              ? preferred?.freeBytes != null
                ? bytes(preferred.freeBytes)
                : strings.settings.storageCount(preferred?.spaces ?? 0)
              : undefined
          }
          note={preferred?.totalBytes != null && preferred.freeBytes != null ? s.ofTotal(bytes(preferred.totalBytes)) : undefined}
        />
      </div>

      <CardGrid
        cards={shown}
        editing={!capabilities.readOnly && editing}
        labelOf={(id) => choiceOf(id)?.label ?? id}
        render={renderCard}
        onChange={(cards) => void save(cards)}
        onAdd={() => setAdding(true)}
      />
      {!capabilities.readOnly && adding && (
        <AddCardDialog
          choices={available}
          shown={shown.map((card) => card.id)}
          chartSpaces={mine}
          homeCards={order}
          collections={list.map((space): CollectionChoice => ({
            space,
            label: collectionTitle(space),
            meta: (space.kind === "remote"
              ? [strings.collections.fromPerson(fromOf(space))]
              : [placeName(space), countOf(previews?.get(space.name))]
            )
              .filter(Boolean)
              .join(" · "),
            icon: space.kind === "remote" || space.inPlace ? "folder" : "collection",
          }))}
          onPublish={async (chart) => {
            const next = await client.publishHomeChart(chart);
            onInfo(next);
            return true;
          }}
          onPin={async (space) => {
            const next = await client.pinToHome({ space });
            onInfo(next);
            return true;
          }}
          onClose={() => setAdding(false)}
          onAdd={(choice) => {
            const pluginCard = pluginCards.find(({ choice: candidate }) => candidate.id === choice.id);
            if (pluginCard) {
              setAdding(false);
              setGranting({ ...pluginCard, choice });
              return;
            }
            void save([...shown, { id: choice.id, width: choice.width }]);
            toast(s.addedCard(choice.label));
          }}
        />
      )}
      {!capabilities.readOnly && granting && (
        <GrantCardDialog
          plugin={granting.plugin}
          card={granting.card}
          mine={mine}
          previews={previews}
          onClose={() => setGranting(undefined)}
          onAdded={() => {
            setGranting(undefined);
            plugins.reload();
            void save([...shown, { id: granting.choice.id, width: granting.choice.width }]);
            toast(s.addedCard(granting.choice.label));
          }}
        />
      )}
    </>
  );
}

function GrantCardDialog({
  plugin,
  card,
  mine,
  previews,
  onClose,
  onAdded,
}: {
  plugin: Plugin;
  card: PluginCardCapability;
  mine: SpaceSummary[];
  previews?: Map<string, Preview>;
  onClose: () => void;
  onAdded: () => void;
}) {
  const client = useClient();
  const grant = useAction();
  const [chosen, setChosen] = useState<Set<string>>(() => new Set(plugin.collections));
  const fits = (space: SpaceSummary) => {
    const preview = previews?.get(space.name);
    if (!preview) return false;
    const columns = previewColumnTypes(preview);
    return (card.shape === "any" || card.shape === preview.shape.view) && card.columns.every((column) => columns.includes(column));
  };
  const offered = mine.filter((space) => fits(space) || chosen.has(space.name));
  return (
    <Dialog
      title={card.name}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={grant.busy || chosen.size === 0}
            onClick={async () => {
              const saved = await grant.run(
                () => client.setPluginCollections({ id: plugin.id, collections: [...chosen] }),
                asSentence,
              );
              if (saved) onAdded();
            }}
          >
            {s.add}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{strings.plugins.wants(card.reads)}</p>
      <fieldset className="screen-plugin-reads">
        <legend className="oik-field__label">{strings.plugins.readsLabel}</legend>
        {offered.length === 0 ? (
          <p className="screen-help">{strings.plugins.noMatch}</p>
        ) : (
          <ul className="screen-lend-people">
            {offered.map((space) => (
              <li key={space.name}>
                <Checkbox
                  label={<span className="screen-cell-mono">{space.name}</span>}
                  checked={chosen.has(space.name)}
                  onChange={(on) => {
                    const next = new Set(chosen);
                    if (on) next.add(space.name);
                    else next.delete(space.name);
                    setChosen(next);
                  }}
                />
              </li>
            ))}
          </ul>
        )}
      </fieldset>
      {grant.error && <ErrorText>{grant.error}</ErrorText>}
    </Dialog>
  );
}

function placeLabel(place: StorageSummary): string {
  return place.name === null ? strings.storage.thisComputer : place.label;
}

function Stage({
  label,
  value,
  done,
  half,
  bad,
}: {
  label: string;
  value: string;
  done?: boolean;
  half?: boolean;
  bad?: boolean;
}) {
  return (
    <li className="screen-pipe__stage">
      <i className={bad ? "is-bad" : half ? "is-half" : done ? "is-done" : ""} aria-hidden="true" />
      <span className="screen-pipe__label">{label}</span>
      <span className="screen-pipe__value">{value}</span>
    </li>
  );
}

/** A figure at the top of Home; it opens the page that says more. A count counts up as it arrives. */
function Figure({
  to,
  icon,
  tone,
  label,
  value,
  count,
  note,
}: {
  to: string;
  icon: IconName;
  tone: TileTone;
  label: string;
  value?: string;
  count?: number;
  note?: string;
}) {
  const counted = useCountUp(count);
  const shown = counted !== undefined ? counted.toLocaleString(locale()) : value;
  return (
    <Link to={to} className="oik-card screen-figure screen-lift">
      <span className="screen-figure__top">
        <Tile icon={icon} tone={tone} />
        {note && <span className="screen-figure__note">{note}</span>}
      </span>
      <span className="oik-label">{label}</span>
      {shown === undefined ? (
        <span className="screen-figure__value oik-skel" aria-hidden="true" />
      ) : (
        <span className="screen-figure__value">{shown}</span>
      )}
    </Link>
  );
}

/** A card with a head: a label, a link on the right. */
function Panel({
  title,
  link,
  className,
  children,
}: {
  title: string;
  link?: { to: string; label: string };
  className?: string;
  children: ReactNode;
}) {
  return (
    <section className={`oik-card screen-panel ${className ?? ""}`} aria-label={title}>
      <header className="screen-panel__head">
        <h2 className="oik-label">{title}</h2>
        {link && (
          <Link to={link.to} className="screen-see-all">
            {link.label}
            <Icon name="chevron" />
          </Link>
        )}
      </header>
      {children}
    </section>
  );
}

/** The sign of a recent item: a file by what it is, a row by how its table reads. */
function recentIcon({ view, item }: Recent): IconName {
  if (item.fileKind === "note") return "note";
  if (item.fileKind === "table") return "table";
  if (item.fileKind === "image") return "photo";
  if (item.fileKind === "other") {
    if (/\.(?:mp4|m4v|mov|webm|mkv)$/i.test(item.name ?? "")) return "video";
    if (/\.(?:mp3|m4a|wav|flac|ogg|aac)$/i.test(item.name ?? "")) return "audio";
    return "collection";
  }
  return view === "notes" ? "note" : view === "series" ? "activity" : "table";
}

function RecentRow({ recent, tone }: { recent: Recent; tone: TileTone }) {
  const { space, view, item } = recent;
  const meta = [space.name, itemDate(item)].filter(Boolean).join(" · ");
  return (
    <li>
      <Link to={`/collections/${encodeURIComponent(space.name)}`} className="screen-list__row">
        {item.image ? (
          <img className="screen-list__thumb" src={item.image} alt="" decoding="async" />
        ) : (
          <Tile icon={recentIcon(recent)} tone={tone} />
        )}
        <span className="screen-list__text">
          <span className="screen-list__title">{item.name ?? firstLine(item.text) ?? space.name}</span>
          <span className="screen-list__meta">{meta}</span>
        </span>
        {view === "table" && item.detail && <span className="screen-list__value">{item.detail}</span>}
      </Link>
    </li>
  );
}

function LogRow({ item }: { item: AccessItem }) {
  return (
    <li className="screen-list__row">
      <Avatar name={who(item)} small />
      <span className="screen-list__text">
        <span className="screen-list__title">{sentence(item)}</span>
        <span className="screen-list__meta">{ago(item.atMs)}</span>
      </span>
      <Status kind={item.outcome === "allowed" ? "ok" : "bad"}>
        {item.outcome === "allowed" ? strings.activity.allowed : strings.activity.refused}
      </Status>
    </li>
  );
}

function PlaceRow({ place }: { place: StorageSummary }) {
  const used =
    place.totalBytes && place.freeBytes != null
      ? (place.totalBytes - place.freeBytes) / place.totalBytes
      : undefined;
  const meta = [strings.settings.storageCount(place.spaces), place.encrypted ? strings.settings.encrypted : null]
    .filter(Boolean)
    .join(" · ");
  return (
    <li className="screen-list__row">
      <Tile icon={PLACE_ICONS[place.type]} tone="stone" />
      <span className="screen-list__text">
        <span className="screen-list__title">
          {placeLabel(place)}
          {place.isDefault && <span className="oik-tag screen-tag-inline">{strings.storage.isDefault}</span>}
        </span>
        <span className="screen-list__meta">{meta}</span>
      </span>
      <span className="screen-room-mini">
        <span className="screen-room-mini__figure">
          {place.freeBytes != null ? s.freeShort(bytes(place.freeBytes)) : "—"}
        </span>
        {used !== undefined && (
          <span className="screen-bar">
            <i style={{ width: `${Math.max(2, used * 100)}%` }} />
          </span>
        )}
      </span>
    </li>
  );
}
