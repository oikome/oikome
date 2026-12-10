// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Contacts, and the groups they are kept in (#38). A group only keeps
// contacts in order: a row of buttons above the list picks one, to see who
// is in it and to change it. On Sharing, a card shows the first few people
// and See All; on its own page (Contacts), everyone, with a search box, 20
// to a page. Sharing stays with each person: putting someone in a group
// that has shares asks whether they get them too, and taking someone out
// (or deleting the group) whether its shares stop.

import { useEffect, useId, useState } from "react";
import {
  Avatar,
  Button,
  Checkbox,
  ChoiceList,
  ConfirmDialog,
  CopyButton,
  Dialog,
  ErrorText,
  GroupPanel,
  Icon,
  InsetWell,
  Menu,
  Row,
  TextArea,
  TextField,
  useToast,
} from "@oikome/ui";
import type { Contact, Group, GroupShare, NodeInfo, Share, SpaceSummary } from "@oikome/client";
import type { Describe } from "../data";
import { asSentence, useAction, useClient, useLoad } from "../data";
import { fullId, shortId } from "../format";
import { ScreenHeader } from "../parts";
import { Link } from "../router";
import { strings } from "../strings";

const s = strings.sharing;

export const CONTACTS_PATH = "/sharing/contacts";
/** People the card on Sharing shows; See All leads to the rest. */
const CARD_ROWS = 5;
/** People on a page of Contacts. */
const PAGE = 20;
/** Group buttons shown before More gathers the rest. */
const CHIPS = 5;
/** The most people in a group, as the node holds it. */
const MAX_MEMBERS = 200;
/** Where a member still has (or is being sent) a group's share. */
const HOLDING = new Set(["sending", "waiting", "accepted"]);

/** What the contacts lists are drawn from. */
export interface ContactsData {
  contacts: Contact[];
  groups: Group[];
  /** Active shares. */
  shares: Share[];
  groupShares: GroupShare[];
  /** Collections shared with you, each from a data center. */
  fromThem: SpaceSummary[];
  /** Data centers that lend you their computer. */
  lenders: string[];
}

/** A dialog the lists open. */
export type ContactsDialog =
  | { kind: "new-group" }
  | { kind: "add-people"; group: Group }
  | { kind: "rename-group"; group: Group }
  | { kind: "delete-group"; group: Group }
  | { kind: "add-to-group"; contact: Contact }
  | { kind: "remove-from-group"; group: Group; contact: Contact }
  | { kind: "remove-contact"; contact: Contact };

/** People in order of their names, as an address book has them. */
export function byName<T extends { name: string }>(list: T[]): T[] {
  return [...list].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
}

/** A group's shares still going. */
function liveShares(groupShares: GroupShare[], group: string): GroupShare[] {
  return groupShares.filter((share) => share.group === group && share.status === "active");
}

/** Those of a group's shares someone still has through it. */
function heldBy(groupShares: GroupShare[], group: string, did: string): GroupShare[] {
  return liveShares(groupShares, group).filter((share) =>
    share.members.some((m) => m.did === did && HOLDING.has(m.state)),
  );
}

/** The collections of some shares, a few by name and how many more. */
function spacesOf(shares: GroupShare[]): string {
  const names = [...new Set(shares.map((share) => share.space))];
  return s.namesAndMore(names.slice(0, 3), Math.max(0, names.length - 3));
}

/** Which group is picked and which dialog is open, kept by the card or the page. */
export function useContactsView(start?: string) {
  const [selected, setSelected] = useState<string | undefined>(start);
  const [dialog, setDialog] = useState<ContactsDialog>();
  return { selected, setSelected, dialog, setDialog };
}
type View = ReturnType<typeof useContactsView>;

/** The Contacts card on Sharing: the group buttons, the first few people, See All. */
export function ContactsCard({ data, onChange }: { data: ContactsData; onChange: () => void }) {
  const view = useContactsView();
  const headId = useId();
  const group = data.groups.find((g) => g.id === view.selected);
  const shown = group ? data.contacts.filter((c) => group.members.includes(c.did)) : data.contacts;
  const more = shown.length > CARD_ROWS;
  return (
    <section className="oik-group" aria-labelledby={headId}>
      <header className="oik-group__head screen-contacts__head">
        <h2 id={headId} className="oik-group__title">
          {s.contacts}
        </h2>
        {data.contacts.length > 0 && <span className="screen-group-count">{data.contacts.length}</span>}
        {more && (
          <Link
            to={group ? `${CONTACTS_PATH}?group=${encodeURIComponent(group.id)}` : CONTACTS_PATH}
            className="screen-see-all"
            label={s.seeAllContacts(shown.length)}
          >
            {s.seeAll}
            <Icon name="chevron" />
          </Link>
        )}
      </header>
      <ContactsBody data={data} view={view} limit={CARD_ROWS} onChange={onChange} />
      <p className="oik-group__footnote">{s.contactsFootnote}</p>
      <ContactsDialogs data={data} view={view} onChange={onChange} />
    </section>
  );
}

/** Contacts on a page of their own: everyone, a search box, 20 to a page. */
export function ContactsPage({ info, group }: { info: NodeInfo; group?: string }) {
  const client = useClient();
  const contacts = useLoad(() => client.listContacts(), []);
  const groups = useLoad(() => client.listGroups(), []);
  const shares = useLoad(() => client.listShares(), []);
  const groupShares = useLoad(() => client.listGroupShares(), []);
  const spaces = useLoad(() => client.listSpaces(), []);
  const borrowed = useLoad(() => client.listBorrowed(), []);
  const view = useContactsView(group);
  const [adding, setAdding] = useState(false);
  const reload = () => {
    contacts.reload();
    groups.reload();
    shares.reload();
    groupShares.reload();
  };
  const error = [contacts.error, groups.error, shares.error, groupShares.error].find(Boolean);
  const data: ContactsData | undefined =
    contacts.data && groups.data && shares.data && groupShares.data
      ? {
          contacts: byName(contacts.data),
          groups: groups.data,
          shares: shares.data.filter((share) => share.status === "active"),
          groupShares: groupShares.data,
          fromThem: (spaces.data ?? []).filter((space) => space.kind === "remote"),
          lenders: (borrowed.data ?? []).map((b) => b.fromDid),
        }
      : undefined;
  return (
    <div className="screen-column">
      <ScreenHeader
        title={s.contacts}
        lede={data && data.contacts.length > 0 ? s.contactsLede(data.contacts.length, data.groups.length) : undefined}
      >
        <Button icon="person-plus" onClick={() => setAdding(true)}>
          {s.addContact}
        </Button>
      </ScreenHeader>
      {error && <ErrorText>{error}</ErrorText>}
      {data && (
        <section className="oik-group" aria-label={s.contacts}>
          <ContactsBody data={data} view={view} search onChange={reload} />
          <p className="oik-group__footnote">{s.contactsFootnote}</p>
          <ContactsDialogs data={data} view={view} onChange={reload} />
        </section>
      )}
      {adding && data && (
        <AddContact
          start="id"
          me={info.did}
          contacts={data.contacts}
          onClose={() => setAdding(false)}
          onAdded={() => {
            setAdding(false);
            reload();
          }}
        />
      )}
    </div>
  );
}

/** The group buttons, the picked group's own line, and the people. */
function ContactsBody({
  data,
  view,
  limit,
  search = false,
  onChange,
}: {
  data: ContactsData;
  view: View;
  /** At most this many people, the rest on Contacts. */
  limit?: number;
  /** A search box and pages of 20. */
  search?: boolean;
  onChange: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [offset, setOffset] = useState(0);
  const [editing, setEditing] = useState<string>();
  const [newName, setNewName] = useState("");
  const action = useAction();
  const removing = useAction();
  const group = data.groups.find((g) => g.id === view.selected);
  // Another group, or another search, starts at its first page.
  useEffect(() => setOffset(0), [view.selected, query]);

  const inGroup = group ? data.contacts.filter((c) => group.members.includes(c.did)) : data.contacts;
  const words = query.trim().toLowerCase();
  const matching = words ? inGroup.filter((c) => c.name.toLowerCase().includes(words)) : inGroup;
  const page = search ? matching.slice(offset, offset + PAGE) : matching.slice(0, limit);

  const removeFrom = async (g: Group, contact: Contact) => {
    if (heldBy(data.groupShares, g.id, contact.did).length > 0) {
      view.setDialog({ kind: "remove-from-group", group: g, contact });
      return;
    }
    const done = await removing.run(() => client.removeGroupMember({ id: g.id, did: contact.did }));
    if (done) {
      toast(strings.toast.removedFromGroup(contact.name, g.name));
      onChange();
    }
  };

  return (
    <>
      {data.contacts.length > 0 && <GroupChips data={data} view={view} />}
      {group && (
        <div className="screen-group-bar">
          <span className="screen-muted">{s.groupPeople(group.name, group.members.length)}</span>
          <span className="screen-group-bar__actions">
            <Button
              variant="quiet"
              icon="person-plus"
              disabled={group.members.length >= MAX_MEMBERS || group.members.length >= data.contacts.length}
              onClick={() => view.setDialog({ kind: "add-people", group })}
            >
              {s.addPeople}
            </Button>
            <Menu
              label={strings.common.moreActions(group.name)}
              items={[
                { label: s.rename, onSelect: () => view.setDialog({ kind: "rename-group", group }) },
                {
                  label: s.deleteGroup,
                  destructive: true,
                  onSelect: () => view.setDialog({ kind: "delete-group", group }),
                },
              ]}
            />
          </span>
        </div>
      )}
      {search && inGroup.length > PAGE && (
        <div className="screen-contacts__search">
          <TextField label={s.searchContacts} name="contacts-search" value={query} onChange={setQuery} />
        </div>
      )}
      {removing.error && <ErrorText>{removing.error}</ErrorText>}
      <ul className="oik-group__body">
        {data.contacts.length === 0 && <Row title={s.noContacts} muted />}
        {data.contacts.length > 0 && inGroup.length === 0 && group && (
          <Row title={s.nobodyInGroup(group.name)} muted />
        )}
        {inGroup.length > 0 && matching.length === 0 && <Row title={s.nobodyMatches} muted />}
        {page.map((contact) => {
          const count = data.shares.filter((share) => share.did === contact.did).length;
          const theirs = data.fromThem.filter((space) => space.fromDid === contact.did).map((space) => space.name);
          const lends = data.lenders.includes(contact.did);
          const outside = data.groups.filter((g) => !g.members.includes(contact.did));
          if (editing === contact.did) {
            return (
              <GroupPanel key={contact.did}>
                <form
                  className="screen-inline-form"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    if (!newName.trim()) {
                      action.fail(strings.common.nameRequired);
                      return;
                    }
                    const done = await action.run(() =>
                      client.renameContact({ did: contact.did, name: newName.trim() }),
                    );
                    if (done) {
                      toast(strings.toast.contactRenamed(newName.trim()));
                      setEditing(undefined);
                      onChange();
                    }
                  }}
                >
                  <TextField
                    label={s.contactName}
                    name="contact-name"
                    value={newName}
                    onChange={(value) => {
                      setNewName(value);
                      action.clear();
                    }}
                    error={action.error}
                    autoFocus
                  />
                  <Button
                    onClick={() => {
                      setEditing(undefined);
                      action.clear();
                    }}
                  >
                    {strings.common.cancel}
                  </Button>
                  <Button type="submit" disabled={action.busy}>
                    {strings.common.save}
                  </Button>
                </form>
              </GroupPanel>
            );
          }
          return (
            <Row
              key={contact.did}
              leading={<Avatar name={contact.name} />}
              title={contact.name}
              meta={[
                count > 0 ? s.sharesCount(count) : theirs.length === 0 && !lends ? s.noShares : null,
                theirs.length > 0 ? s.sharesWithYou(theirs) : null,
                lends ? s.lendsYouShort : null,
              ]
                .filter(Boolean)
                .join(" · ")}
              trailing={
                <Menu
                  label={strings.common.moreActions(contact.name)}
                  items={[
                    {
                      label: s.rename,
                      onSelect: () => {
                        setEditing(contact.did);
                        setNewName(contact.name);
                      },
                    },
                    ...(outside.length > 0
                      ? [{ label: s.addToGroup, onSelect: () => view.setDialog({ kind: "add-to-group", contact }) }]
                      : []),
                    ...(group ? [{ label: s.removeFrom(group.name), onSelect: () => void removeFrom(group, contact) }] : []),
                    {
                      label: s.remove,
                      destructive: true,
                      onSelect: () => view.setDialog({ kind: "remove-contact", contact }),
                    },
                  ]}
                />
              }
            />
          );
        })}
      </ul>
      {search && matching.length > PAGE && (
        <div className="screen-pager screen-contacts__pager">
          <span className="screen-muted">
            {s.invitesRange(offset + 1, Math.min(offset + PAGE, matching.length), matching.length)}
          </span>
          <span>
            <Button variant="quiet" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>
              {strings.collections.previous}
            </Button>
            <Button
              variant="quiet"
              disabled={offset + PAGE >= matching.length}
              onClick={() => setOffset(offset + PAGE)}
            >
              {strings.collections.next}
            </Button>
          </span>
        </div>
      )}
    </>
  );
}

/** All, a button for each group (the first few; More holds the rest), New Group. */
function GroupChips({ data, view }: { data: ContactsData; view: View }) {
  const groups = data.groups;
  let shown = groups.slice(0, CHIPS);
  // The picked group stays in sight when More holds it.
  const picked = groups.find((g) => g.id === view.selected);
  if (picked && !shown.includes(picked)) shown = [...shown, picked];
  const rest = groups.filter((g) => !shown.includes(g));
  return (
    <div className="screen-chips" role="group" aria-label={s.groupsLabel}>
      <button
        type="button"
        className="screen-chip"
        aria-pressed={!picked}
        aria-label={s.groupChip(s.allContacts, data.contacts.length)}
        onClick={() => view.setSelected(undefined)}
      >
        {s.allContacts}
        <span className="screen-chip__count">{data.contacts.length}</span>
      </button>
      {shown.map((g) => (
        <button
          key={g.id}
          type="button"
          className="screen-chip"
          aria-pressed={g.id === view.selected}
          aria-label={s.groupChip(g.name, g.members.length)}
          onClick={() => view.setSelected(g.id)}
        >
          {g.name}
          <span className="screen-chip__count">{g.members.length}</span>
        </button>
      ))}
      {rest.length > 0 && (
        <Menu
          label={s.moreGroups}
          trigger={{ chip: true, text: s.moreGroups }}
          search={s.findGroup}
          items={rest.map((g) => ({
            label: g.name,
            hint: String(g.members.length),
            onSelect: () => view.setSelected(g.id),
          }))}
        />
      )}
      <button
        type="button"
        className="screen-chip screen-chip--add"
        onClick={() => view.setDialog({ kind: "new-group" })}
      >
        <Icon name="plus" />
        {s.newGroup}
      </button>
    </div>
  );
}

/** The dialog the lists have open, if any. */
function ContactsDialogs({ data, view, onChange }: { data: ContactsData; view: View; onChange: () => void }) {
  const open = view.dialog;
  if (!open) return null;
  const close = () => view.setDialog(undefined);
  const done = () => {
    close();
    onChange();
  };
  switch (open.kind) {
    case "new-group":
      return (
        <NewGroupDialog
          contacts={data.contacts}
          onClose={close}
          onCreated={(group) => {
            done();
            view.setSelected(group.id);
          }}
        />
      );
    case "add-people":
      return <AddPeopleDialog group={open.group} data={data} onClose={close} onDone={done} />;
    case "rename-group":
      return <RenameGroupDialog group={open.group} onClose={close} onDone={done} />;
    case "delete-group":
      return (
        <DeleteGroupDialog
          group={open.group}
          data={data}
          onClose={close}
          onDone={() => {
            done();
            view.setSelected(undefined);
          }}
        />
      );
    case "add-to-group":
      return <AddToGroupDialog contact={open.contact} data={data} onClose={close} onDone={done} />;
    case "remove-from-group":
      return (
        <RemoveFromGroupDialog group={open.group} contact={open.contact} data={data} onClose={close} onDone={done} />
      );
    case "remove-contact":
      return <RemoveContactDialog contact={open.contact} onClose={close} onDone={done} />;
  }
}

/**
 * Contacts to tick, with a search box, Select All for the ones shown (those
 * that match, while searching) and how many are ticked, with Clear
 * Selection, as mail and contact apps have them. More than `room` may be
 * ticked, by Select All too; the dialog then can't go on, and says how many
 * to untick.
 */
function PeoplePicker({
  people,
  chosen,
  onChange,
  room,
}: {
  people: Contact[];
  chosen: Set<string>;
  onChange: (chosen: Set<string>) => void;
  /** How many may be ticked for the group to hold them. */
  room: number;
}) {
  const [query, setQuery] = useState("");
  const words = query.trim().toLowerCase();
  const shown = words ? people.filter((c) => c.name.toLowerCase().includes(words)) : people;
  const over = chosen.size - room;
  const shownChosen = shown.filter((c) => chosen.has(c.did)).length;
  const allShown = shown.length > 0 && shownChosen === shown.length;
  const tickAll = (on: boolean) => {
    const next = new Set(chosen);
    for (const contact of shown) {
      if (on) next.add(contact.did);
      else next.delete(contact.did);
    }
    onChange(next);
  };
  return (
    <div className="screen-picker">
      <TextField label={s.searchPeople} name="people-search" value={query} onChange={setQuery} />
      <div className="screen-picker__all">
        <Checkbox
          label={s.selectAll}
          checked={allShown}
          indeterminate={shownChosen > 0 && !allShown}
          disabled={shown.length === 0}
          onChange={tickAll}
        />
        <span className="screen-picker__count">
          <span className="screen-muted" aria-live="polite">
            {s.chosen(chosen.size)}
          </span>
          {chosen.size > 0 && (
            <Button variant="quiet" onClick={() => onChange(new Set())}>
              {s.clearSelection}
            </Button>
          )}
        </span>
      </div>
      <div aria-live="polite">
        {over > 0 && <p className="screen-help screen-help--error">{s.untickToFit(over, MAX_MEMBERS)}</p>}
      </div>
      <ul className="screen-picker__list" aria-label={s.members}>
        {shown.length === 0 && <li className="screen-muted">{s.nobodyMatches}</li>}
        {shown.map((contact) => {
          const on = chosen.has(contact.did);
          return (
            <li key={contact.did}>
              <Checkbox
                label={
                  <span className="screen-cell-person">
                    <Avatar name={contact.name} small />
                    {contact.name}
                  </span>
                }
                checked={on}
                onChange={(checked) => {
                  const next = new Set(chosen);
                  if (checked) next.add(contact.did);
                  else next.delete(contact.did);
                  onChange(next);
                }}
              />
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function NewGroupDialog({
  contacts,
  onClose,
  onCreated,
}: {
  contacts: Contact[];
  onClose: () => void;
  onCreated: (group: Group) => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [name, setName] = useState("");
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [problem, setProblem] = useState<string>();
  const action = useAction();
  return (
    <Dialog
      title={s.newGroup}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button type="submit" form="new-group" variant="primary" disabled={action.busy || chosen.size > MAX_MEMBERS}>
            {s.create}
          </Button>
        </>
      }
    >
      <form
        id="new-group"
        className="screen-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!name.trim()) {
            setProblem(s.groupNameRequired);
            return;
          }
          if (chosen.size > MAX_MEMBERS) return;
          const group = await action.run(
            () => client.createGroup({ name: name.trim(), members: [...chosen] }),
            (err) => (err.code === "conflict" || err.code === "invalid" ? asSentence(err) : undefined),
          );
          if (group) {
            toast(strings.toast.groupCreated(group.name));
            onCreated(group);
          }
        }}
      >
        <TextField
          label={s.groupName}
          name="group-name"
          value={name}
          onChange={(value) => {
            setName(value);
            setProblem(undefined);
            action.clear();
          }}
          error={problem}
          autoFocus
        />
        <PeoplePicker people={contacts} chosen={chosen} onChange={setChosen} room={MAX_MEMBERS} />
        {action.error && <ErrorText>{action.error}</ErrorText>}
      </form>
    </Dialog>
  );
}

/**
 * Asks whether people put in groups get the groups' shares too, before
 * they are put in: Not Now puts them in without.
 */
function ShareTooStep({
  names,
  groups,
  shares,
  busy,
  error,
  onAnswer,
  onClose,
}: {
  names: string[];
  groups: string[];
  shares: GroupShare[];
  busy: boolean;
  error?: string;
  onAnswer: (share: boolean) => void;
  onClose: () => void;
}) {
  return (
    <Dialog
      title={s.shareTooTitle(names)}
      closeLabel={strings.common.close}
      onClose={onClose}
      closeButton={false}
      footer={
        <>
          <Button disabled={busy} onClick={() => onAnswer(false)}>
            {s.notNow}
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => onAnswer(true)}>
            {s.share}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.shareTooBody(s.namesAndMore(groups, 0), spacesOf(shares))}</p>
      {error && <ErrorText>{error}</ErrorText>}
    </Dialog>
  );
}

function AddPeopleDialog({
  group,
  data,
  onClose,
  onDone,
}: {
  group: Group;
  data: ContactsData;
  onClose: () => void;
  onDone: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [asking, setAsking] = useState(false);
  const action = useAction();
  const outside = data.contacts.filter((c) => !group.members.includes(c.did));
  const room = MAX_MEMBERS - group.members.length;
  const live = liveShares(data.groupShares, group.id);
  const names = data.contacts.filter((c) => chosen.has(c.did)).map((c) => c.name);
  const add = async (share: boolean) => {
    const done = await action.run(() => client.addGroupMembers({ id: group.id, members: [...chosen], share }));
    if (done) {
      toast(strings.toast.addedToGroup(names, group.name));
      onDone();
    }
  };
  if (asking) {
    return (
      <ShareTooStep
        names={names}
        groups={[group.name]}
        shares={live}
        busy={action.busy}
        error={action.error}
        onAnswer={(share) => void add(share)}
        onClose={onClose}
      />
    );
  }
  return (
    <Dialog
      title={s.addPeopleTo(group.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={action.busy || chosen.size === 0 || chosen.size > room}
            onClick={() => (live.length > 0 ? setAsking(true) : void add(false))}
          >
            {s.add}
          </Button>
        </>
      }
    >
      {outside.length === 0 ? (
        <p className="oik-dialog__text">{s.everyoneInGroup(group.name)}</p>
      ) : (
        <PeoplePicker
          people={outside}
          chosen={chosen}
          onChange={setChosen}
          room={room}
        />
      )}
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </Dialog>
  );
}

function AddToGroupDialog({
  contact,
  data,
  onClose,
  onDone,
}: {
  contact: Contact;
  data: ContactsData;
  onClose: () => void;
  onDone: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [asking, setAsking] = useState(false);
  const action = useAction();
  const outside = data.groups.filter((g) => !g.members.includes(contact.did));
  const picked = outside.filter((g) => chosen.has(g.id));
  const live = picked.flatMap((g) => liveShares(data.groupShares, g.id));
  const add = async (share: boolean) => {
    for (const g of picked) {
      const done = await action.run(() => client.addGroupMembers({ id: g.id, members: [contact.did], share }));
      if (!done) return;
      toast(strings.toast.addedToGroup([contact.name], g.name));
    }
    onDone();
  };
  if (asking) {
    return (
      <ShareTooStep
        names={[contact.name]}
        groups={picked.filter((g) => live.some((share) => share.group === g.id)).map((g) => g.name)}
        shares={live}
        busy={action.busy}
        error={action.error}
        onAnswer={(share) => void add(share)}
        onClose={onClose}
      />
    );
  }
  return (
    <Dialog
      title={s.addToGroupTitle(contact.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={action.busy || picked.length === 0}
            onClick={() => (live.length > 0 ? setAsking(true) : void add(false))}
          >
            {s.add}
          </Button>
        </>
      }
    >
      {outside.length === 0 ? (
        <p className="oik-dialog__text">{s.inEveryGroup(contact.name)}</p>
      ) : (
        <ul className="screen-picker__list" aria-label={s.groupsLabel}>
          {outside.map((g) => (
            <li key={g.id}>
              <Checkbox
                label={s.groupPeople(g.name, g.members.length)}
                checked={chosen.has(g.id)}
                disabled={g.members.length >= MAX_MEMBERS}
                onChange={(checked) => {
                  const next = new Set(chosen);
                  if (checked) next.add(g.id);
                  else next.delete(g.id);
                  setChosen(next);
                }}
              />
            </li>
          ))}
        </ul>
      )}
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </Dialog>
  );
}

function RemoveFromGroupDialog({
  group,
  contact,
  data,
  onClose,
  onDone,
}: {
  group: Group;
  contact: Contact;
  data: ContactsData;
  onClose: () => void;
  onDone: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [stop, setStop] = useState("stop");
  const action = useAction();
  const held = heldBy(data.groupShares, group.id, contact.did);
  return (
    <Dialog
      title={s.removeFromTitle(contact.name, group.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      closeButton={false}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={action.busy}
            onClick={async () => {
              const done = await action.run(() =>
                client.removeGroupMember({ id: group.id, did: contact.did, stop: stop === "stop" }),
              );
              if (done) {
                toast(strings.toast.removedFromGroup(contact.name, group.name));
                onDone();
              }
            }}
          >
            {s.remove}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.sharesThrough(contact.name, held.length, group.name, spacesOf(held))}</p>
      <ChoiceList
        label={s.theseShares}
        name="remove-from-group"
        value={stop}
        onChange={setStop}
        choices={[
          { value: "stop", title: s.stopThem },
          { value: "keep", title: s.keepAsTheirs(contact.name) },
        ]}
      />
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </Dialog>
  );
}

function DeleteGroupDialog({
  group,
  data,
  onClose,
  onDone,
}: {
  group: Group;
  data: ContactsData;
  onClose: () => void;
  onDone: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [stop, setStop] = useState("stop");
  const action = useAction();
  const live = liveShares(data.groupShares, group.id);
  const remove = async () => {
    const done = await action.run(() => client.deleteGroup({ id: group.id, stop: stop === "stop" }));
    if (done) {
      toast(strings.toast.groupDeleted(group.name));
      onDone();
    }
  };
  if (live.length === 0) {
    return (
      <ConfirmDialog
        title={s.deleteGroupTitle(group.name)}
        body={s.deleteGroupBody}
        confirmLabel={s.delete}
        cancelLabel={strings.common.cancel}
        busy={action.busy}
        error={action.error}
        onConfirm={() => void remove()}
        onCancel={onClose}
      />
    );
  }
  return (
    <Dialog
      title={s.deleteGroupTitle(group.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      closeButton={false}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={action.busy} onClick={() => void remove()}>
            {s.delete}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.groupShares(group.name, live.length, spacesOf(live))}</p>
      <ChoiceList
        label={s.theseShares}
        name="delete-group"
        value={stop}
        onChange={setStop}
        choices={[
          { value: "stop", title: s.stopThem },
          { value: "keep", title: s.keepAsEach },
        ]}
      />
      <p className="screen-help">{s.deleteGroupBody}</p>
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </Dialog>
  );
}

function RenameGroupDialog({ group, onClose, onDone }: { group: Group; onClose: () => void; onDone: () => void }) {
  const client = useClient();
  const toast = useToast();
  const [name, setName] = useState(group.name);
  const action = useAction();
  return (
    <Dialog
      title={s.renameGroupTitle(group.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button type="submit" form="rename-group" variant="primary" disabled={action.busy}>
            {strings.common.save}
          </Button>
        </>
      }
    >
      <form
        id="rename-group"
        className="screen-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!name.trim()) {
            action.fail(s.groupNameRequired);
            return;
          }
          const done = await action.run(
            () => client.renameGroup({ id: group.id, name: name.trim() }),
            (err) => (err.code === "conflict" || err.code === "invalid" ? asSentence(err) : undefined),
          );
          if (done) {
            toast(strings.toast.contactRenamed(done.name));
            onDone();
          }
        }}
      >
        <TextField
          label={s.groupName}
          name="group-name"
          value={name}
          onChange={(value) => {
            setName(value);
            action.clear();
          }}
          error={action.error}
          autoFocus
          selectOnFocus
        />
      </form>
    </Dialog>
  );
}

function RemoveContactDialog({ contact, onClose, onDone }: { contact: Contact; onClose: () => void; onDone: () => void }) {
  const client = useClient();
  const toast = useToast();
  const remove = useAction();
  return (
    <ConfirmDialog
      title={s.removeTitle(contact.name)}
      body={s.removeBody}
      confirmLabel={s.remove}
      cancelLabel={strings.common.cancel}
      busy={remove.busy}
      error={remove.error}
      onConfirm={async () => {
        const done = await remove.run(() => client.removeContact({ did: contact.did }));
        if (done) {
          toast(strings.toast.removed(contact.name));
          onDone();
        }
      }}
      onCancel={onClose}
    />
  );
}

/** Add a contact, the one way in: an invite they sent (which names them
 * and what they share), or their ID; with this data center's own ID to
 * copy, for them to add you. */
export function AddContact({
  start,
  me,
  contacts,
  onClose,
  onAdded,
}: {
  start: "code" | "id";
  /** This data center's own ID, which is never a contact. */
  me: string;
  contacts: Contact[];
  onClose: () => void;
  onAdded: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const [how, setHow] = useState(start);
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [did, setDid] = useState("");
  // A problem with one field, shown under that field.
  const [problem, setProblem] = useState<{ field: "code" | "name" | "id"; message: string }>();
  const action = useAction();
  // The node's words name what is wrong with a code; other failures get
  // the general wording.
  const describeCode: Describe = (e) => (e.code === "invalid" || e.code === "conflict" ? asSentence(e) : undefined);
  const edited = () => {
    setProblem(undefined);
    action.clear();
  };
  // The dialog opens on its first control; the field to fill is focused
  // after it, and again when the way changes (the dialog's effect runs first).
  useEffect(() => {
    document
      .querySelector<HTMLElement>(how === "code" ? '#add-contact [name="invite-code"]' : '#add-contact [name="contact-name"]')
      ?.focus();
  }, [how]);

  const submit = async () => {
    if (how === "code") {
      if (!code.trim()) {
        setProblem({ field: "code", message: s.inviteCodeRequired });
        return;
      }
      if (await action.run(() => client.addInvite({ invite: code }), describeCode)) onAdded();
      return;
    }
    const id = fullId(did);
    const known = contacts.find((c) => c.did === id);
    const field = !name.trim()
      ? { field: "name" as const, message: strings.common.nameRequired }
      : !did.trim()
        ? { field: "id" as const, message: s.idRequired }
        : id === me
          ? { field: "id" as const, message: s.idIsYours }
          : known
            ? { field: "id" as const, message: s.idTaken(known.name) }
            : undefined;
    setProblem(field);
    if (field) return;
    let invalid = false;
    const added = await action.run(
      () => client.addContact({ did: id, name: name.trim() }),
      (err) => {
        invalid = err.code === "invalid";
        return undefined;
      },
    );
    if (added) {
      toast(strings.toast.contactAdded(name.trim()));
      onAdded();
    } else if (invalid) {
      action.clear();
      setProblem({ field: "id", message: s.idInvalid });
    }
  };

  return (
    <Dialog
      title={s.addContact}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button type="submit" form="add-contact" variant="primary" disabled={action.busy}>
            {how === "code" ? s.addInviteYes : s.add}
          </Button>
        </>
      }
    >
      <form
        id="add-contact"
        className="screen-form"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <ChoiceList
          label={s.addHow}
          name="add-contact-how"
          value={how}
          onChange={(value) => {
            setHow(value === "code" ? "code" : "id");
            edited();
          }}
          choices={[
            { value: "id", title: s.byId, meta: s.byIdHelp, leading: <Icon name="person-plus" /> },
            { value: "code", title: s.byInvite, meta: s.byInviteHelp, leading: <Icon name="key" /> },
          ]}
        />
        {how === "code" ? (
          <TextArea
            label={s.inviteCode}
            name="invite-code"
            hint={s.inviteCodeHint}
            value={code}
            onChange={(value) => {
              setCode(value);
              edited();
            }}
            error={problem?.field === "code" ? problem.message : (action.error ?? undefined)}
            mono
            autoFocus
          />
        ) : (
          <>
            <TextField
              label={s.contactName}
              name="contact-name"
              value={name}
              onChange={(value) => {
                setName(value);
                edited();
              }}
              error={problem?.field === "name" ? problem.message : undefined}
              autoFocus
            />
            <TextField
              label={s.contactId}
              name="contact-id"
              value={did}
              onChange={(value) => {
                setDid(value);
                edited();
              }}
              error={problem?.field === "id" ? problem.message : undefined}
              mono
            />
            {action.error && <ErrorText>{action.error}</ErrorText>}
          </>
        )}
      </form>
      <InsetWell>
        <div className="screen-your-id">
          <span className="screen-your-id__text">
            <span className="oik-label">{s.yourId}</span>
            <span className="oik-mono" translate="no">
              {shortId(me)}
            </span>
            <span className="screen-help">{s.yourIdBody}</span>
          </span>
          <CopyButton value={shortId(me)} copyLabel={strings.common.copy} copiedLabel={strings.common.copied} />
        </div>
      </InsetWell>
    </Dialog>
  );
}
