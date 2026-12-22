// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The Oikome app: the shell around the screens, and which screen a path
// shows. Every platform (the web now, desktop and phone later) renders this
// with its own NodeClient.

import { useEffect, useLayoutEffect, useState } from "react";
import type { ReactNode } from "react";
import { Button, Card, EmptyState, ErrorText, Icon, Menu, Status, ToastProvider } from "@oikome/ui";
import type { IconName } from "@oikome/ui";
import type { NodeClient, NodeInfo, StorageSummary } from "@oikome/client";
import { collectionTitle } from "./covers";
import { onApple } from "./desktop";
import { folderOf, folderPath } from "./item";
import { CapabilitiesProvider, ClientProvider, useClient, useLoad } from "./data";
import type { Loaded } from "./data";
import { StatusBell, StatusScreen } from "./screens/Status";
import { EMPTY_STATUS, loadStatus, notifyNewAttention } from "./status";
import type { StatusData } from "./status";
import { usedOfTotal } from "./format";
import { Palette } from "./palette";
import { BackLink, Marquee } from "./parts";
import { useLanguage } from "./i18n/languages";
import { INVITES_PATH, useWaitingInvites } from "./invites";
import { NetworkStatus } from "./network";
import { PhoneBanner, PhoneGate, PhoneUnreachable, ThisPhone } from "./mobile";
import type { PhonePlatform } from "./mobile";
import { Link, navigate, previousPage, useLocation } from "./router";
import { Activity } from "./screens/Activity";
import { Assistants } from "./screens/Assistants";
import { SkillDetail, Skills, SKILLS_PATH } from "./screens/Skills";
import { Plugins } from "./screens/Plugins";
import { GROUP_KEYS, groupTitle, PluginGroup } from "./screens/PluginBrowse";
import { useWaitingUpdates } from "./catalog";
import { SourceDetail } from "./screens/SourceDetail";
import { placeName, Sources } from "./screens/Sources";
import { Collection } from "./screens/Collection";
import { Collections } from "./screens/Collections";
import { FilterPage } from "./screens/FilterPage";
import { TagPage } from "./screens/TagPage";
import { TagsPage } from "./screens/TagsPage";
import { Home } from "./screens/Home";
import { Onboarding } from "./screens/Onboarding";
import { Settings } from "./screens/Settings";
import { PlaceDetail, placePath, THIS_COMPUTER } from "./screens/Place";
import { Invites } from "./screens/Invites";
import { CONTACTS_PATH, ContactsPage } from "./screens/Contacts";
import { Sharing } from "./screens/Sharing";
import { PublicPage } from "./screens/PublicPage";
import { strings } from "./strings";

export function App({ client, phone }: { client: NodeClient; phone?: PhonePlatform }) {
  // A new language draws the app again from the start, so every word,
  // date and number is in it.
  const language = useLanguage();
  const path = window.location.pathname;
  const publicPage = !phone && /^\/public\/[0-9a-f]{64}\/?$/.test(path);
  return (
    <ClientProvider client={client}>
      <CapabilitiesProvider value={phone ? {
        readOnly: true,
        platform: "ios",
        pluginUrl: (id, entry) => `oikome-plugin://localhost/plugins/${encodeURIComponent(id)}/${entry}`,
      } : { readOnly: false }}>
        <ToastProvider>
          {publicPage ? (
            <PublicPage key={language} id={path.slice("/public/".length, "/public/".length + 64)} />
          ) : phone ? (
            <PhoneGate platform={phone}><Root key={language} phone={phone} /></PhoneGate>
          ) : (
            <Root key={language} />
          )}
        </ToastProvider>
      </CapabilitiesProvider>
    </ClientProvider>
  );
}

interface NavItem {
  to: string;
  label: string;
  icon: IconName;
  /** Pages under this one, shown when it is open; it has no page of its own. */
  children?: NavItem[];
}

/** A page, with the group it is listed under in the sidebar. */
type Page = NavItem & { group?: NavItem };

const AGENTS_PATH = "/agents";
const MCP_PATH = "/agents/mcp";

// Functions, so their labels are those of the language in use.
const NAV = (): NavItem[] => [
  { to: "/", label: strings.nav.home, icon: "home" },
  { to: "/collections", label: strings.nav.collections, icon: "collection" },
  { to: "/sources", label: strings.nav.sources, icon: "download" },
  { to: "/sharing", label: strings.nav.sharing, icon: "person-plus" },
  {
    to: AGENTS_PATH,
    label: strings.nav.agents,
    icon: "ai",
    children: [
      { to: MCP_PATH, label: strings.nav.mcp, icon: "ai" },
      { to: SKILLS_PATH, label: strings.nav.skills, icon: "ai" },
    ],
  },
  { to: "/plugins", label: strings.nav.plugins, icon: "plugin" },
  { to: "/activity", label: strings.nav.activity, icon: "activity" },
];
/** At the foot of the sidebar, as settings usually are. */
const FOOT = (): NavItem[] => [{ to: "/settings", label: strings.nav.settings, icon: "sliders" }];
/** On a phone, the pages at the bottom of the screen; the rest are under More. */
const TABS = ["/", "/collections", "/sharing"];

/** Every page the sidebar lists, those in a group in its place. */
function pages(items: NavItem[] = [...NAV(), ...FOOT()]): Page[] {
  return items.flatMap((item) => (item.children ? item.children.map((child) => ({ ...child, group: item })) : [item]));
}

/** The section a path belongs to: Home only for "/" itself. */
function sectionOf(path: string): Page | undefined {
  if (path === "/status") return { to: "/status", label: strings.status.title, icon: "bell" };
  return pages().find((item) =>
    item.to === "/" ? path === "/" : path === item.to || path.startsWith(`${item.to}/`),
  );
}

function Root({ phone }: { phone?: PhonePlatform }) {
  const client = useClient();
  const { path, query } = useLocation();
  const status = useLoad(() => (phone ? Promise.resolve(EMPTY_STATUS) : loadStatus(client)), [path, phone]);
  const node = useLoad(async () => {
    const [info, spaces] = await Promise.all([client.nodeInfo(), client.listSpaces()]);
    return { info, firstRun: !phone && !info.name && !info.recoveryKeySaved && spaces.length === 0 };
  }, []);
  const [info, setInfo] = useState<NodeInfo>();
  const [onboarding, setOnboarding] = useState<boolean>();

  useEffect(() => {
    if (!node.data) return;
    setInfo(node.data.info);
    setOnboarding((current) => current ?? node.data?.firstRun);
  }, [node.data]);
  useEffect(() => {
    if (phone) return;
    const timer = window.setInterval(status.reload, 30_000);
    return () => window.clearInterval(timer);
  }, [phone, status.reload]);
  useEffect(() => {
    if (phone || !status.data) return;
    void notifyNewAttention(status.data.issues);
  }, [phone, status.data]);

  if (node.error && phone) return <PhoneUnreachable error={node.error} onRetry={node.reload} />;
  if (node.error) {
    return (
      <main className="screen-onboarding">
        <Card className="screen-onboarding__card">
          <ErrorText>{node.error}</ErrorText>
          <Button onClick={node.reload}>{strings.common.retry}</Button>
        </Card>
      </main>
    );
  }
  // The first answer takes a moment on a local node: show the bare ground
  // rather than flashing a "Loading" line.
  if (!info || onboarding === undefined) return null;
  if (onboarding || path === "/onboarding") {
    return (
      <Onboarding
        info={info}
        onInfo={setInfo}
        google={path === "/onboarding" ? query.get("google") : null}
        onFinished={() => {
          setOnboarding(false);
          navigate("/", { replace: true });
        }}
      />
    );
  }

  // A See All page of Browse: /plugins/oikome, /plugins/popular, /plugins/new.
  const pluginGroup = GROUP_KEYS.find((key) => path === `/plugins/${key}`);
  const tagName = tagOfPath(path);
  const filterName = filterOfPath(path);
  const section = phone && path === "/this-phone"
    ? { to: "/this-phone", label: strings.mobile.thisPhone, icon: "computer" as IconName }
    : sectionOf(path);
  let screen: ReactNode;
  if (phone && path === "/this-phone") {
    screen = <ThisPhone info={info} />;
  } else if (phone && !["/", "/collections"].includes(path) && !path.startsWith("/collections/")) {
    screen = (
      <Card><EmptyState title={strings.notFound.title} action={<Link to="/">{strings.nav.home}</Link>} /></Card>
    );
  } else if (path === "/") {
    screen = <Home info={info} onInfo={setInfo} />;
  } else if (path === "/collections") {
    screen = <Collections startCreating={query.get("new") === "1"} />;
  } else if (tagName === "") {
    screen = <TagsPage />;
  } else if (tagName !== undefined) {
    screen = <TagPage key={tagName} name={tagName} />;
  } else if (filterName !== undefined) {
    screen = <FilterPage key={filterName} name={filterName} />;
  } else if (path.startsWith("/collections/")) {
    let name = path.slice("/collections/".length);
    try {
      name = decodeURIComponent(name);
    } catch {
      // A malformed address names no collection; the page says so.
    }
    screen = (
      <Collection
        key={name}
        name={name}
        item={{ table: query.get("table"), key: query.getAll("item") }}
        folder={folderOf(query)}
      />
    );
  } else if (path === INVITES_PATH) {
    screen = <Invites />;
  } else if (path === CONTACTS_PATH) {
    screen = <ContactsPage key={query.get("group") ?? ""} info={info} group={query.get("group") ?? undefined} />;
  } else if (path === "/sharing") {
    screen = (
      <Sharing
        info={info}
        startAdding={query.get("add") === "1"}
        startSharing={query.get("share") === "1"}
        startInviting={query.get("invite") === "1"}
        startLending={query.get("lend") === "1"}
      />
    );
  } else if (path === "/sources") {
    screen = <Sources startAdding={query.get("add") === "1"} />;
  } else if (path.startsWith("/sources/")) {
    const name = decodeSafe(path.slice("/sources/".length));
    screen = <SourceDetail key={name} name={name} />;
  } else if (path.startsWith("/places/")) {
    const name = decodeSafe(path.slice("/places/".length));
    screen = <PlaceDetail key={name} name={name} />;
  } else if (path === AGENTS_PATH) {
    screen = <Redirect to={MCP_PATH} />;
  } else if (path === MCP_PATH) {
    screen = <Assistants startConnecting={query.get("connect") === "1"} />;
  } else if (path === SKILLS_PATH) {
    screen = <Skills tab={query.get("tab") === "contacts" ? "contacts" : "yours"} startAdding={query.get("add") === "1"} />;
  } else if (path.startsWith(`${SKILLS_PATH}/`)) {
    const name = decodeSafe(path.slice(SKILLS_PATH.length + 1));
    screen = <SkillDetail key={name} name={name} />;
  } else if (path === "/plugins") {
    screen = <Plugins tab={query.get("tab") === "browse" ? "browse" : "installed"} />;
  } else if (pluginGroup) {
    screen = <PluginGroup key={pluginGroup} group={pluginGroup} />;
  } else if (path === "/activity") {
    screen = <Activity />;
  } else if (path === "/status") {
    screen = <StatusScreen loaded={status} />;
  } else if (path === "/settings") {
    screen = (
      <Settings
        info={info}
        onInfo={setInfo}
        backup={query.get("backup") === "1"}
        section={query.get("section")}
        google={query.get("google")}
      />
    );
  } else {
    screen = (
      <Card>
        <EmptyState
          title={strings.notFound.title}
          action={<Link to="/">{strings.nav.home}</Link>}
        />
      </Card>
    );
  }

  const sub = pluginGroup
    ? groupTitle(pluginGroup)
    : tagName !== undefined
    ? tagName
    : filterName !== undefined
    ? filterName
    : path.startsWith("/collections/")
    ? decodeSafe(path.slice("/collections/".length))
    : path.startsWith("/sources/")
      ? decodeSafe(path.slice("/sources/".length))
      : path.startsWith("/places/")
        ? decodeSafe(path.slice("/places/".length))
        : path.startsWith(`${SKILLS_PATH}/`)
        ? decodeSafe(path.slice(SKILLS_PATH.length + 1))
        : path === INVITES_PATH
          ? strings.sharing.invitesLabel
          : path === CONTACTS_PATH
            ? strings.sharing.contacts
            : undefined;
  return (
    <Shell info={info} current={section?.to} path={path} sub={sub} folder={folderOf(query)} phone={phone} status={status}>
      {screen}
    </Shell>
  );
}

/** Goes on to another address, in place of this one. */
function Redirect({ to }: { to: string }) {
  useEffect(() => navigate(to, { replace: true }), [to]);
  return null;
}

function decodeSafe(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** The tag named by a path, when this is a tag page. */
function tagOfPath(path: string): string | undefined {
  const prefix = "/collections/tags/";
  return path.startsWith(prefix) ? decodeSafe(path.slice(prefix.length)) : undefined;
}

/** The saved filter named by a path, when this is a filter page. */
function filterOfPath(path: string): string | undefined {
  const prefix = "/collections/filters/";
  return path.startsWith(prefix) ? decodeSafe(path.slice(prefix.length)) : undefined;
}

const PLACE_KEY = "oikome.place";

/** The place the sidebar's card shows, as this browser last chose it. */
function rememberedPlace(): string | null {
  try {
    return localStorage.getItem(PLACE_KEY);
  } catch {
    return null;
  }
}

function placeLabel(place: StorageSummary): string {
  return place.name === null ? strings.storage.thisComputer : place.label;
}

/** How full a place is, 0 to 1, where it says. */
function usedShare(place: StorageSummary): number | undefined {
  return place.totalBytes && place.freeBytes !== null && place.totalBytes > 0
    ? (place.totalBytes - place.freeBytes) / place.totalBytes
    : undefined;
}

/** Where collections are kept, under the pages; picking one shows its room below. */
function PlaceList({
  places,
  current,
  onPick,
}: {
  places: StorageSummary[];
  current?: StorageSummary;
  onPick: (place: StorageSummary) => void;
}) {
  if (places.length === 0) return null;
  return (
    <div className="screen-places">
      <span className="oik-label screen-places__title">{strings.nav.places}</span>
      <ul className="screen-places__list">
        {places.map((place) => (
          <li key={place.name ?? ""}>
            <button
              type="button"
              className="screen-place"
              aria-pressed={place === current}
              onClick={() => onPick(place)}
            >
              <Status kind={place.spaces > 0 ? "ok" : "idle"}>
                <Marquee>{placeLabel(place)}</Marquee>
              </Status>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The room on the place picked: used of total, and a bar. */
function RoomCard({ place }: { place?: StorageSummary }) {
  if (!place) return null;
  const used = usedShare(place);
  return (
    <div className="screen-room" aria-live="polite">
      <div className="screen-room__head">
        <Marquee className="oik-label oik-label--asis">{placeLabel(place)}</Marquee>
        <span className="screen-room__figure">
          {place.totalBytes != null && place.freeBytes != null
            ? usedOfTotal(place.totalBytes - place.freeBytes, place.totalBytes)
            : strings.settings.storageCount(place.spaces)}
        </span>
      </div>
      {used !== undefined ? (
        <div className="screen-bar" role="img" aria-label={strings.storage.usedShare(Math.round(used * 100))}>
          <i key={place.name ?? ""} style={{ width: `${Math.max(2, used * 100)}%` }} />
        </div>
      ) : (
        <span className="screen-room__note">
          {place.encrypted ? strings.settings.encrypted : strings.storage.noRoom}
        </span>
      )}
    </div>
  );
}

function NavList({
  items,
  current,
  counts = {},
  alerts = {},
}: {
  items: NavItem[];
  current?: string;
  counts?: Record<string, number | undefined>;
  /** What waits for you there, as a badge: invites on Sharing. */
  alerts?: Record<string, { count: number; label: string } | undefined>;
}) {
  return (
    <ul className="screen-nav">
      {items.map((item) => {
        if (item.children) return <NavGroup key={item.to} item={item} current={current} />;
        const alert = alerts[item.to];
        return (
          <li key={item.to}>
            <Link to={item.to} className="screen-nav__item" current={item.to === current}>
              <Icon name={item.icon} />
              {item.label}
              {alert ? (
                <span className="screen-nav__count screen-nav__count--alert">
                  {/* As most apps do, past 99 the badge stops growing; its words say how many. */}
                  <span aria-hidden="true">{alert.count > 99 ? "99+" : alert.count}</span>
                  <span className="oik-visually-hidden">
                    {" "}
                    {alert.label}
                  </span>
                </span>
              ) : (
                counts[item.to] !== undefined && <span className="screen-nav__count">{counts[item.to]}</span>
              )}
            </Link>
          </li>
        );
      })}
    </ul>
  );
}

/** Whether this browser keeps a group of the sidebar open. */
function rememberedOpen(group: string): boolean | undefined {
  try {
    const kept = localStorage.getItem(`oikome.nav.${group}`);
    return kept === null ? undefined : kept === "open";
  } catch {
    return undefined;
  }
}

/**
 * A group of pages in the sidebar (Agents: MCP and Skills), opened and
 * closed in place and remembered by this browser; it opens by itself on
 * one of its pages. Closed there, the group stands for the page.
 */
function NavGroup({ item, current }: { item: NavItem; current?: string }) {
  const key = item.to.replace(/^\//, "");
  const within = item.children?.some((child) => child.to === current) ?? false;
  const [open, setOpen] = useState(() => rememberedOpen(key) ?? within);
  const listId = `nav-${key}`;
  useEffect(() => {
    if (within) setOpen(true);
  }, [within]);
  const toggle = () => {
    const next = !open;
    setOpen(next);
    try {
      localStorage.setItem(`oikome.nav.${key}`, next ? "open" : "closed");
    } catch {
      // Not remembered in a private window: it still opens and closes.
    }
  };
  return (
    <li>
      <button
        type="button"
        className="screen-nav__item screen-nav__group"
        aria-expanded={open}
        aria-controls={listId}
        data-current={!open && within ? "true" : undefined}
        onClick={toggle}
      >
        <Icon name={item.icon} />
        {item.label}
        <span className={open ? "screen-nav__disclosure screen-nav__disclosure--open" : "screen-nav__disclosure"} aria-hidden="true">
          <Icon name="chevron" />
        </span>
      </button>
      {open && (
        <ul id={listId} className="screen-nav screen-nav__children">
          {item.children?.map((child) => (
            <li key={child.to}>
              <Link to={child.to} className="screen-nav__item screen-nav__child" current={child.to === current}>
                {child.label}
              </Link>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** A phone's pages, at the bottom within reach of a thumb: Home,
 * Collections and Sharing, and More for the others. Hidden on wider
 * screens, where the sidebar lists every page. */
function TabBar({ current, collections, phone }: { current?: string; collections?: number; phone?: PhonePlatform }) {
  const all: Page[] = phone
    ? [...NAV().filter((item) => item.to === "/" || item.to === "/collections"), { to: "/this-phone", label: strings.mobile.thisPhone, icon: "computer" as IconName }]
    : pages();
  const tabs = all.filter((item) => TABS.includes(item.to));
  const rest = all.filter((item) => !TABS.includes(item.to));
  const inMore = rest.some((item) => item.to === current);
  return (
    <nav className="screen-tabbar" aria-label={strings.nav.label}>
      {tabs.map((item) => (
        <Link key={item.to} to={item.to} className="screen-tabbar__tab" current={item.to === current}>
          <Icon name={item.icon} />
          <span className="screen-tabbar__label">{item.label}</span>
          {item.to === "/collections" && collections !== undefined && (
            <span className="oik-visually-hidden">{` (${collections})`}</span>
          )}
        </Link>
      ))}
      <span className={inMore ? "screen-tabbar__more screen-tabbar__more--current" : "screen-tabbar__more"}>
        <Menu
          label={strings.nav.more}
          trigger={{ icon: "more", text: strings.nav.more }}
          items={rest.map((item) => ({
            label: item.label,
            icon: item.group ? undefined : item.icon,
            section: item.group?.label,
            checked: item.to === current ? true : undefined,
            onSelect: () => navigate(item.to),
          }))}
        />
      </span>
    </nav>
  );
}

function Shell({
  info,
  current,
  path,
  sub,
  folder,
  children,
  phone,
  status,
}: {
  info: NodeInfo;
  current?: string;
  path: string;
  /** A collection's name, when its page is open. */
  sub?: string;
  /** The folder open in a collection viewed in place; `""` is its top. */
  folder: string;
  children: ReactNode;
  phone?: PhonePlatform;
  status: Loaded<StatusData>;
}) {
  const client = useClient();
  const name = info.name || strings.defaultName;
  const host = info.host || name;
  const navigation = phone
    ? [...NAV().filter((item) => item.to === "/" || item.to === "/collections"), { to: "/this-phone", label: strings.mobile.thisPhone, icon: "computer" as IconName }]
    : [...NAV(), ...FOOT()];
  const section = path === "/status" ? undefined : pages(navigation).find((item) => item.to === current);
  const sectionLabel = path === "/status" ? strings.status.title : section?.label;
  const spaces = useLoad(() => client.listSpaces(), [path]);
  const sources = useLoad(() => client.listSources(), [path]);
  // Invites contacts delivered, on Sharing; a phone shows none.
  const invites = useWaitingInvites(!phone);
  // Plugin updates waiting for the owner, on Plugins; a phone shows none.
  const updates = useWaitingUpdates(!phone, path);
  // A source is called by its file or folder, as on its page.
  const source = path.startsWith("/sources/") ? sources.data?.find((x) => x.name === sub) : undefined;
  const storages = useLoad(() => client.listStorages(), [path]);
  // A place's page is called by the place's name.
  const opened = path.startsWith("/places/")
    ? storages.data?.find((x) => (x.name ?? THIS_COMPUTER) === sub)
    : undefined;
  // A folder viewed in place is called by the folder's own name, as on its page.
  const collection =
    tagOfPath(path) === undefined && filterOfPath(path) === undefined && path.startsWith("/collections/")
      ? spaces.data?.find((x) => x.name === sub)
      : undefined;
  const subLabel = source
    ? placeName(source.place)
    : opened
      ? placeLabel(opened)
      : collection
        ? collectionTitle(collection)
        : sub;
  const [picked, setPicked] = useState<string | null>(rememberedPlace);
  const [searching, setSearching] = useState(false);
  const places = storages.data ?? [];
  const place =
    opened ?? places.find((x) => (x.name ?? "") === picked) ?? places.find((x) => x.isDefault) ?? places[0];
  // A place picked shows its room below and opens its page, as the prototype's.
  const pick = (next: StorageSummary) => {
    const key = next.name ?? "";
    setPicked(key);
    try {
      localStorage.setItem(PLACE_KEY, key);
    } catch {
      // Not remembered in a private window: the card still switches.
    }
    navigate(placePath(next));
  };
  // ⌘K (Ctrl+K) opens the palette from anywhere.
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearching(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => {
    const label = path === "/status" ? strings.status.title : pages().find((item) => item.to === current)?.label;
    document.title = label ? `${label} · ${strings.brand}` : strings.brand;
  }, [current, path]);

  return (
    <div className={`screen-shell${phone ? " screen-shell--phone" : ""}`}>
      <a className="screen-skip" href="#main">
        {strings.common.skip}
      </a>
      <aside className="screen-sidebar">
        <div className="screen-sidebar__inner">
          <div className="screen-brand">
            <span className="screen-brand__mark" aria-hidden="true">
              <Icon name="mark" />
            </span>
            <span className="screen-brand__text">
              <span className="screen-brand__name">{strings.brand}</span>
              <span className="screen-brand__sub" translate="no">
                {host}
              </span>
            </span>
            {!phone && <NetworkStatus className="screen-network--brand" />}
          </div>
          <button type="button" className="screen-search" onClick={() => setSearching(true)}>
            <Icon name="search" />
            <span>{strings.palette.open_}</span>
            <kbd>{onApple() ? "⌘K" : `${strings.palette.ctrl}+K`}</kbd>
          </button>
          <nav className="screen-sidebar__nav" aria-label={strings.nav.label}>
            <NavList
              items={phone ? navigation.slice(0, -1) : NAV()}
              current={current}
              counts={{ "/collections": spaces.data?.length, "/sources": sources.data?.length || undefined }}
              alerts={{
                "/sharing": invites ? { count: invites, label: strings.sharing.invitesWaiting(invites) } : undefined,
                "/plugins": updates ? { count: updates, label: strings.plugins.updatesWaiting(updates) } : undefined,
              }}
            />
          </nav>
          {!phone && <PlaceList places={places} current={place} onPick={pick} />}
          <div className="screen-sidebar__foot">
            <nav aria-label={strings.nav.more}>
              <NavList items={phone ? navigation.slice(-1) : FOOT()} current={current} />
            </nav>
            {!phone && <RoomCard place={place} />}
            {/* The data center this page is served by: it runs here, on this computer. */}
            <div className="screen-node">
              <span className="screen-node__mark" aria-hidden="true">
                {name.trim().charAt(0).toUpperCase()}
              </span>
              <span className="screen-node__text">
                <span className="screen-node__name">{name}</span>
                <Status kind="ok">{strings.nav.runningShort}</Status>
              </span>
            </div>
          </div>
        </div>
      </aside>
      <main id="main" tabIndex={-1} className="screen-main">
        <div className="screen-top">
          <nav className="screen-crumb" aria-label={strings.nav.crumb}>
            <span className="screen-crumb__root" translate="no">
              {host}
            </span>
            {section?.group && (
              <>
                <span className="screen-crumb__sep" aria-hidden="true">/</span>
                <span className="screen-crumb__group">{section.group.label}</span>
              </>
            )}
            {sectionLabel && current !== "/" && (
              <>
                <span className="screen-crumb__sep" aria-hidden="true">/</span>
                {collection?.inPlace && previousPage()?.split("?")[0] === path ? (
                  // Its folders have addresses of their own: from another
                  // folder of it, the way out is the section, not Back.
                  <Link to={current ?? "/"} className="screen-crumb__link screen-back">
                    {sectionLabel}
                  </Link>
                ) : sub ? (
                  <BackLink bare parent={current ?? "/"} parentLabel={sectionLabel} />
                ) : (
                  <span className="screen-crumb__here" aria-current="page">{sectionLabel}</span>
                )}
              </>
            )}
            {current === "/" && (
              <>
                <span className="screen-crumb__sep" aria-hidden="true">/</span>
                <span className="screen-crumb__here" aria-current="page">{strings.nav.home}</span>
              </>
            )}
            {sub && (
              <>
                <span className="screen-crumb__sep" aria-hidden="true">/</span>
                {collection?.inPlace ? (
                  // A folder viewed in place goes on into its folders, each a
                  // way back up: the page has no path bar of its own.
                  [subLabel, ...(folder ? folder.split("/") : [])].map((part, i, parts) =>
                    i === parts.length - 1 ? (
                      <span key={i} className="screen-crumb__here" aria-current="page" translate="no">
                        {part}
                      </span>
                    ) : (
                      <span key={i} className="screen-crumb__up">
                        <Link
                          to={folderPath(collection.name, parts.slice(1, i + 1).join("/"))}
                          className="screen-crumb__link"
                        >
                          <span translate="no">{part}</span>
                        </Link>
                        <span className="screen-crumb__sep" aria-hidden="true">/</span>
                      </span>
                    ),
                  )
                ) : (
                  <span className="screen-crumb__here screen-crumb__here--mono" aria-current="page" translate="no">
                    {subLabel}
                  </span>
                )}
              </>
            )}
          </nav>
          {!phone && <NetworkStatus className="screen-network--top" />}
          {!phone && <StatusBell loaded={status} />}
          <button
            type="button"
            className="oik-icon-button screen-top__search"
            aria-label={strings.palette.title}
            title={strings.palette.title}
            onClick={() => setSearching(true)}
          >
            <Icon name="search" />
          </button>
        </div>
        {phone && <PhoneBanner />}
        {/* Keyed by the page, so each page comes in as the prototype's do. */}
        <div key={path} className="screen-page">
          {children}
        </div>
      </main>
      <TabBar current={current} collections={spaces.data?.length} phone={phone} />
      {searching && <Palette onClose={() => setSearching(false)} />}
    </div>
  );
}
