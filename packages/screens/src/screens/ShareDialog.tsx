// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The share dialog: choose who and how, see who already has access and stop
// it there. Who is a contact or a group (#38), found by typing a name.
// Sharing with a contact hands the invite to their data center when it can
// be reached (#37), and says so; otherwise the invite code, once, in the
// same dialog, to send another way. Sharing with a group gives each member
// a share of their own and sends each invite once, in the background, the
// dialog counting them as they go; it can be closed meanwhile. Opened from
// a collection (its name in the title) or from Sharing (a Collection choice
// added at the top).

import { useEffect, useId, useState } from "react";
import {
  Avatar,
  Button,
  CopyField,
  Dialog,
  ErrorText,
  InsetWell,
  Select,
  Segmented,
  Tile,
  useToast,
} from "@oikome/ui";
import type { TileTone } from "@oikome/ui";
import type { Contact, Group, GroupShare, NewShare, Share, SpaceSummary } from "@oikome/client";
import { collectionTitle } from "../covers";
import { useAction, useClient } from "../data";
import { dateFromSeconds } from "../format";
import { useReachPrompt, toastReach } from "../reach";
import type { ReachFor } from "../reach";
import { navigate } from "../router";
import { strings } from "../strings";
import { PublicShareDialog } from "./PublicShareDialog";

const s = strings.sharing;
type Ends = "7" | "30" | "365";
type Access = "view" | "copy";
/** Who a share is with: a contact (by DID) or a group (by id). */
type Pick = { kind: "contact" | "group"; id: string };
/** Options the With box lists at most. */
const OPTIONS = 50;

/** A group, as two of its members' avatars one over the other. */
export function GroupAvatar({ names }: { names: string[] }) {
  const [first = "?", second] = names;
  return (
    <span className="screen-avatar-pair" aria-hidden="true">
      <Avatar name={first} small />
      {second && <Avatar name={second} small />}
    </span>
  );
}

export function ShareDialog({
  collection,
  spaces,
  contacts,
  groups,
  shares,
  groupShares,
  toneOf,
  publicAllowed = false,
  initialDid,
  onClose,
  onChange,
}: {
  /** The collection it was opened from; without one, a choice is offered. */
  collection?: string;
  /** Local collections, the only ones that can be shared. */
  spaces: SpaceSummary[];
  contacts: Contact[];
  groups: Group[];
  shares: Share[];
  groupShares: GroupShare[];
  toneOf: (name: string) => TileTone;
  publicAllowed?: boolean;
  /** The contact it opens on (Share Again), else the first. */
  initialDid?: string;
  onClose: () => void;
  /** A share was made or stopped: lists behind the dialog reload. */
  onChange: () => void;
}) {
  const client = useClient();
  const [channel, setChannel] = useState<"contact" | "public">("contact");
  const [space, setSpace] = useState(collection ?? spaces[0]?.name ?? "");
  const [pick, setPick] = useState<Pick>({ kind: "contact", id: initialDid ?? contacts[0]?.did ?? "" });
  const [access, setAccess] = useState<Access>("view");
  const [ends, setEnds] = useState<Ends>("30");
  const [made, setMade] = useState<NewShare>();
  const [sent, setSent] = useState<GroupShare>();
  const [open, setOpen] = useState<string>();
  const share = useAction();
  const stop = useAction();
  const toast = useToast();
  const reach = useReachPrompt();

  // A group's invites are counted as they go, until none is on its way.
  const sending = sent?.members.some((m) => m.state === "sending") ?? false;
  useEffect(() => {
    if (!sent || !sending) return;
    const timer = window.setTimeout(async () => {
      try {
        const next = (await client.listGroupShares({ space: sent.space })).find((x) => x.id === sent.id);
        if (next) {
          setSent(next);
          if (!next.members.some((m) => m.state === "sending")) onChange();
        }
      } catch {
        // Asked again on the next turn.
        setSent({ ...sent });
      }
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [client, sent, sending, onChange]);

  // A folder viewed in place is shared to view where it is, never to copy.
  const picked = spaces.find((x) => x.name === space);
  const copyable = picked?.kind === "analytical" && !picked.inPlace;
  const contact = pick.kind === "contact" ? contacts.find((c) => c.did === pick.id) : undefined;
  const group = pick.kind === "group" ? groups.find((g) => g.id === pick.id) : undefined;
  const chosenName = contact?.name ?? group?.name ?? "";
  const nameOf = (did: string) => contacts.find((c) => c.did === did)?.name ?? strings.common.unknown;
  const withAccess = shares.filter((x) => x.space === space && x.status === "active" && !x.groupShare);
  const groupsWithAccess = groupShares.filter((x) => x.space === space && x.status === "active");
  const close = strings.common.close;
  const done = (
    <Button variant="primary" onClick={onClose}>
      {strings.common.done}
    </Button>
  );

  if (sent) {
    const all = sent.members.length;
    const left = sent.members.filter((m) => m.state === "sending").length;
    const missed = sent.members.filter((m) => m.state === "not_delivered").length;
    if (left > 0) {
      return (
        <Dialog
          title={s.sharingWithTitle(sent.space, sent.groupName)}
          closeLabel={close}
          onClose={onClose}
          footer={done}
        >
          <p className="oik-dialog__text" aria-live="polite">
            {s.sentOf(all - left, all)}
          </p>
          <p className="screen-help">{s.sendingOn}</p>
        </Dialog>
      );
    }
    return (
      <Dialog title={s.sharedWithTitle(sent.groupName)} closeLabel={close} onClose={onClose} footer={done}>
        {all - missed > 0 && <p className="oik-dialog__text">{s.groupDelivered(all - missed)}</p>}
        {missed > 0 && <p className="oik-dialog__text">{s.groupMissed(missed)}</p>}
      </Dialog>
    );
  }

  if (made) {
    const name = contacts.find((c) => c.did === made.did)?.name ?? "";
    if (made.delivered) {
      return (
        <Dialog title={s.sentTitle(name)} closeLabel={close} onClose={onClose} footer={done}>
          <p className="oik-dialog__text">{s.sentBody(name, made.space)}</p>
        </Dialog>
      );
    }
    return (
      <Dialog title={s.inviteTitle(name)} closeLabel={close} onClose={onClose} footer={done}>
        <p className="oik-dialog__text">{made.full ? s.inviteFull(name) : s.notReached(name)}</p>
        <InsetWell>
          <CopyField value={made.invite} copyLabel={strings.common.copy} copiedLabel={strings.common.copied} />
        </InsetWell>
        <p className="screen-help">{s.inviteBody(name, made.space)}</p>
      </Dialog>
    );
  }

  if (channel === "public" && publicAllowed) {
    return <PublicShareDialog collection={space} onClose={onClose} onBack={() => setChannel("contact")} />;
  }

  // Named as its page names it: a folder viewed in place by its own name.
  const opened = spaces.find((x) => x.name === collection);
  const title = collection ? s.shareTitle(opened ? collectionTitle(opened) : collection) : s.newShare;
  // A missing step comes with the button that takes you to it, the form
  // already open there.
  if (spaces.length === 0 || contacts.length === 0) {
    const noCollection = spaces.length === 0;
    return (
      <Dialog
        title={title}
        closeLabel={close}
        onClose={onClose}
        footer={
          <>
            <Button onClick={onClose}>{strings.common.cancel}</Button>
            <Button
              variant="primary"
              icon="plus"
              onClick={() => {
                onClose();
                navigate(noCollection ? "/collections?new=1" : "/sharing?add=1");
              }}
            >
              {noCollection ? strings.collections.newCollection : s.addContact}
            </Button>
          </>
        }
      >
        <p className="oik-dialog__text">{noCollection ? s.needCollection : s.needContact}</p>
      </Dialog>
    );
  }

  return (
    <>
    <Dialog
      title={title}
      closeLabel={close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            type="submit"
            form="share-form"
            variant="primary"
            disabled={share.busy}
            aria-label={share.busy ? undefined : `${s.share} ${space} with ${chosenName}`}
          >
            {share.busy ? s.sending : s.share}
          </Button>
        </>
      }
    >
      <form
        id="share-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!contact && !group) return;
          if (group && group.members.length === 0) {
            share.fail(s.groupEmpty(group.name));
            return;
          }
          // Asked first, when the rule is to ask; going back shares nothing.
          const what: ReachFor = { kind: "share", collection: space, name: chosenName };
          const choice = await reach.ask(what);
          if (choice === null) return;
          const allowCopy = copyable && access === "copy";
          const expiresInDays = Number(ends);
          if (group) {
            const result = await share.run(() =>
              client.shareWithGroup({ space, group: group.id, allowCopy, expiresInDays, reach: choice }),
            );
            if (result) {
              setSent(result);
              onChange();
              void toastReach(client, toast, what, choice);
            }
            return;
          }
          const result = await share.run(() =>
            client.shareSpace({ space, did: pick.id, allowCopy, expiresInDays, reach: choice }),
          );
          if (result) {
            setMade(result);
            onChange();
            void toastReach(client, toast, what, choice);
          }
        }}
      >
        {publicAllowed && (
          <Segmented
            label={s.channel}
            value={channel}
            onChange={(value) => setChannel(value as "contact" | "public")}
            options={[
              { value: "contact", label: s.contactChannel },
              { value: "public", label: s.publicChannel },
            ]}
          />
        )}
        {!collection && (
          <Select
            label={s.collectionLabel}
            value={space}
            onChange={(value) => {
              setSpace(value);
              const next = spaces.find((x) => x.name === value);
              if (next?.kind !== "analytical" || next.inPlace) setAccess("view");
            }}
            leading={<Tile icon="collection" tone={toneOf(space)} small />}
            options={spaces.map((x) => ({ value: x.name, label: x.name }))}
          />
        )}
        <div className="screen-share-pair">
          <WithPicker
            contacts={contacts}
            groups={groups}
            value={pick}
            onChange={(next) => {
              setPick(next);
              share.clear();
            }}
          />
          <Select
            label={s.accessLabel}
            value={copyable ? access : "view"}
            onChange={(value) => setAccess(value as Access)}
            options={[
              { value: "view", label: s.accessView },
              {
                value: "copy",
                label: copyable ? s.accessCopy : s.accessCopyUnavailable,
                disabled: !copyable,
              },
            ]}
          />
        </div>
        <p className="screen-help screen-share-help">
          {copyable && access === "copy" ? s.copyHelp : s.viewHelp}
        </p>
        <div className="screen-share-ends">
          <Select
            label={s.endsLabel}
            value={ends}
            onChange={(value) => setEnds(value as Ends)}
            options={[
              { value: "7", label: s.ends7 },
              { value: "30", label: s.ends30 },
              { value: "365", label: s.endsYear },
            ]}
          />
        </div>
        {share.error && <ErrorText>{share.error}</ErrorText>}
      </form>

      <section className="screen-share-access" aria-label={s.peopleWithAccess}>
        <h3 className="screen-share-access__title">{s.peopleWithAccess}</h3>
        <ul className="screen-share-access__list">
          <li className="screen-share-person">
            <Avatar name={strings.common.you} you />
            <span className="screen-share-person__text">
              <span className="screen-share-person__name">{strings.common.you}</span>
            </span>
            <span className="screen-share-person__role">{s.owner}</span>
          </li>
          {groupsWithAccess.map((x) => {
            const accepted = x.members.filter((m) => m.state === "accepted").length;
            const shown = open === x.id;
            return (
              <li key={x.id} className="screen-share-person screen-share-person--group">
                <GroupAvatar names={x.members.map((m) => m.name ?? "?")} />
                <span className="screen-share-person__text">
                  <button
                    type="button"
                    className="screen-share-person__name screen-share-person__toggle"
                    aria-expanded={shown}
                    onClick={() => setOpen(shown ? undefined : x.id)}
                  >
                    {s.groupWith(x.groupName, x.members.length)}
                  </button>
                  <span className="screen-share-person__meta">
                    {s.accessUntil(x.access === "copy", dateFromSeconds(x.expiresAt))}
                  </span>
                  <span className="screen-share-person__meta">{s.acceptedOf(accepted, x.members.length)}</span>
                  {shown && (
                    <ul className="screen-share-person__members">
                      {x.members.map((m) => (
                        <li key={m.share}>
                          {m.name ?? strings.common.unknown}
                          <span className="screen-muted"> · {s.memberState[m.state]}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                </span>
                <Button
                  variant="quiet"
                  disabled={stop.busy}
                  aria-label={`${s.stop}: ${x.space}, ${x.groupName}`}
                  onClick={async () => {
                    const stopped = await stop.run(() => client.stopGroupShare({ id: x.id }));
                    if (stopped) {
                      toast(strings.toast.stopped(x.space, x.groupName));
                      onChange();
                    }
                  }}
                >
                  {s.stop}
                </Button>
              </li>
            );
          })}
          {withAccess.map((x) => {
            const name = x.contactName ?? nameOf(x.did);
            return (
              <li key={x.id} className="screen-share-person">
                <Avatar name={name} />
                <span className="screen-share-person__text">
                  <span className="screen-share-person__name">{name}</span>
                  <span className="screen-share-person__meta">
                    {s.accessUntil(x.access === "copy", dateFromSeconds(x.expiresAt))}
                  </span>
                  {x.waiting && <span className="screen-share-person__meta">{s.waitingAccept}</span>}
                  {!x.reachOutside && (
                    <span className="screen-share-person__meta">{strings.reach.onlyOnNetwork(name)}</span>
                  )}
                </span>
                <Button
                  variant="quiet"
                  disabled={stop.busy}
                  aria-label={`${s.stop}: ${x.space}, ${name}`}
                  onClick={async () => {
                    const done = await stop.run(() => client.revokeShare({ id: x.id }));
                    if (done) {
                      toast(strings.toast.stopped(x.space, name));
                      onChange();
                    }
                  }}
                >
                  {s.stop}
                </Button>
              </li>
            );
          })}
        </ul>
        {stop.error && <ErrorText>{stop.error}</ErrorText>}
      </section>
    </Dialog>
    {reach.prompt}
    </>
  );
}

/**
 * Who to share with: a box to type a name in, the groups and contacts that
 * match listed under it (groups first), as a combobox. The chosen one's
 * name stays in the box.
 */
function WithPicker({
  contacts,
  groups,
  value,
  onChange,
}: {
  contacts: Contact[];
  groups: Group[];
  value: Pick;
  onChange: (pick: Pick) => void;
}) {
  const id = useId();
  const listId = `${id}-options`;
  const chosen =
    value.kind === "group"
      ? groups.find((g) => g.id === value.id)?.name
      : contacts.find((c) => c.did === value.id)?.name;
  const [text, setText] = useState(chosen ?? "");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  // Typing narrows the list; the chosen name alone shows everyone.
  const words = text === chosen ? "" : text.trim().toLowerCase();
  const fits = (name: string) => !words || name.toLowerCase().includes(words);
  const options = [
    ...groups
      .filter((g) => fits(g.name))
      .map((g) => ({ kind: "group" as const, id: g.id, name: g.name, meta: s.people(g.members.length), names: g.members })),
    ...contacts
      .filter((c) => fits(c.name))
      .map((c) => ({ kind: "contact" as const, id: c.did, name: c.name, meta: undefined, names: [] })),
  ].slice(0, OPTIONS);
  const choose = (at: number) => {
    const option = options[at];
    if (!option) return;
    onChange({ kind: option.kind, id: option.id });
    setText(option.name);
    setOpen(false);
  };
  const firstContact = options.findIndex((o) => o.kind === "contact");
  const group = value.kind === "group" ? groups.find((g) => g.id === value.id) : undefined;
  const memberNames = (group?.members ?? []).map((did) => contacts.find((c) => c.did === did)?.name ?? "?");
  return (
    <div className="oik-field screen-with">
      <label className="oik-field__label" htmlFor={id}>
        {s.withLabel}
      </label>
      <div className="screen-with__control">
        <span className="screen-with__leading">
          {group ? <GroupAvatar names={memberNames} /> : <Avatar name={chosen ?? "?"} small />}
        </span>
        <input
          id={id}
          className="oik-input screen-with__input"
          role="combobox"
          aria-expanded={open}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={open && options[active] ? `${id}-${active}` : undefined}
          autoComplete="off"
          spellCheck={false}
          placeholder={s.withPlaceholder}
          value={text}
          onFocus={(e) => {
            e.currentTarget.select();
            setOpen(true);
          }}
          onClick={() => setOpen(true)}
          onChange={(e) => {
            setText(e.target.value);
            setOpen(true);
            setActive(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setOpen(true);
              setActive((at) => Math.min(at + 1, options.length - 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((at) => Math.max(at - 1, 0));
            } else if (e.key === "Enter" && open) {
              e.preventDefault();
              choose(active);
            } else if (e.key === "Escape" && open) {
              e.preventDefault();
              e.stopPropagation();
              setOpen(false);
              setText(chosen ?? "");
            }
          }}
          onBlur={() => {
            setOpen(false);
            setText(chosen ?? "");
          }}
        />
      </div>
      {open && (
        <ul id={listId} role="listbox" className="screen-with__list" aria-label={s.withLabel}>
          {options.length === 0 && (
            <li role="presentation" className="screen-with__none">
              {s.nothingMatches}
            </li>
          )}
          {options.map((option, at) => (
            <li
              key={`${option.kind}:${option.id}`}
              role="presentation"
              className={at === 0 || at === firstContact ? "screen-with__first" : undefined}
            >
              {at === 0 && option.kind === "group" && <span className="screen-with__section">{s.groupsLabel}</span>}
              {at === firstContact && groups.length > 0 && (
                <span className="screen-with__section">{s.contactsSection}</span>
              )}
              <span
                id={`${id}-${at}`}
                role="option"
                aria-selected={at === active}
                className="screen-with__option"
                // Chosen before the box loses focus.
                onMouseDown={(e) => e.preventDefault()}
                onMouseEnter={() => setActive(at)}
                onClick={() => choose(at)}
              >
                {option.kind === "group" ? (
                  <GroupAvatar
                    names={option.names.map((did) => contacts.find((c) => c.did === did)?.name ?? "?")}
                  />
                ) : (
                  <Avatar name={option.name} small />
                )}
                <span className="screen-with__name">{option.name}</span>
                {option.meta && <span className="screen-with__meta">{option.meta}</span>}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
