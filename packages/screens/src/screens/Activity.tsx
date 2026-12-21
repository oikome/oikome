// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Activity: who asked for your data, and whether they got it, and the
// owner's own first steps (setting up, the examples, the recovery key).
// Each line opens what it means and where to act on it, as the prototype's.

import { useCallback, useEffect, useRef, useState } from "react";
import { Avatar, Button, Card, Dialog, EmptyState, ErrorText, Menu, Segmented, Status, useToast } from "@oikome/ui";
import type { AccessItem } from "@oikome/client";
import { errorMessage, useClient, useLoad } from "../data";
import { ago, listNames } from "../format";
import { ScreenHeader } from "../parts";
import { navigate } from "../router";
import { strings } from "../strings";

const s = strings.activity;
const PAGE = 50;

/** Who it was, by name: you, a person, one of your devices, an assistant, a plugin, or a computer with no name here. */
export function who(item: AccessItem): string {
  switch (item.who) {
    case "you":
      return strings.common.you;
    case "plugin":
      return item.name ?? s.removedPlugin;
    case "assistant":
      return item.name ?? s.removedAssistant;
    case "person":
    case "device":
      return item.name ?? s.unknown;
    case "unknown":
      return s.unknown;
  }
}

/** An agent turned away at the door: its key is no connected agent's. */
function refusedAgent(item: AccessItem): boolean {
  return item.method === "assistant_authenticate";
}

function lends(item: AccessItem): boolean {
  return item.method === "do_exchange:oikome.compute" || item.method === "do_action:oikome.compute_methods";
}

/** What happened, without who: "read lisbon-photos". */
function deed(item: AccessItem): string {
  return s.withoutWho(sentence(item), who(item));
}

/** What happened, with the collections it touched set apart. */
function Deed({ item }: { item: AccessItem }) {
  const line = deed(item);
  const what = listNames(item.spaces);
  const at = what ? line.indexOf(what) : -1;
  if (at < 0) return <>{line}</>;
  return (
    <>
      {line.slice(0, at)}
      <strong translate="no">{what}</strong>
      {line.slice(at + what.length)}
    </>
  );
}

/** How it reached the data center. */
function through(item: AccessItem): string {
  if (item.who === "you") return s.viaThisComputer;
  if (item.who === "plugin") return s.viaPlugin;
  if (item.who === "assistant" || refusedAgent(item)) return s.viaAssistant;
  // Compute lines carry their grant's id too: lending first.
  if (lends(item)) return s.viaLending;
  if (item.shareId) return s.viaShare;
  return s.viaNetwork;
}

/** One line of the log, in words: "Sam read lisbon-photos". */
export function sentence(item: AccessItem): string {
  const name = who(item);
  // Using this computer, lent to them: no collection is read.
  if (lends(item)) {
    if (item.outcome === "denied") return s.turnedAwayCompute(name);
    if (item.outcome === "failed") return s.taskFailed(name);
    return item.method === "do_exchange:oikome.compute" ? s.ranTask(name) : s.checkedLending(name);
  }
  const what = item.spaces.length > 0 ? listNames(item.spaces) : s.yourData;
  // Turned away at the door: not a contact, from outside the network (3.12).
  if (item.method === "connect") return s.turnedAwayOutside(name);
  if (refusedAgent(item)) return s.turnedAwayAgent(name);
  if (item.method === "owner_setup") return s.setUp(name);
  if (item.method === "owner_examples") return s.addedExamples(name, what);
  if (item.method === "owner_key") return s.savedKey(name);
  if (item.method === "owner_computed_on") return s.workedOut(name, what, item.detail ?? "");
  // A contact's data center handing this one an invite (#37).
  if (item.method === "do_action:oikome.deliver_invite") {
    return item.outcome === "allowed" ? s.sentInvite(name) : s.inviteTurnedAway(name);
  }
  if (item.method === "plugin_network") {
    const domain = item.detail ?? "";
    if (item.outcome === "allowed") return s.pluginConnected(name, domain);
    if (item.outcome === "denied") return s.pluginNetworkRefused(name, domain, item.reason ?? "refused");
    return s.pluginNetworkFailed(name, domain, item.reason ?? "failed");
  }
  // A plugin on Home, reading as itself.
  if (item.method === "plugin_read") {
    return item.outcome === "allowed" ? s.readForCard(name, what) : s.pluginRefused(name, what);
  }
  // An AI assistant, searching and reading as itself.
  if (item.outcome === "allowed" && item.method === "assistant_search") {
    return s.searched(name, what, item.detail ?? "");
  }
  if (item.outcome === "allowed" && item.method === "assistant_read") return s.readRows(name, what, item.count);
  // An AI assistant's charts: worked out here, or kept with a table.
  if (item.outcome === "allowed" && item.method === "assistant_chart") return s.charted(name, what);
  if (item.outcome === "allowed" && item.method === "assistant_save_chart") return s.savedChart(name, what, item.detail ?? "");
  // An AI assistant's tags, favorites and saved collections, one line a minute.
  if (item.outcome === "allowed" && item.method === "assistant_organize") return s.organized(name, what);
  // An agent installing one of the owner's skills; a contact getting or listing them.
  if (item.outcome === "allowed" && item.method === "assistant_skill") return s.gotSkill(name, skillOf(item));
  if (item.outcome === "allowed" && item.method === "do_action:oikome.get_skill") return s.gotSkill(name, skillOf(item));
  if (item.outcome === "allowed" && item.method === "do_action:oikome.list_skills") return s.sawSkills(name);
  if (item.outcome === "denied") return s.turnedAway(name, what);
  if (item.outcome === "failed") return s.failed(name, what);
  if (item.method === "do_action:oikome.snapshot") return s.copied(name, what);
  if (item.method === "do_get") return s.read(name, what);
  return s.browsed(name, what);
}

/** The skill a line names: its detail is the name, then what was read. */
function skillOf(item: AccessItem): string {
  return (item.detail ?? "").split("/")[0] ?? "";
}

function skillLink(item: AccessItem): string {
  const skill = skillOf(item);
  return skill ? `/agents/skills/${encodeURIComponent(skill)}` : "/agents/skills";
}

/** What a line means, and where to act on it. */
function detail(item: AccessItem): { body: string; go?: { to: string; label: string } } {
  const name = who(item);
  const what = listNames(item.spaces);
  switch (item.method) {
    case "owner_setup":
      return { body: s.detailSetUp, go: { to: "/settings", label: s.goSettings } };
    case "owner_examples":
      return { body: s.detailExamples(what), go: { to: "/collections", label: s.goCollections } };
    case "owner_key":
      return { body: s.detailKey, go: { to: "/settings", label: s.goSettings } };
    case "owner_computed_on":
      return { body: s.detailWorkedOut(what, item.detail ?? ""), go: { to: "/sharing", label: s.goSharing } };
    case "plugin_network":
      return {
        body: s.detailPluginNetwork(name, item.detail ?? ""),
        go: { to: "/plugins", label: s.goPlugins },
      };
    case "plugin_read":
      return {
        body: item.outcome === "allowed" ? s.detailPlugin(name, what) : s.detailPluginRefused(name, what),
        go: { to: "/plugins", label: s.goPlugins },
      };
    case "assistant_search":
    case "assistant_read":
      return {
        body:
          item.outcome !== "allowed"
            ? s.detailAssistantRefused(name, what)
            : item.method === "assistant_search"
              ? s.detailSearched(name, what, item.detail ?? "")
              : s.detailAssistantRead(name, what, item.count),
        go: { to: "/agents/mcp", label: s.goAssistants },
      };
    case "assistant_chart":
      return {
        body: item.outcome === "allowed" ? s.detailCharted(name, what) : s.detailAssistantRefused(name, what),
        go: { to: "/agents/mcp", label: s.goAssistants },
      };
    case "assistant_save_chart":
      return item.outcome === "allowed" && item.spaces.length === 1
        ? {
            body: s.detailSavedChart(name, what, item.detail ?? ""),
            go: { to: `/collections/${encodeURIComponent(item.spaces[0]!)}?view=analysis`, label: s.goAnalysis },
          }
        : { body: s.detailAssistantRefused(name, what), go: { to: "/agents/mcp", label: s.goAssistants } };
    case "assistant_organize":
      if (item.outcome === "allowed" && item.organizing) {
        return {
          body: organizedDetail(item),
          go: { to: "/agents/mcp", label: s.goAssistants },
        };
      }
      break;
    case "assistant_skill":
      if (item.outcome === "allowed") {
        return { body: s.detailAgentSkill(name, skillOf(item)), go: { to: skillLink(item), label: s.goSkills } };
      }
      break;
    case "do_action:oikome.get_skill":
      if (item.outcome === "allowed") {
        return { body: s.detailGotSkill(name, skillOf(item)), go: { to: skillLink(item), label: s.goSkills } };
      }
      break;
    case "do_action:oikome.list_skills":
      if (item.outcome === "allowed") {
        return { body: s.detailSawSkills(name), go: { to: "/agents/skills", label: s.goSkills } };
      }
      break;
    case "connect":
      return { body: s.detailOutside, go: { to: "/settings", label: s.goSettings } };
    case "assistant_authenticate":
      return { body: s.detailAgentKey(item.count), go: { to: "/agents/mcp", label: s.goAssistants } };
    case "do_action:oikome.deliver_invite":
      return {
        body: item.outcome === "allowed" ? s.detailInvite(name) : s.detailInviteRefused(name),
        go: { to: "/sharing", label: s.goSharing },
      };
    case "do_exchange:oikome.compute":
    case "do_action:oikome.compute_methods":
      return {
        body: item.outcome === "allowed" ? s.detailCompute(name) : s.detailComputeRefused(name),
        go: { to: "/sharing", label: s.goSharing },
      };
  }
  if (item.outcome !== "allowed") {
    return item.who === "person"
      ? { body: s.detailRefused(name, what), go: { to: "/sharing", label: s.goSharing } }
      : { body: s.detailUnknown(what, item.count) };
  }
  if (item.method === "do_action:oikome.snapshot") {
    return { body: s.detailCopy(name, what), go: { to: "/sharing", label: s.goSharing } };
  }
  return { body: s.detailRead(name, what), go: { to: "/sharing", label: s.goSharing } };
}

/** What an assistant changed in one organizing batch, in sentences. */
function organizedDetail(item: AccessItem): string {
  const o = item.organizing!;
  const parts = [s.detailOrganized(who(item), listNames(item.spaces), o.files)];
  if (o.tags) parts.push(s.detailOrganizedTags);
  if (o.favorites) parts.push(s.detailOrganizedFavorites);
  for (const name of o.filters) parts.push(s.detailOrganizedSaved(name));
  parts.push(o.undone ? s.undone : s.detailOrganizedOnlyMarks);
  return parts.join(" ");
}

type Filter = "all" | "people" | "assistants" | "plugins" | "you";

/** The filter a line shows under (the owner's own phone under You, an agent turned away at the door under Agents); a computer with no name here only under Everyone. */
function kindOf(item: AccessItem): Filter | undefined {
  if (refusedAgent(item)) return "assistants";
  return (
    {
      you: "you",
      device: "you",
      person: "people",
      assistant: "assistants",
      plugin: "plugins",
      unknown: undefined,
    } as const
  )[item.who];
}

export function Activity() {
  const client = useClient();
  const [filter, setFilter] = useState<Filter>("all");
  // Under People, one contact group's members alone (#38).
  const [group, setGroup] = useState<string>();
  const groups = useLoad(() => client.listGroups(), []);
  const [open, setOpen] = useState<AccessItem>();
  const [items, setItems] = useState<AccessItem[]>([]);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [version, setVersion] = useState(0);
  const sentinel = useRef<HTMLDivElement>(null);
  const itemsRef = useRef<AccessItem[]>([]);
  const request = useRef(0);
  const loading = useRef(false);

  const loadPage = useCallback(async () => {
    if (loading.current) return;
    loading.current = true;
    setBusy(true);
    setError(undefined);
    const ticket = ++request.current;
    const last = itemsRef.current[itemsRef.current.length - 1];
    try {
      const page = await client.listAccess({ limit: PAGE, beforeId: last?.id });
      if (ticket !== request.current) return;
      const next = last ? [...itemsRef.current, ...page] : page;
      itemsRef.current = next;
      setItems(next);
      setMore(page.length === PAGE);
    } catch (e) {
      if (ticket === request.current) setError(errorMessage(e));
    } finally {
      if (ticket === request.current) {
        loading.current = false;
        setBusy(false);
      }
    }
  }, [client]);

  useEffect(() => {
    request.current += 1;
    loading.current = false;
    itemsRef.current = [];
    setItems([]);
    setMore(false);
    setError(undefined);
    void loadPage();
    return () => {
      request.current += 1;
      loading.current = false;
    };
  }, [client, filter, loadPage, version]);

  useEffect(() => {
    const target = sentinel.current;
    if (!target || !more || busy || error) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) void loadPage();
      },
      { rootMargin: "300px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [busy, error, loadPage, more]);

  // Newest first by when it happened: the first steps of a data center set
  // up before Activity kept them are written later, with their own times.
  const members = filter === "people" ? groups.data?.find((g) => g.id === group)?.members : undefined;
  const shown = items
    .filter((item) => filter === "all" || kindOf(item) === filter)
    .filter((item) => !members || (item.did !== null && members.includes(item.did)))
    .sort((a, b) => b.atMs - a.atMs);
  const groupList = groups.data ?? [];
  const chosen = groupList.find((g) => g.id === group);

  return (
    <div className="screen-column screen-column--wide">
      <ScreenHeader title={s.title} lede={s.lede}>
        {/* Filtering an empty log is pointless. */}
        {items.length > 0 && (
          <Segmented
            label={s.filterLabel}
            value={filter}
            onChange={(value) => setFilter(value as Filter)}
            options={[
              { value: "all", label: s.everyone },
              { value: "people", label: s.people },
              { value: "assistants", label: s.assistants },
              { value: "plugins", label: s.plugins },
              { value: "you", label: s.you },
            ]}
          />
        )}
        {items.length > 0 && filter === "people" && groupList.length > 0 && (
          <Menu
            label={strings.sharing.groupFilter}
            trigger={{ chip: true, text: chosen?.name ?? strings.sharing.allGroups }}
            search={strings.sharing.findGroup}
            items={[
              { label: strings.sharing.allGroups, checked: !chosen, onSelect: () => setGroup(undefined) },
              ...groupList.map((g) => ({ label: g.name, checked: g.id === chosen?.id, onSelect: () => setGroup(g.id) })),
            ]}
          />
        )}
      </ScreenHeader>
      {error && <ErrorText>{error}</ErrorText>}
      {/* A log with nothing in it at all gets the page's empty state; an empty
          result of a filter stays a row in the list. */}
      {items.length === 0 && !busy ? (
        error ? null : (
          <Card>
            <EmptyState icon="activity" title={s.emptyTitle} body={s.emptyBody} />
          </Card>
        )
      ) : (
        <>
          <div className="oik-table-wrap">
            <table className="oik-table screen-log-table" aria-label={s.recent}>
              <thead>
                <tr>
                  <th scope="col">{s.colWhen}</th>
                  <th scope="col">{s.colWho}</th>
                  <th scope="col">{s.colWhat}</th>
                  <th scope="col">{s.colThrough}</th>
                  <th scope="col">{s.colResult}</th>
                </tr>
              </thead>
              <tbody>
                {items.length === 0 && busy ? (
                  <tr>
                    <td colSpan={5}>
                      <span className="oik-skel oik-skel--line" aria-hidden="true" />
                    </td>
                  </tr>
                ) : shown.length === 0 ? (
                  <tr>
                    <td colSpan={5} className="screen-log-table__empty">
                      {s.empty}
                    </td>
                  </tr>
                ) : (
                  shown.map((item) => (
                    <tr
                      key={item.id}
                      className={item.outcome === "allowed" ? "screen-log-table__row" : "screen-log-table__row screen-log-table__refused"}
                      onClick={() => setOpen(item)}
                    >
                      <td className="oik-num screen-log-table__when">{ago(item.atMs)}</td>
                      <td>
                        <span className="screen-log-table__who">
                          <Avatar name={who(item)} small />
                          {who(item)}
                        </span>
                      </td>
                      <td className="screen-log-table__what">
                        {/* The line opens what it means; a button, for the keyboard too. */}
                        <button type="button" className="screen-log-table__open" onClick={() => setOpen(item)}>
                          <Deed item={item} />
                        </button>
                        {/* An assistant's reads say how many in their words. */}
                        {item.count > 1 && item.method !== "assistant_read" && item.method !== "assistant_organize" && (
                          <span className="screen-log-table__times" title={s.times(item.count)}>
                            {" "}×{item.count}
                          </span>
                        )}
                      </td>
                      <td className="screen-log-table__via">{through(item)}</td>
                      <td>
                        <Status kind={item.outcome === "allowed" ? "ok" : "bad"}>
                          {item.outcome === "allowed" ? s.allowed : s.refused}
                        </Status>
                      </td>
                    </tr>
                  ))
                )}
              </tbody>
            </table>
          </div>
          <p className="screen-footnote">{s.footnote}</p>
        </>
      )}
      {open && (
        <LineDetail
          item={open}
          onClose={() => setOpen(undefined)}
          onUndone={() => setVersion((current) => current + 1)}
        />
      )}
      {(more || error) && (
        <>
          <div ref={sentinel} aria-hidden="true" />
          <Button disabled={busy} onClick={() => void loadPage()}>
            {error ? strings.common.retry : s.more}
          </Button>
        </>
      )}
    </div>
  );
}

/** One line of Activity, opened: who and when, what it means, and where to act on it. */
function LineDetail({
  item,
  onClose,
  onUndone,
}: {
  item: AccessItem;
  onClose: () => void;
  onUndone: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const { body, go } = detail(item);
  const [undoing, setUndoing] = useState(false);
  const [undoError, setUndoError] = useState<string>();
  const organizing = item.method === "assistant_organize" && item.outcome === "allowed" ? item.organizing : undefined;
  const canUndo = Boolean(organizing && !organizing.undone && item.did && item.spaces.length === 1);
  const title = item.outcome === "allowed" ? `${who(item)} · ${ago(item.atMs)}` : s.turnedAwayTitle;
  return (
    <Dialog
      title={title}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          {canUndo && (
            <Button
              variant="destructive"
              disabled={undoing}
              onClick={async () => {
                if (!item.did || item.spaces.length !== 1) return;
                setUndoing(true);
                setUndoError(undefined);
                try {
                  const done = await client.undoAssistantOrganizing({
                    did: item.did,
                    space: item.spaces[0]!,
                    atMs: item.atMs,
                  });
                  toast(s.undoResult(done.filesChanged, done.filesSkipped));
                  onClose();
                  onUndone();
                } catch (e) {
                  setUndoError(errorMessage(e));
                } finally {
                  setUndoing(false);
                }
              }}
            >
              {s.undo}
            </Button>
          )}
          <Button onClick={onClose}>{strings.common.close}</Button>
          {go && (
            <Button
              variant="primary"
              onClick={() => {
                onClose();
                navigate(go.to);
              }}
            >
              {go.label}
            </Button>
          )}
        </>
      }
    >
      <p className="oik-dialog__text">{body}</p>
      {undoError && <ErrorText>{undoError}</ErrorText>}
    </Dialog>
  );
}
