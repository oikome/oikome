// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Plugins (M10): two tabs. Installed lists the packages here by what they
// offer, with their state and the updates that wait for the owner; Browse
// (PluginBrowse.tsx) is the catalog the data center keeps. Installation
// grants no data and places no card; each capability is configured apart.

import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import {
  Banner,
  Button,
  Checkbox,
  ConfirmDialog,
  Dialog,
  ErrorText,
  Icon,
  Segmented,
  Status,
  Tile,
  useToast,
} from "@oikome/ui";
import type { StatusKind } from "@oikome/ui";
import type { Plugin, PluginCategory, PluginPlatform, SpaceSummary } from "@oikome/client";
import { loadPreview } from "../content";
import type { View } from "../content";
import { inLanguage, previewColumnTypes } from "../plugins";
import { asSentence, useAction, useClient, useLoad } from "../data";
import type { Describe } from "../data";
import { ScreenHeader } from "../parts";
import { FolderBrowser } from "../storage";
import { NetworkSiteList, PluginNetworkConsent } from "./NotionSource";
import { strings } from "../strings";
import { ago, listNames } from "../format";
import { categoryName, kindIcon, kindsOf, noticeText, pluginsChanged, waiting } from "../catalog";
import { navigate } from "../router";
import { Browse, browsePath } from "./PluginBrowse";

const s = strings.plugins;

export type PluginsTab = "installed" | "browse";

/** What a collection holds, as a plugin would see it: its view and its kinds of column. */
interface Holds {
  view: View;
  columns: Set<string>;
}

/** The collections of one's own, each with what it holds. */
function useCollectionViews() {
  const client = useClient();
  const spaces = useLoad(() => client.listSpaces(), []);
  const [views, setViews] = useState<Map<string, Holds>>();
  useEffect(() => {
    if (!spaces.data) return;
    let current = true;
    const mine = spaces.data.filter((space) => space.kind !== "remote");
    Promise.all(mine.map((space) => loadPreview(client, space).catch(() => undefined))).then((loaded) => {
      if (!current) return;
      const map = new Map<string, Holds>();
      loaded.forEach((preview, i) => {
        const name = mine[i]!.name;
        const columns = preview ? previewColumnTypes(preview) : [];
        map.set(name, { view: preview?.shape.view ?? "table", columns: new Set(columns) });
      });
      setViews(map);
    });
    return () => {
      current = false;
    };
  }, [client, spaces.data]);
  const mine: SpaceSummary[] = (spaces.data ?? []).filter((space) => space.kind !== "remote");
  return { mine, views };
}

/** Whether a collection is the kind a plugin's first card reads. */
function fits(plugin: Plugin, holds: Holds | undefined): boolean {
  if (!holds) return false;
  return (plugin.shape === "any" || plugin.shape === holds.view) && plugin.columns.every((c) => holds.columns.has(c));
}

function PluginName({ plugin, platform }: { plugin: Plugin; platform?: PluginPlatform }) {
  return (
    <span className="screen-plugin-name__name">
      {plugin.name}
      {platform && plugin.platforms[platform] === "beta" && <span className="oik-tag screen-tag-inline">{s.beta}</span>}
    </span>
  );
}

/** An installed plugin's state, in a word and a glyph: what stops it first, then what waits. */
export function stateOf(plugin: Plugin): { kind: StatusKind; label: string } {
  const m = plugin.management;
  if (!m) return { kind: "ok", label: s.installed };
  if (m.state === "blocked") return { kind: "bad", label: s.stateBlocked };
  if (m.state === "notCompatible") return { kind: "bad", label: s.stateNotCompatible };
  if (m.state === "disabled") return { kind: "off", label: s.stateDisabled };
  if (m.update?.needsApproval) return { kind: "bad", label: s.stateApproval };
  if (m.update) return { kind: "idle", label: s.stateUpdate };
  if (m.removed) return { kind: "idle", label: s.stateRemoved };
  if (m.deprecated) return { kind: "idle", label: s.stateDeprecated };
  return { kind: "ok", label: s.installed };
}

/** Where Browse was last left, so coming back to the tab finds it there. */
let lastBrowse = browsePath(new URLSearchParams());

export function Plugins({ tab }: { tab: PluginsTab }) {
  const client = useClient();
  const toast = useToast();
  const node = useLoad(() => client.nodeInfo(), []);
  const platform = node.data?.platform as PluginPlatform | undefined;
  const plugins = useLoad(async () => (await client.listPlugins()).map(inLanguage), []);
  // The catalog's state: when it was read and its categories.
  const catalog = useLoad(() => client.browsePlugins({ perPage: 1 }), []);
  const { mine, views } = useCollectionViews();
  const check = useAction();
  const inspect = useAction();
  const [askFolder, setAskFolder] = useState(false);
  const [browsing, setBrowsing] = useState(false);
  const [adding, setAdding] = useState<{ plugin: Plugin; path: string }>();
  // Browse loads again after a check or an addition.
  const [round, setRound] = useState(0);
  const categories = catalog.data?.categories ?? [];

  useEffect(() => {
    if (tab === "browse") lastBrowse = window.location.pathname + window.location.search;
  });

  const changed = () => {
    plugins.reload();
    catalog.reload();
    setRound((n) => n + 1);
    pluginsChanged();
  };

  const checkNow = async () => {
    const done = await check.run(() => client.checkPlugins(), asSentence);
    if (!done) return;
    toast(
      done.updated.length > 0
        ? s.checkedUpdated(done.updated.length)
        : done.waiting > 0
          ? s.checkedWaiting(done.waiting)
          : s.upToDate,
    );
    changed();
  };

  const checkedAt = catalog.data?.checkedAtMs;
  return (
    <>
      <ScreenHeader title={s.title} lede={s.lede}>
        <Button icon="folder" onClick={() => setAskFolder(true)}>
          {s.addFromFolder}
        </Button>
      </ScreenHeader>
      <div className="screen-plugins-bar">
        <Segmented
          label={s.tabs}
          value={tab}
          onChange={(value) => navigate(value === "browse" ? lastBrowse : "/plugins")}
          options={[
            { value: "installed", label: s.installedTab },
            { value: "browse", label: s.browseTab },
          ]}
        />
        <span className="screen-plugins-bar__checked">
          <span className="screen-plugins-bar__when">{checkedAt ? s.lastChecked(ago(checkedAt)) : s.neverChecked}</span>
          <Button variant="quiet" disabled={check.busy} onClick={() => void checkNow()}>
            {check.busy ? s.checking : s.checkNow}
          </Button>
        </span>
      </div>
      {check.error && <ErrorText>{check.error}</ErrorText>}
      {(plugins.error ?? inspect.error) && <ErrorText>{plugins.error ?? inspect.error}</ErrorText>}

      {tab === "installed" ? (
        <Installed
          plugins={plugins.data}
          categories={categories}
          platform={platform}
          mine={mine}
          views={views}
          onChanged={changed}
        />
      ) : (
        <Browse round={round} checkedAt={checkedAt} onChanged={changed} />
      )}

      {askFolder && (
        <Dialog
          title={s.folderNoticeTitle}
          closeLabel={strings.common.cancel}
          onClose={() => setAskFolder(false)}
          closeButton={false}
          footer={
            <>
              <Button onClick={() => setAskFolder(false)}>{strings.common.cancel}</Button>
              <Button
                variant="primary"
                autoFocus
                onClick={() => {
                  setAskFolder(false);
                  setBrowsing(true);
                }}
              >
                {s.chooseFolderAction}
              </Button>
            </>
          }
        >
          <p className="oik-dialog__text">{s.folderNoticeBody}</p>
          <p className="oik-dialog__text">{s.folderNoticeChoose}</p>
        </Dialog>
      )}
      {browsing && (
        <FolderBrowser
          title={s.chooseFolder}
          hint={() => s.folderHint}
          onClose={() => setBrowsing(false)}
          onChoose={async (path) => {
            setBrowsing(false);
            const plugin = await inspect.run(async () => inLanguage(await client.inspectPlugin({ path })), asSentence);
            if (plugin) setAdding({ plugin, path });
          }}
        />
      )}
      {adding && (
        <AddFromFolder
          plugin={adding.plugin}
          path={adding.path}
          onClose={() => setAdding(undefined)}
          onAdded={() => {
            setAdding(undefined);
            changed();
          }}
        />
      )}
    </>
  );
}

/** The Installed tab: what was turned off, the updates waiting, then the plugins by what they offer. */
function Installed({
  plugins,
  categories,
  platform,
  mine,
  views,
  onChanged,
}: {
  plugins?: Plugin[];
  categories: PluginCategory[];
  platform?: PluginPlatform;
  mine: SpaceSummary[];
  views?: Map<string, Holds>;
  onChanged: () => void;
}) {
  const [editing, setEditing] = useState<Plugin>();
  const [removing, setRemoving] = useState<Plugin>();
  const installed = (plugins ?? []).filter((p) => p.installed);
  const blocked = installed.filter((p) => p.management?.state === "blocked");
  // What is installed, by what it offers; a package offering several is in each.
  const groups = (
    [
      { key: "sources", title: s.groupSources, icon: "download", plugins: installed.filter((p) => p.capabilities.sources.length > 0) },
      { key: "cards", title: s.groupCards, icon: "home", plugins: installed.filter((p) => p.capabilities.cards.length > 0) },
      { key: "previews", title: s.groupPreviews, icon: "plugin", plugins: installed.filter((p) => p.capabilities.preview.length > 0) },
      { key: "clients", title: s.groupClients, icon: "ai", plugins: installed.filter((p) => p.capabilities.mcpClients.length > 0) },
    ] as const
  ).filter((group) => group.plugins.length > 0);

  // A plugin's dialog follows the plugin as it changes (an update, a switch).
  const current = editing && installed.find((p) => p.id === editing.id);
  return (
    <>
      {blocked.map((plugin) => (
        <div key={plugin.id} className="screen-plugin-blocked">
          <Banner
            title={s.blockedTitle(plugin.name)}
            body={`${noticeText(plugin.management!.blocked!)} ${s.blockedKeep}`}
            action={<Button onClick={() => setRemoving(plugin)}>{s.removeEllipsis}</Button>}
          />
        </div>
      ))}
      <Updates plugins={waiting(installed)} onChanged={onChanged} />

      {plugins && installed.length === 0 && <p className="screen-panel__empty">{s.none}</p>}
      {!plugins && <span className="oik-skel oik-skel--line" aria-hidden="true" />}
      {groups.map((group) => (
        <section key={group.key} className="screen-section" aria-labelledby={`plugins-${group.key}`}>
          <h2 id={`plugins-${group.key}`} className="oik-label screen-section-label">
            {group.title}
          </h2>
          <div className="oik-table-wrap screen-table-in-card">
            <table className="oik-table screen-plugins" aria-labelledby={`plugins-${group.key}`}>
              <thead>
                <tr>
                  <th scope="col">{s.colPlugin}</th>
                  {group.key === "cards" ? (
                    <>
                      <th scope="col">{s.colReads}</th>
                      <th scope="col">{s.colInternet}</th>
                    </>
                  ) : (
                    <th scope="col">{s.colWhat}</th>
                  )}
                  <th scope="col">{s.colStatus}</th>
                  <th scope="col">
                    <span className="oik-visually-hidden">{s.colActions}</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {group.plugins.map((plugin) => {
                  const state = stateOf(plugin);
                  return (
                    <tr key={plugin.id}>
                      <td>
                        <span className="screen-plugin-name">
                          <Tile icon={group.icon} tone="stone" />
                          <span className="screen-plugin-name__text">
                            <PluginName plugin={plugin} platform={platform} />
                            <span className="screen-plugin-name__by">
                              {s.by(plugin.by)}
                              {plugin.category ? ` · ${categoryName(categories, plugin.category)}` : ""}
                            </span>
                          </span>
                        </span>
                      </td>
                      {group.key === "cards" ? (
                        <>
                          <td className="screen-cell-mono" translate="no">
                            {plugin.collections.length > 0 ? listNames(plugin.collections) : s.nothing}
                          </td>
                          <td>
                            <span className="screen-plugin-net">
                              <Icon name="lock" />
                              {s.noInternet}
                            </span>
                          </td>
                        </>
                      ) : (
                        <td className="screen-plugin-what">{plugin.description}</td>
                      )}
                      <td>
                        <Status kind={state.kind}>{state.label}</Status>
                      </td>
                      <td className="screen-cell-action">
                        <Button variant="quiet" aria-label={s.settingsFor(plugin.name)} onClick={() => setEditing(plugin)}>
                          {s.settings}
                        </Button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </section>
      ))}

      {current && (
        <PluginSettings
          plugin={current}
          mine={mine}
          views={views}
          onClose={() => setEditing(undefined)}
          onChanged={onChanged}
          onRemoved={() => {
            setEditing(undefined);
            onChanged();
          }}
        />
      )}
      {removing && (
        <RemovePlugin
          plugin={removing}
          onCancel={() => setRemoving(undefined)}
          onRemoved={() => {
            setRemoving(undefined);
            onChanged();
          }}
        />
      )}
    </>
  );
}

/** The updates waiting for the owner, one by one or all at once. */
function Updates({ plugins, onChanged }: { plugins: Plugin[]; onChanged: () => void }) {
  const client = useClient();
  const toast = useToast();
  const action = useAction();
  const [notes, setNotes] = useState<Plugin>();
  // Updates to new sites, asked about one after another.
  const [reviewing, setReviewing] = useState<Plugin[]>([]);
  if (plugins.length === 0) return null;

  const update = async (plugin: Plugin) => {
    const version = plugin.management!.update!.version;
    const done = await action.run(() => client.installCatalogPlugin({ id: plugin.id, version }), asSentence);
    if (done) toast(s.updatedTo(plugin.name, version));
    return Boolean(done);
  };
  const updateAll = async () => {
    let any = false;
    for (const plugin of plugins.filter((p) => !p.management!.update!.needsApproval)) {
      if (!(await update(plugin))) break;
      any = true;
    }
    setReviewing(plugins.filter((p) => p.management!.update!.needsApproval));
    if (any) onChanged();
  };

  return (
    <section className="oik-card screen-plugin-updates" aria-labelledby="plugin-updates">
      <header className="screen-plugin-updates__head">
        <h2 id="plugin-updates" className="oik-label">
          {s.updates}
        </h2>
        <span className="screen-group-count">{plugins.length}</span>
        {plugins.length > 1 && (
          <Button variant="primary" className="screen-plugin-updates__all" disabled={action.busy} onClick={() => void updateAll()}>
            {s.updateAll}
          </Button>
        )}
      </header>
      <ul className="screen-plugin-updates__list">
        {plugins.map((plugin) => {
          const next = plugin.management!.update!;
          return (
            <li key={plugin.id} className="screen-plugin-update">
              <span className="screen-plugin-name">
                <Tile icon={kindIcon(kindsOf(plugin))} tone="stone" />
                <span className="screen-plugin-name__text">
                  <span className="screen-plugin-name__name">{plugin.name}</span>
                  <span className="screen-plugin-name__by">{s.by(plugin.by)}</span>
                </span>
              </span>
              <span className="screen-plugin-update__what">
                <span className="screen-plugin-update__versions" translate="no">
                  {plugin.version} → {next.version}
                </span>
                <span className="screen-plugin-update__line">{next.needsApproval ? s.waitsForSites(next.newDomains.length) : firstLine(next.notes)}</span>
              </span>
              <span className="screen-plugin-update__actions">
                <Button variant="quiet" aria-label={s.whatsNewFor(plugin.name)} onClick={() => setNotes(plugin)}>
                  {s.whatsNew}
                </Button>
                {next.needsApproval ? (
                  <Button aria-label={s.reviewFor(plugin.name)} onClick={() => setReviewing([plugin])}>
                    {s.review}
                  </Button>
                ) : (
                  <Button
                    aria-label={s.updateFor(plugin.name)}
                    disabled={action.busy}
                    onClick={async () => {
                      if (await update(plugin)) onChanged();
                    }}
                  >
                    {s.update}
                  </Button>
                )}
              </span>
            </li>
          );
        })}
      </ul>
      <p className="screen-plugin-updates__foot">{s.updatesFoot}</p>
      {action.error && <ErrorText>{action.error}</ErrorText>}
      {notes && (
        <WhatsNew
          name={notes.name}
          version={notes.management!.update!.version}
          notes={notes.management!.update!.notes}
          onClose={() => setNotes(undefined)}
        />
      )}
      {reviewing[0] && (
        <ReviewUpdate
          key={reviewing[0].id}
          plugin={reviewing[0]}
          onClose={() => setReviewing((queue) => queue.slice(1))}
          onUpdated={() => {
            setReviewing((queue) => queue.slice(1));
            onChanged();
          }}
        />
      )}
    </section>
  );
}

/** The first line of release notes, for a row. */
function firstLine(notes: string): string {
  return notes.split("\n").map((line) => line.replace(/^[-*#\s]+/, "").trim()).find(Boolean) ?? "";
}

/** A version's release notes, as its maker wrote them. */
export function WhatsNew({
  name,
  version,
  notes,
  onClose,
}: {
  name: string;
  version: string;
  notes: string;
  onClose: () => void;
}) {
  return (
    <Dialog
      title={s.whatsNewTitle(name, version)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={<Button onClick={onClose}>{strings.common.close}</Button>}
    >
      <p className="screen-plugin-notes">{notes.trim() || s.noNotes}</p>
    </Dialog>
  );
}

/** An update that connects to more sites: allowed with the update, or not now. */
function ReviewUpdate({ plugin, onClose, onUpdated }: { plugin: Plugin; onClose: () => void; onUpdated: () => void }) {
  const client = useClient();
  const toast = useToast();
  const action = useAction();
  const next = plugin.management!.update!;
  const sites = [...new Set([...(plugin.network?.domains ?? []), ...next.newDomains])];
  return (
    <Dialog
      title={s.reviewTitle(plugin.name, next.version)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button autoFocus onClick={onClose}>
            {s.notNow}
          </Button>
          <Button
            variant="primary"
            disabled={action.busy}
            onClick={async () => {
              const done = await action.run(
                () => client.installCatalogPlugin({ id: plugin.id, version: next.version, allowNetwork: true }),
                asSentence,
              );
              if (done) {
                toast(s.updatedTo(plugin.name, next.version));
                onUpdated();
              }
            }}
          >
            {s.allowAndUpdate}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.network.body}</p>
      <ul className="screen-plugin-sites">
        {sites.map((site) => (
          <li key={site}>
            <span translate="no">{site}</span>
            {next.newDomains.includes(site) && <span className="oik-tag screen-tag-inline">{s.newSite}</span>}
          </li>
        ))}
      </ul>
      <p className="screen-help">{s.reviewStays(plugin.name, plugin.version)}</p>
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </Dialog>
  );
}

/** What a card reads, and which collections fit: the owner chooses. */
function Collections({
  plugin,
  mine,
  views,
  chosen,
  onChange,
}: {
  plugin: Plugin;
  mine: SpaceSummary[];
  views?: Map<string, Holds>;
  chosen: Set<string>;
  onChange: (chosen: Set<string>) => void;
}) {
  const offered = mine.filter((space) => fits(plugin, views?.get(space.name)) || chosen.has(space.name));
  return (
    <fieldset className="screen-plugin-reads">
      <legend className="oik-field__label">{s.readsLabel}</legend>
      <p className="screen-help">{s.wants(plugin.reads)}</p>
      {!views ? (
        <span className="oik-skel oik-skel--line" aria-hidden="true" />
      ) : offered.length === 0 ? (
        <p className="screen-help">{s.noMatch}</p>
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
                  onChange(next);
                }}
              />
            </li>
          ))}
        </ul>
      )}
    </fieldset>
  );
}

function NoInternet() {
  return (
    <div className="screen-lend-field">
      <span className="oik-field__label">{s.internetLabel}</span>
      <span className="screen-plugin-net screen-plugin-net--long">
        <Icon name="lock" />
        {s.cantReachInternet}
      </span>
    </div>
  );
}

function NetworkSites({ plugin }: { plugin: Plugin }) {
  return (
    <div className="screen-lend-field">
      <span className="oik-field__label">{s.network.sites}</span>
      <NetworkSiteList plugin={plugin} />
    </div>
  );
}

function NetworkSettings({ plugin, onChanged }: { plugin: Plugin; onChanged: () => void }) {
  const client = useClient();
  const toast = useToast();
  const action = useAction();
  const [allowing, setAllowing] = useState(false);
  const [stopping, setStopping] = useState(false);
  const network = s.network;
  if (stopping) {
    return (
      <ConfirmDialog
        title={network.stopTitle(plugin.name)}
        body={network.stopBody}
        confirmLabel={network.stop}
        cancelLabel={strings.common.cancel}
        busy={action.busy}
        error={action.error}
        onConfirm={async () => {
          const stopped = await action.run(() => client.setPluginNetwork({ id: plugin.id, allowed: false }), asSentence);
          if (stopped) {
            toast(network.stopped(plugin.name));
            setStopping(false);
            onChanged();
          }
        }}
        onCancel={() => setStopping(false)}
      />
    );
  }
  return (
    <>
      <NetworkSites plugin={plugin} />
      <div className="screen-source-settings__row">
        <span>{plugin.network?.allowed ? network.allowed : network.required}</span>
        {plugin.network?.allowed ? (
          <Button variant="destructive" onClick={() => setStopping(true)}>{network.stop}</Button>
        ) : (
          <Button onClick={() => setAllowing(true)}>{network.allowAction}</Button>
        )}
      </div>
      {allowing && (
        <PluginNetworkConsent
          plugin={plugin}
          onClose={() => setAllowing(false)}
          onAllowed={() => {
            setAllowing(false);
            onChanged();
          }}
        />
      )}
    </>
  );
}

function Heading({ plugin }: { plugin: Plugin }) {
  const community = plugin.management?.origin === "catalog" && !plugin.management.official;
  return (
    <>
      <span className="screen-plugin-name">
        <Tile icon={kindIcon(kindsOf(plugin))} tone="stone" />
        <span className="screen-plugin-name__text">
          <span className="screen-plugin-name__name">{plugin.name}</span>
          <span className="screen-plugin-name__by">
            {s.signed(plugin.by, plugin.version)}
            {community && ` · ${s.community}`}
          </span>
        </span>
      </span>
      {plugin.description && <p className="oik-dialog__text">{plugin.description}</p>}
    </>
  );
}

const describe: Describe = (e) => (e.code === "invalid" || e.code === "not_found" ? asSentence(e) : undefined);

/** A plugin from a folder on this computer, shown before it is added. */
function AddFromFolder({
  plugin,
  path,
  onClose,
  onAdded,
}: {
  plugin: Plugin;
  path: string;
  onClose: () => void;
  onAdded: (plugin: Plugin) => void;
}) {
  const client = useClient();
  const toast = useToast();
  const add = useAction();
  return (
    <Dialog
      title={s.addTitle(plugin.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={add.busy}
            onClick={async () => {
              const added = await add.run(() => client.installPlugin({ path }), describe);
              if (added) {
                toast(s.added(inLanguage(added).name));
                onAdded(inLanguage(added));
              }
            }}
          >
            {s.add}
          </Button>
        </>
      }
    >
      <Heading plugin={plugin} />
      <p className="screen-help">{s.installHint}</p>
      {plugin.network ? <NetworkSites plugin={plugin} /> : <NoInternet />}
      {add.error && <ErrorText>{add.error}</ErrorText>}
    </Dialog>
  );
}

/** Asks before removing a plugin, saying what goes and what stays. */
function RemovePlugin({ plugin, onCancel, onRemoved }: { plugin: Plugin; onCancel: () => void; onRemoved: () => void }) {
  const client = useClient();
  const toast = useToast();
  const remove = useAction();
  return (
    <ConfirmDialog
      title={s.removeTitle(plugin.name)}
      body={s.removeBody}
      confirmLabel={s.remove}
      cancelLabel={strings.common.cancel}
      busy={remove.busy}
      error={remove.error}
      onConfirm={async () => {
        const left = await remove.run(() => client.removePlugin({ id: plugin.id }), asSentence);
        if (left) {
          toast(s.removed(plugin.name));
          onRemoved();
        }
      }}
      onCancel={onCancel}
    />
  );
}

/** What stops a plugin or what the catalog says about it, and what can be done about it. */
function StateNote({ plugin, busy, onUpdate }: { plugin: Plugin; busy: boolean; onUpdate: () => void }) {
  const m = plugin.management;
  const state = stateOf(plugin);
  if (!m) return null;
  let lines: string[];
  let fix: ReactNode = null;
  if (m.state === "blocked" && m.blocked) {
    lines = [noticeText(m.blocked), s.blockedKeep];
  } else if (m.state === "notCompatible") {
    lines = [s.notCompatibleNote];
    if (!m.update) lines.push(s.notCompatibleWait);
    else {
      fix = (
        <div className="screen-source-settings__row">
          <span>{s.notCompatibleFix(m.update.version)}</span>
          <Button variant="primary" disabled={busy} onClick={onUpdate}>
            {m.update.needsApproval ? s.review : s.update}
          </Button>
        </div>
      );
    }
  } else if (m.state === "disabled") {
    lines = [s.disabledNote];
  } else if (m.removed) {
    lines = [noticeText(m.removed), s.removedKeeps];
  } else if (m.deprecated) {
    lines = [noticeText(m.deprecated), s.deprecatedKeeps];
    if (m.deprecated.replacement) lines.push(s.replacement(m.deprecated.replacement));
  } else {
    return null;
  }
  return (
    <div className="screen-plugin-state">
      <Status kind={state.kind}>{state.label}</Status>
      {lines.map((line) => (
        <p key={line} className="oik-dialog__text">
          {line}
        </p>
      ))}
      {fix}
    </div>
  );
}

/** How a plugin is updated: with Oikome, never (a folder's), or from the catalog with a switch. */
function UpdateSettings({
  plugin,
  onUpdate,
  onNotes,
  onChanged,
}: {
  plugin: Plugin;
  onUpdate: () => void;
  onNotes: () => void;
  onChanged: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const action = useAction();
  const m = plugin.management;
  if (!m) return null;
  return (
    <div className="screen-lend-field">
      <span className="oik-field__label">{s.updates}</span>
      {m.origin === "builtIn" ? (
        <p className="screen-help">{s.builtInUpdates}</p>
      ) : m.origin === "folder" ? (
        <p className="screen-help">{s.folderUpdates}</p>
      ) : (
        <>
          <Checkbox
            label={s.autoUpdate}
            checked={m.autoUpdate}
            onChange={async (on) => {
              const done = await action.run(() => client.setPluginAutoUpdate({ id: plugin.id, on }), asSentence);
              if (done) {
                toast(on ? s.autoUpdateOn(plugin.name) : s.autoUpdateOff(plugin.name));
                onChanged();
              }
            }}
          />
          {m.update && m.state !== "notCompatible" && (
            <div className="screen-source-settings__row">
              <span>
                {m.update.needsApproval
                  ? s.updateNeedsYou(m.update.version, m.update.newDomains.length)
                  : s.updateReady(m.update.version)}
              </span>
              <Button onClick={onUpdate}>{m.update.needsApproval ? s.review : s.update}</Button>
            </div>
          )}
          {m.updated && (
            <div className="screen-source-settings__row">
              <span className="screen-muted">{s.lastUpdated(m.updated.to, ago(m.updated.atMs))}</span>
              <Button variant="quiet" onClick={onNotes}>
                {s.whatsNew}
              </Button>
            </div>
          )}
        </>
      )}
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </div>
  );
}

function PluginSettings({
  plugin,
  mine,
  views,
  onClose,
  onChanged,
  onRemoved,
}: {
  plugin: Plugin;
  mine: SpaceSummary[];
  views?: Map<string, Holds>;
  onClose: () => void;
  onChanged: () => void;
  onRemoved: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const save = useAction();
  const update = useAction();
  const turn = useAction();
  const [chosen, setChosen] = useState(() => new Set(plugin.collections));
  const [removing, setRemoving] = useState(false);
  const [reviewing, setReviewing] = useState(false);
  const [notes, setNotes] = useState(false);
  const hasCards = plugin.capabilities.cards.length > 0;
  const m = plugin.management;
  if (removing) {
    return <RemovePlugin plugin={plugin} onCancel={() => setRemoving(false)} onRemoved={onRemoved} />;
  }
  if (reviewing && m?.update) {
    return (
      <ReviewUpdate
        plugin={plugin}
        onClose={() => setReviewing(false)}
        onUpdated={() => {
          setReviewing(false);
          onChanged();
        }}
      />
    );
  }
  if (notes && m?.updated) {
    return <WhatsNew name={plugin.name} version={m.updated.to} notes={m.updated.notes} onClose={() => setNotes(false)} />;
  }
  const updateNow = async () => {
    if (!m?.update) return;
    if (m.update.needsApproval) {
      setReviewing(true);
      return;
    }
    const version = m.update.version;
    const done = await update.run(() => client.installCatalogPlugin({ id: plugin.id, version }), asSentence);
    if (done) {
      toast(s.updatedTo(plugin.name, version));
      onChanged();
    }
  };
  return (
    <Dialog
      title={plugin.name}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button variant="destructive" className="screen-dialog-start" onClick={() => setRemoving(true)}>
            {s.remove}
          </Button>
          {m && m.state !== "blocked" && m.state !== "notCompatible" && (
            <Button
              disabled={turn.busy}
              onClick={async () => {
                const on = !m.enabled;
                const done = await turn.run(() => client.setPluginEnabled({ id: plugin.id, on }), asSentence);
                if (done) {
                  toast(on ? s.enabledToast(plugin.name) : s.disabledToast(plugin.name));
                  onChanged();
                }
              }}
            >
              {m.enabled ? s.disable : s.enable}
            </Button>
          )}
          <Button onClick={onClose}>{hasCards ? strings.common.cancel : strings.common.close}</Button>
          {hasCards && (
            <Button
              variant="primary"
              disabled={save.busy}
              onClick={async () => {
                const saved = await save.run(
                  () => client.setPluginCollections({ id: plugin.id, collections: [...chosen] }),
                  describe,
                );
                if (saved) {
                  toast(s.saved(plugin.name));
                  onChanged();
                  onClose();
                }
              }}
            >
              {strings.common.save}
            </Button>
          )}
        </>
      }
    >
      <Heading plugin={plugin} />
      <StateNote plugin={plugin} busy={update.busy} onUpdate={() => void updateNow()} />
      {hasCards && <Collections plugin={plugin} mine={mine} views={views} chosen={chosen} onChange={setChosen} />}
      {plugin.network ? <NetworkSettings plugin={plugin} onChanged={onChanged} /> : <NoInternet />}
      <UpdateSettings plugin={plugin} onUpdate={() => void updateNow()} onNotes={() => setNotes(true)} onChanged={onChanged} />
      {(save.error ?? update.error ?? turn.error) && <ErrorText>{save.error ?? update.error ?? turn.error}</ErrorText>}
    </Dialog>
  );
}
