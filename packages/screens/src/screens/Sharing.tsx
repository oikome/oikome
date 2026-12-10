// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Sharing: what you share and with whom, and your contacts. New Share opens
// the same share dialog as a collection's Share button. An invite a
// contact's data center delivered (#37), or one someone sent as a code and
// added here (Add an Invite), waits at the top, as the prototype's notice,
// until it is accepted or declined; with more than one, the rest stack
// behind it and open their own list (Invites). A share with a group (#38)
// is one row, opened to see each member's. Compute lends this computer to
// contacts, and lists the computers lent to you.

import { useEffect, useState } from "react";
import {
  Avatar,
  Button,
  Checkbox,
  CopyField,
  Dialog,
  ErrorText,
  Group,
  GroupPanel,
  Icon,
  InsetWell,
  Menu,
  Row,
  Segmented,
  SkeletonRows,
  Status,
  Switch,
  TextField,
  Tile,
  collectionTones,
  useToast,
} from "@oikome/ui";
import type { Borrowed, Contact, GroupShare, LendInvite, Lending, NodeInfo, Share } from "@oikome/client";
import type { StatusKind } from "@oikome/ui";
import { useAction, useClient, useLoad } from "../data";
import { toastReach, useReachPrompt } from "../reach";
import type { ReachFor } from "../reach";
import { ago, dateFromSeconds } from "../format";
import { INVITES_ARRIVED, invitesHandled } from "../invites";
import { ScreenHeader } from "../parts";
import { navigate } from "../router";
import { strings } from "../strings";
import { InviteStack } from "./Invites";
import { GroupAvatar, ShareDialog } from "./ShareDialog";
import { AddContact, ContactsCard, byName } from "./Contacts";
import { Devices } from "./Devices";

const s = strings.sharing;

export function Sharing({
  info,
  startAdding = false,
  startSharing = false,
  startInviting = false,
  startLending = false,
}: {
  info: NodeInfo;
  /** Opened to add a contact (?add=1), from a share that needs one first. */
  startAdding?: boolean;
  /** Opened to share something (?share=1), from the ⌘K palette. */
  startSharing?: boolean;
  /** Opened to add an invite someone sent (?invite=1), from the palette. */
  startInviting?: boolean;
  /** Opened to lend this computer (?lend=1), from the palette. */
  startLending?: boolean;
}) {
  const client = useClient();
  const spaces = useLoad(() => client.listSpaces(), []);
  const shares = useLoad(() => client.listShares(), []);
  const contacts = useLoad(() => client.listContacts(), []);
  const groups = useLoad(() => client.listGroups(), []);
  const groupShares = useLoad(() => client.listGroupShares(), []);
  // The newest invite, and how many there are: the rest are on their own page.
  const invites = useLoad(() => client.listInvites({ limit: 1 }), []);
  const lending = useLoad(() => client.lending(), []);
  const borrowed = useLoad(() => client.listBorrowed(), []);
  // The share dialog, open on a collection and a contact when Share Again opened it.
  const [composing, setComposing] = useState<{ collection?: string; did?: string } | undefined>(
    startSharing ? {} : undefined,
  );
  // Shared by You, narrowed to one group's shares and its members' own.
  const [byGroup, setByGroup] = useState<string>();
  // Add Contact, open on one of its two ways: an invite they sent, or their ID.
  const [addingContact, setAddingContact] = useState<"code" | "id" | undefined>(
    startInviting ? "code" : startAdding ? "id" : undefined,
  );
  const [lendingOpen, setLendingOpen] = useState(startLending);
  const [borrowing, setBorrowing] = useState<Borrowed>();
  useEffect(() => {
    if (startSharing || startInviting || startAdding || startLending) {
      setComposing(startSharing ? {} : undefined);
      setAddingContact(startInviting ? "code" : startAdding ? "id" : undefined);
      setLendingOpen(startLending);
      // Drop the ?share=1 kind of query, so a reload does not open the dialog again.
      navigate("/sharing", { replace: true });
    }
  }, [startSharing, startInviting, startAdding, startLending]);
  const stop = useAction();
  const toast = useToast();

  const local = (spaces.data ?? []).filter((space) => space.kind !== "remote");
  const all = shares.data ?? [];
  const sorted = byName(contacts.data ?? []);
  const filter = (groups.data ?? []).find((g) => g.id === byGroup);
  // A member's share given through a group is listed in the group's row.
  const own = all.filter((share) => !share.groupShare && (!filter || filter.members.includes(share.did)));
  const viaGroups = (groupShares.data ?? []).filter((share) => !filter || share.group === filter.id);
  type Line = { kind: "own"; share: Share } | { kind: "group"; share: GroupShare };
  const lines: Line[] = [
    ...own.map((share) => ({ kind: "own" as const, share })),
    ...viaGroups.map((share) => ({ kind: "group" as const, share })),
  ].sort(
    (a, b) =>
      Number(b.share.status === "active") - Number(a.share.status === "active") ||
      b.share.issuedAtMs - a.share.issuedAtMs,
  );
  const activeCount = lines.filter((line) => line.share.status === "active").length;
  const endedCount = lines.length - activeCount;
  const reload = () => {
    spaces.reload();
    shares.reload();
    contacts.reload();
    groups.reload();
    groupShares.reload();
    invites.reload();
    lending.reload();
    borrowed.reload();
    // The sidebar's count of invites follows at once.
    invitesHandled();
  };
  // An invite a contact delivered while this page is open shows up in it.
  useEffect(() => {
    const arrived = () => invites.reload();
    window.addEventListener(INVITES_ARRIVED, arrived);
    return () => window.removeEventListener(INVITES_ARRIVED, arrived);
  }, [invites.reload]);
  // A group's invites on their way: the list follows them until all are
  // sent, asking again after each answer, a failed one too.
  const sending = (groupShares.data ?? []).some((share) => share.members.some((m) => m.state === "sending"));
  useEffect(() => {
    if (!sending || groupShares.loading) return;
    const timer = window.setTimeout(() => {
      groupShares.reload();
      shares.reload();
    }, 2000);
    return () => window.clearTimeout(timer);
  }, [sending, groupShares.loading, groupShares.reload, shares.reload]);
  // The same colors as on Collections: built from the same list of names.
  const toneOf = collectionTones((spaces.data ?? []).map((space) => space.name));

  return (
    <>
      <ScreenHeader title={s.title} lede={s.lede}>
        <Button icon="person-plus" onClick={() => setAddingContact("id")}>
          {s.addContact}
        </Button>
        <Button variant="primary" icon="plus" onClick={() => setComposing({})}>
          {s.newShare}
        </Button>
      </ScreenHeader>

      {invites.data && <InviteStack page={invites.data} onDone={reload} />}

      {[spaces.error, shares.error, contacts.error, groups.error, groupShares.error, stop.error]
        .filter(Boolean)
        .slice(0, 1)
        .map((e) => (
          <ErrorText key="error">{e}</ErrorText>
        ))}

      {/* Cards in rows, as in the prototype: each row's two share their edges. */}
      <div className="screen-dash screen-dash--split screen-dash--rows">
        <section className="oik-group" aria-labelledby="shared-by-you">
          <header className="oik-group__head">
            <h2 id="shared-by-you" className="oik-group__title">
              {s.sharedByYou}
            </h2>
            <span className="screen-shares__tools">
            {shares.data && <span className="screen-group-count">{s.counts(activeCount, endedCount)}</span>}
            {(groups.data ?? []).length > 0 && (
                <Menu
                  label={s.groupFilter}
                  trigger={{ chip: true, text: filter?.name ?? s.allGroups }}
                  search={s.findGroup}
                  items={[
                    { label: s.allGroups, checked: !filter, onSelect: () => setByGroup(undefined) },
                    ...(groups.data ?? []).map((g) => ({
                      label: g.name,
                      checked: g.id === filter?.id,
                      onSelect: () => setByGroup(g.id),
                    })),
                  ]}
                />
            )}
            </span>
          </header>
          {!shares.data && !shares.error ? (
            <ul className="oik-group__body">
              <SkeletonRows count={2} />
            </ul>
          ) : lines.length === 0 ? (
            <p className="screen-panel__empty">{s.nothingShared}</p>
          ) : (
            <div className="screen-table-in-card">
              <table className="oik-table screen-shares" aria-label={s.sharedByYou}>
                <thead>
                  <tr>
                    <th scope="col">{s.colCollection}</th>
                    <th scope="col">{s.colWith}</th>
                    <th scope="col">{s.colAccess}</th>
                    <th scope="col">{s.colUntil}</th>
                    <th scope="col">
                      <span className="oik-visually-hidden">{s.stop}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {lines.map((line) => {
                    if (line.kind === "group") {
                      return (
                        <GroupShareRows
                          key={line.share.id}
                          share={line.share}
                          onShareAgain={(did) => setComposing({ collection: line.share.space, did })}
                          onChange={reload}
                        />
                      );
                    }
                    const share = line.share;
                    const name = share.contactName ?? strings.common.unknown;
                    const on = share.status === "active";
                    return (
                      <tr key={share.id} className={on ? undefined : "screen-row-ended"}>
                        <td className="screen-cell-mono" translate="no">
                          {share.space}
                        </td>
                        <td>
                          <span className="screen-cell-person">
                            <Avatar name={name} small />
                            {name}
                          </span>
                          {on && share.waiting && <span className="screen-cell-sub">{s.waitingAccept}</span>}
                          {on && !share.reachOutside && (
                            <span className="screen-cell-sub">{strings.reach.onlyOnNetwork(name)}</span>
                          )}
                        </td>
                        <td>
                          {on ? (
                            <Status kind={share.access === "copy" ? "run" : "ok"}>
                              {share.access === "copy" ? s.accessCopyShort : s.accessViewShort}
                            </Status>
                          ) : (
                            <Status kind="off">
                              {share.status === "expired" ? s.expired : s.endedShort}
                            </Status>
                          )}
                        </td>
                        <td className="screen-cell-mono">{dateFromSeconds(share.expiresAt)}</td>
                        <td className="screen-cell-action">
                          {on && (
                            <Button
                              variant="quiet"
                              disabled={stop.busy}
                              aria-label={`${s.stop}: ${share.space}, ${name}`}
                              onClick={async () => {
                                const done = await stop.run(() => client.revokeShare({ id: share.id }));
                                if (done) {
                                  toast(strings.toast.stopped(share.space, name));
                                  reload();
                                }
                              }}
                            >
                              {s.stopShort}
                            </Button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </section>

        <ContactsCard
          data={{
            contacts: sorted,
            groups: groups.data ?? [],
            shares: all.filter((share) => share.status === "active"),
            groupShares: groupShares.data ?? [],
            fromThem: (spaces.data ?? []).filter((space) => space.kind === "remote"),
            lenders: (borrowed.data ?? []).map((b) => b.fromDid),
          }}
          onChange={reload}
        />

        <Devices />

        <Compute
          lending={lending.data}
          borrowed={borrowed.data}
          onLend={() => setLendingOpen(true)}
          onOpen={setBorrowing}
          onChange={reload}
        />

      </div>

      {composing && spaces.data && contacts.data && shares.data && (
        <ShareDialog
          collection={composing.collection}
          initialDid={composing.did}
          spaces={local}
          contacts={sorted}
          groups={groups.data ?? []}
          shares={shares.data}
          groupShares={groupShares.data ?? []}
          toneOf={toneOf}
          onClose={() => setComposing(undefined)}
          onChange={reload}
        />
      )}
      {lendingOpen && lending.data && contacts.data && (
        <LendDialog
          lending={lending.data}
          contacts={contacts.data}
          onClose={() => setLendingOpen(false)}
          onSaved={reload}
        />
      )}
      {borrowing && (
        <BorrowDialog
          borrowed={borrowing}
          onClose={() => setBorrowing(undefined)}
          onChange={reload}
          onShare={() => {
            setBorrowing(undefined);
            setComposing({});
          }}
        />
      )}
      {addingContact && (
        <AddContact
          start={addingContact}
          me={info.did}
          contacts={sorted}
          onClose={() => setAddingContact(undefined)}
          onAdded={() => {
            setAddingContact(undefined);
            reload();
          }}
        />
      )}
    </>
  );
}

const BORROW_STATUS: Record<Borrowed["status"], StatusKind> = {
  available: "ok",
  unavailable: "off",
  unreachable: "idle",
  ended: "off",
};

/** Lend this computer (a switch, and Change for whom and how much); computers lent to you. */
function Compute({
  lending,
  borrowed,
  onLend,
  onOpen,
  onChange,
}: {
  lending?: Lending;
  borrowed?: Borrowed[];
  onLend: () => void;
  /** Open a computer lent to you: what went there, and whether to use it. */
  onOpen: (borrowed: Borrowed) => void;
  onChange: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const act = useAction();
  const reach = useReachPrompt();
  const names = (lending?.people ?? []).map((p) => p.name ?? strings.common.unknown);
  const meta = !lending
    ? undefined
    : names.length === 0
      ? s.notLent
      : [lending.on ? null : s.paused, s.lentTo(names), s.tasksAtOnce(lending.concurrent), s.perHour(lending.perHour)]
          .filter(Boolean)
          .join(" · ");
  return (
    <>
    {reach.prompt}
    <Group title={s.compute} footnote={s.computeFootnote}>
      <Row
        leading={<Tile icon="cpu" tone="sage" />}
        title={s.lendRow}
        meta={meta}
        trailing={
          <span className="screen-compute__acts">
            <Button variant="quiet" onClick={onLend}>
              {s.change}
            </Button>
            <Switch
              label={s.lendSwitch}
              checked={lending?.on ?? false}
              disabled={!lending || act.busy}
              onChange={async (on) => {
                if (!lending) return;
                // Nobody to lend to yet: choose first.
                if (on && lending.people.length === 0) {
                  onLend();
                  return;
                }
                // Lent again: the people lent to reach it from outside only if allowed.
                const what: ReachFor = { kind: "lend", names };
                const choice = on ? await reach.ask(what) : undefined;
                if (choice === null) return;
                const saved = await act.run(() =>
                  client.setLending({
                    on,
                    people: lending.people.map((p) => p.did),
                    concurrent: lending.concurrent,
                    perHour: lending.perHour,
                    reach: choice,
                  }),
                );
                if (saved) {
                  if (choice) void toastReach(client, toast, what, choice);
                  else toast(on ? s.lendOn : s.lendOff);
                  onChange();
                }
              }}
            />
          </span>
        }
      />
      {(borrowed ?? []).map((b) => (
        <Row
          key={b.id}
          leading={<Tile icon="cpu" tone="lavender" />}
          title={s.borrowedTitle(b.fromName)}
          meta={[
            b.inUse ? s.inUse : null,
            s.lendsYouMeta(
              [
                b.concurrent != null ? s.tasksAtOnce(b.concurrent) : null,
                b.perHour != null ? s.perHour(b.perHour) : null,
                s.inviteUntil(dateFromSeconds(b.expiresAt)),
              ].filter((part): part is string => part !== null),
            ),
          ]
            .filter(Boolean)
            .join(" · ")}
          trailing={
            <span className="screen-compute__acts">
              <Status kind={BORROW_STATUS[b.status]}>{s.borrowStatus[b.status]}</Status>
              <Button variant="quiet" onClick={() => onOpen(b)}>
                {s.borrowDetails}
              </Button>
              <Menu
                label={strings.common.moreActions(s.borrowedTitle(b.fromName))}
                items={[
                  {
                    label: s.stopUsing,
                    destructive: true,
                    onSelect: async () => {
                      const left = await act.run(() => client.stopBorrowing({ id: b.id }));
                      if (left) {
                        toast(s.stoppedUsing(b.fromName));
                        onChange();
                      }
                    },
                  },
                ]}
              />
            </span>
          }
        />
      ))}
      {act.error && (
        <GroupPanel>
          <ErrorText>{act.error}</ErrorText>
        </GroupPanel>
      )}
    </Group>
    </>
  );
}

/** The start of today, where the viewer is. */
function startOfToday(): number {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  return day.getTime();
}

/**
 * A computer lent to you: what went there today and lately, which
 * collections may, and whether to use it. Only big summaries of collections
 * shared with its owner go, and only what they can already see.
 */
function BorrowDialog({
  borrowed,
  onClose,
  onChange,
  onShare,
}: {
  borrowed: Borrowed;
  onClose: () => void;
  onChange: () => void;
  onShare: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const act = useAction();
  const name = borrowed.fromName;
  const [since] = useState(startOfToday);
  const jobs = useLoad(() => client.borrowedJobs({ id: borrowed.id, sinceMs: since }), [borrowed.id, since]);
  const [inUse, setInUse] = useState(borrowed.inUse);
  const collections = jobs.data?.collections ?? [];
  return (
    <Dialog
      title={s.borrowedTitle(name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          {!inUse && <span className="screen-borrow__off">{s.bigJobsStay}</span>}
          <Button variant="primary" onClick={onClose}>
            {strings.common.done}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.borrowBody(name)}</p>
      <div className="screen-borrow__today">
        <span className="oik-label">{s.usedToday}</span>
        <span>{jobs.data ? s.tasks(jobs.data.since) : "—"}</span>
      </div>
      {jobs.data && jobs.data.recent.length > 0 && (
        <Group>
          {jobs.data.recent.map((job) => (
            <Row
              key={`${job.space}-${job.atMs}`}
              leading={<Tile icon="cpu" tone="lavender" />}
              title={s.jobTitle(job.space)}
              meta={[s.jobFrom(job.space), job.count > 1 ? s.tasks(job.count) : null].filter(Boolean).join(" · ")}
              trailing={<span className="screen-borrow__when">{ago(job.atMs)}</span>}
            />
          ))}
        </Group>
      )}
      {jobs.data && (
        <p className="screen-borrow__which">
          {collections.length > 0 ? (
            s.canWorkOut(collections)
          ) : (
            <>
              {s.nothingSharedWith(name)}{" "}
              <Button variant="text" onClick={onShare}>
                {s.shareOne}
              </Button>
            </>
          )}
        </p>
      )}
      <div className="screen-borrow__use">
        <span>{s.useSwitch(name)}</span>
        <Switch
          label={s.useSwitch(name)}
          checked={inUse}
          disabled={act.busy}
          onChange={async (on) => {
            const listed = await act.run(() => client.useBorrowed({ id: borrowed.id, inUse: on }));
            if (!listed) return;
            setInUse(on);
            toast(on ? s.usingNow(name) : s.notUsing);
            onChange();
          }}
        />
      </div>
      {(act.error || jobs.error) && <ErrorText>{act.error ?? jobs.error}</ErrorText>}
    </Dialog>
  );
}

const AT_ONCE = ["1", "2", "4"];
const EACH_HOUR = ["10", "30", "100"];

/** Whom to lend this computer to, and how much each may use; then the codes to send. */
function LendDialog({
  lending,
  contacts,
  onClose,
  onSaved,
}: {
  lending: Lending;
  contacts: Contact[];
  onClose: () => void;
  onSaved: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const save = useAction();
  const reach = useReachPrompt();
  const [people, setPeople] = useState(() => new Set(lending.people.map((p) => p.did)));
  const [atOnce, setAtOnce] = useState(String(lending.concurrent));
  const [eachHour, setEachHour] = useState(String(lending.perHour));
  const [codes, setCodes] = useState<LendInvite[]>();
  // Values set elsewhere (the command line) are offered beside the usual ones.
  const atOnceChoices = [...new Set([...AT_ONCE, atOnce])].sort((a, b) => Number(a) - Number(b));
  const eachHourChoices = [...new Set([...EACH_HOUR, eachHour])].sort((a, b) => Number(a) - Number(b));

  if (codes) {
    // Handed to their data centers where they could be reached (#37); the
    // others' codes, to send another way: those with too many invites
    // waiting were reached, the rest were not.
    const sent = codes.filter((code) => code.delivered);
    const unsent = codes.filter((code) => !code.delivered);
    const unreached = unsent.filter((code) => !code.full);
    return (
      <Dialog
        title={unsent.length > 0 ? s.lendCodesTitle(unsent.map((c) => c.name)) : s.lendSentTitle(sent.map((c) => c.name))}
        closeLabel={strings.common.close}
        onClose={onClose}
        footer={
          <Button variant="primary" onClick={onClose}>
            {strings.common.done}
          </Button>
        }
      >
        {unsent.length === 0 ? (
          <p className="oik-dialog__text">{s.lendSentBody}</p>
        ) : (
          <>
            {sent.map((code) => (
              <p key={code.did} className="oik-dialog__text">
                {s.lendSentTo(code.name)}
              </p>
            ))}
            {unsent
              .filter((code) => code.full)
              .map((code) => (
                <p key={code.did} className="oik-dialog__text">
                  {s.lendFullTo(code.name)}
                </p>
              ))}
            {unreached.length > 0 && <p className="oik-dialog__text">{s.lendNotReached}</p>}
            {unsent.map((code) => (
              <div key={code.did} className="screen-lend-code">
                {unsent.length > 1 && <h3 className="oik-label">{code.name}</h3>}
                <InsetWell>
                  <CopyField value={code.invite} copyLabel={strings.common.copy} copiedLabel={strings.common.copied} />
                </InsetWell>
              </div>
            ))}
            <p className="screen-help">{s.lendCodesBody}</p>
          </>
        )}
      </Dialog>
    );
  }

  return (
    <>
    {reach.prompt}
    <Dialog
      title={s.lendTitle}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={save.busy || contacts.length === 0}
            onClick={async () => {
              // Asked when someone new is lent to, or lending starts again:
              // they reach this computer from outside only if allowed.
              const added = [...people].filter((d) => !(lending.on && lending.people.some((p) => p.did === d)));
              const what: ReachFor = {
                kind: "lend",
                names: added.map((d) => contacts.find((c) => c.did === d)?.name ?? strings.common.unknown),
              };
              const choice = added.length > 0 ? await reach.ask(what) : undefined;
              if (choice === null) return;
              const saved = await save.run(() =>
                client.setLending({
                  on: people.size > 0,
                  people: [...people],
                  concurrent: Number(atOnce),
                  perHour: Number(eachHour),
                  reach: choice,
                }),
              );
              if (!saved) return;
              onSaved();
              if (choice) void toastReach(client, toast, what, choice);
              if (saved.invites.length > 0) {
                setCodes(saved.invites);
              } else {
                if (!choice) toast(s.lendSaved);
                onClose();
              }
            }}
          >
            {strings.common.save}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.lendBody}</p>
      <fieldset className="screen-lend-field">
        <legend className="oik-field__label">{s.lendTo}</legend>
        {contacts.length === 0 ? (
          <p className="screen-help">
            {s.lendNeedsContact}{" "}
            <Button
              variant="text"
              onClick={() => {
                onClose();
                navigate("/sharing?add=1");
              }}
            >
              {s.addContact}
            </Button>
          </p>
        ) : (
          <ul className="screen-lend-people">
            {contacts.map((contact) => (
              <li key={contact.did}>
                <Checkbox
                  label={
                    <span className="screen-cell-person">
                      <Avatar name={contact.name} small />
                      {contact.name}
                    </span>
                  }
                  checked={people.has(contact.did)}
                  onChange={(on) => {
                    const next = new Set(people);
                    if (on) next.add(contact.did);
                    else next.delete(contact.did);
                    setPeople(next);
                  }}
                />
              </li>
            ))}
          </ul>
        )}
      </fieldset>
      <div className="screen-lend-field">
        <span className="oik-field__label">{s.lendAtOnce}</span>
        <Segmented
          label={s.lendAtOnce}
          value={atOnce}
          onChange={setAtOnce}
          options={atOnceChoices.map((v) => ({ value: v, label: s.tasks(Number(v)) }))}
        />
      </div>
      <div className="screen-lend-field">
        <span className="oik-field__label">{s.lendEachHour}</span>
        <Segmented
          label={s.lendEachHour}
          value={eachHour}
          onChange={setEachHour}
          options={eachHourChoices.map((v) => ({ value: v, label: s.perHour(Number(v)) }))}
        />
      </div>
      <p className="screen-help">{s.lendHint(Math.round(lending.taskMs / 1000))}</p>
      {save.error && <ErrorText>{save.error}</ErrorText>}
    </Dialog>
    </>
  );
}

/** Members of a group share on a page of the panel. */
const MEMBERS_PAGE = 20;
/** Where Stop still has something to stop. */
const STOPPABLE = new Set(["sending", "waiting", "accepted"]);

/**
 * A share with a group: one row, its members' states counted; opened, each
 * member with Stop (theirs alone) or Share Again (a share of their own),
 * searchable and 20 at a time.
 */
function GroupShareRows({
  share,
  onShareAgain,
  onChange,
}: {
  share: GroupShare;
  onShareAgain: (did: string) => void;
  onChange: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const stop = useAction();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [offset, setOffset] = useState(0);
  const on = share.status === "active";
  const members = share.members;
  const accepted = members.filter((m) => m.state === "accepted").length;
  const states = [...new Set(members.map((m) => m.state))];
  const words = query.trim().toLowerCase();
  const matching = words ? members.filter((m) => (m.name ?? "").toLowerCase().includes(words)) : members;
  const page = matching.slice(offset, offset + MEMBERS_PAGE);
  const panelId = `group-share-${share.id}`;
  return (
    <>
      <tr className={on ? undefined : "screen-row-ended"}>
        <td className="screen-cell-mono" translate="no">
          {share.space}
        </td>
        <td>
          <button
            type="button"
            className="screen-cell-person screen-group-toggle"
            aria-expanded={open}
            aria-controls={panelId}
            onClick={() => setOpen(!open)}
          >
            <GroupAvatar names={members.map((m) => m.name ?? "?")} />
            {s.groupWith(share.groupName, members.length)}
            <Icon name="chevron" />
          </button>
          {on && <span className="screen-cell-sub">{s.acceptedOf(accepted, members.length)}</span>}
        </td>
        <td>
          {on ? (
            <Status kind={share.access === "copy" ? "run" : "ok"}>
              {share.access === "copy" ? s.accessCopyShort : s.accessViewShort}
            </Status>
          ) : (
            <Status kind="off">{share.status === "expired" ? s.expired : s.endedShort}</Status>
          )}
        </td>
        <td className="screen-cell-mono">{dateFromSeconds(share.expiresAt)}</td>
        <td className="screen-cell-action">
          {on && (
            <Button
              variant="quiet"
              disabled={stop.busy}
              aria-label={`${s.stop}: ${share.space}, ${share.groupName}`}
              onClick={async () => {
                const done = await stop.run(() => client.stopGroupShare({ id: share.id }));
                if (done) {
                  toast(strings.toast.stopped(share.space, share.groupName));
                  onChange();
                }
              }}
            >
              {s.stopShort}
            </Button>
          )}
        </td>
      </tr>
      {open && (
        <tr className="screen-group-members-row">
          <td colSpan={5} id={panelId}>
            <div className="screen-group-members">
              <p className="screen-group-members__counts">
                {states
                  .map((state) => `${s.memberState[state]} ${members.filter((m) => m.state === state).length}`)
                  .join(" · ")}
              </p>
              {members.length > MEMBERS_PAGE && (
                <TextField
                  label={s.searchPeople}
                  name="members-search"
                  value={query}
                  onChange={(value) => {
                    setQuery(value);
                    setOffset(0);
                  }}
                />
              )}
              <ul className="screen-group-members__list">
                {matching.length === 0 && <li className="screen-muted">{s.nobodyMatches}</li>}
                {page.map((m) => {
                  const name = m.name ?? strings.common.unknown;
                  return (
                    <li key={m.share} className="screen-group-members__item">
                      <span className="screen-cell-person">
                        <Avatar name={name} small />
                        {name}
                      </span>
                      <span className="screen-muted">{s.memberState[m.state]}</span>
                      {on && STOPPABLE.has(m.state) && m.state !== "sending" && (
                        <Button
                          variant="quiet"
                          disabled={stop.busy}
                          aria-label={`${s.stop}: ${share.space}, ${name}`}
                          onClick={async () => {
                            const done = await stop.run(() => client.revokeShare({ id: m.share }));
                            if (done) {
                              toast(strings.toast.stopped(share.space, name));
                              onChange();
                            }
                          }}
                        >
                          {s.stopShort}
                        </Button>
                      )}
                      {!STOPPABLE.has(m.state) && m.name && (
                        <Button
                          variant="quiet"
                          aria-label={s.shareAgainWith(name, share.space)}
                          onClick={() => onShareAgain(m.did)}
                        >
                          {s.shareAgain}
                        </Button>
                      )}
                    </li>
                  );
                })}
              </ul>
              {matching.length > MEMBERS_PAGE && (
                <div className="screen-pager">
                  <span className="screen-muted">
                    {s.invitesRange(offset + 1, Math.min(offset + MEMBERS_PAGE, matching.length), matching.length)}
                  </span>
                  <span>
                    <Button
                      variant="quiet"
                      disabled={offset === 0}
                      onClick={() => setOffset(Math.max(0, offset - MEMBERS_PAGE))}
                    >
                      {strings.collections.previous}
                    </Button>
                    <Button
                      variant="quiet"
                      disabled={offset + MEMBERS_PAGE >= matching.length}
                      onClick={() => setOffset(offset + MEMBERS_PAGE)}
                    >
                      {strings.collections.next}
                    </Button>
                  </span>
                </div>
              )}
              {stop.error && <ErrorText>{stop.error}</ErrorText>}
            </div>
          </td>
        </tr>
      )}
    </>
  );
}
