// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Invites here (#37): those contacts' data centers delivered, and those
// added as a code. Sharing shows the newest as a card with the rest stacked
// behind it, so the page stays as long however many wait; See All in the
// head above them opens their own page, a list 20 to a page, where ended
// ones are removed one by one or all at once. Up to 999 are kept.

import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Banner, Button, EmptyState, ErrorText, Icon, Tile, useToast } from "@oikome/ui";
import type { Invite, InvitePage } from "@oikome/client";
import type { Describe } from "../data";
import { asSentence, errorMessage, useAction, useClient } from "../data";
import { dateFromSeconds } from "../format";
import { INVITES_ARRIVED, INVITES_PATH, invitesHandled } from "../invites";
import { ScreenHeader } from "../parts";
import { Link, navigate } from "../router";
import { strings } from "../strings";

const s = strings.sharing;

/** How many the list shows on a page. */
const PAGE = 20;
/** At most this many edges show behind the front card. */
const EDGES = 2;

/**
 * An invite here: who sent it and what for; accept or decline, or remove one
 * that ended. A card on Sharing; a row on the list of them all.
 */
export function InviteNotice({ invite, onDone, row = false }: { invite: Invite; onDone: () => void; row?: boolean }) {
  const client = useClient();
  const toast = useToast();
  const act = useAction();
  const titleId = useId();
  const from = invite.fromName;
  const computer = invite.kind === "compute";
  const meta = invite.ended
    ? s.inviteEndedBody
    : (computer
        ? [
            invite.concurrent != null ? s.tasksAtOnce(invite.concurrent) : null,
            invite.perHour != null ? s.perHour(invite.perHour) : null,
            s.inviteUntil(dateFromSeconds(invite.expiresAt)),
          ]
        : [
            strings.collections.viewLive,
            s.inviteUntil(dateFromSeconds(invite.expiresAt)),
            invite.renews ? s.inviteRenews(invite.name) : invite.name !== invite.space ? s.inviteAs(invite.name) : null,
          ]
      )
        .filter(Boolean)
        .join(" · ");
  const what = computer ? s.borrowedTitle(from) : invite.space;
  // Words for a failed accept: the node's own when they are about the
  // invite, else what to check.
  const describe: Describe = (e) =>
    e.code === "not_found"
      ? s.inviteGone
      : e.code === "invalid" && /invite/.test(e.message)
        ? asSentence(e)
        : s.acceptFailed(from);
  const body = (
    <>
      <Tile icon={computer ? "cpu" : "person-plus"} tone="lavender" />
      <div className="screen-callout__text">
        <h2 id={titleId} className="screen-callout__title">
          {invite.ended
            ? computer
              ? s.lendEnded(from)
              : s.inviteEnded(from, invite.space)
            : computer
              ? s.lendsYou(from)
              : s.invitedYou(from, invite.space)}
        </h2>
        <p className="screen-callout__meta">{meta}</p>
        {act.error && <ErrorText>{act.error}</ErrorText>}
      </div>
      <Button
        variant="quiet"
        disabled={act.busy}
        aria-label={invite.ended ? s.removeFor(what) : s.declineFor(what)}
        onClick={async () => {
          const left = await act.run(() => client.declineInvite({ id: invite.id }));
          if (left) {
            if (!invite.ended) toast(s.declined(from));
            onDone();
          }
        }}
      >
        {invite.ended ? s.dismiss : s.decline}
      </Button>
      {!invite.ended && (
        <Button
          disabled={act.busy}
          aria-label={s.acceptFor(what)}
          onClick={async () => {
            const added = await act.run(() => client.acceptInvite({ id: invite.id }), describe);
            if (added) {
              toast(added.kind === "compute" ? s.acceptedCompute(added.name) : s.accepted(added.name));
              onDone();
            }
          }}
        >
          {s.accept}
        </Button>
      )}
    </>
  );
  return row ? (
    <li className="screen-callout screen-invite-row" aria-labelledby={titleId}>
      {body}
    </li>
  ) : (
    <section className="oik-card screen-callout screen-callout--quiet" aria-labelledby={titleId}>
      {body}
    </section>
  );
}

/** That no more invites can arrive until some are handled, as storage that
 * is full says so: a banner above them. */
function FullNotice({ page }: { page: InvitePage }) {
  return page.waiting + page.ended >= page.max ? (
    <div className="screen-invites__full">
      <Banner title={s.invitesFullTitle} body={s.invitesFull(page.max)} />
    </div>
  ) : null;
}

/**
 * The invites on Sharing: a head with how many and See All, as sections that
 * lead to a list of their own have it; the newest as a card, which can be
 * answered there, and the edges of the rest stacked behind it.
 */
export function InviteStack({ page, onDone }: { page: InvitePage; onDone: () => void }) {
  const [front] = page.invites;
  if (!front) return null;
  const total = page.waiting + page.ended;
  const edges = Math.min(total - 1, EDGES);
  const headId = useId();
  return (
    <div className="screen-invites" role="region" aria-labelledby={headId}>
      <header className="screen-invites__head">
        <h2 id={headId} className="oik-group__title">
          {s.invitesLabel}
        </h2>
        <span className="screen-group-count">{total}</span>
        {total > 1 && (
          <Link to={INVITES_PATH} className="screen-invites__all" label={s.seeAllLabel(total)}>
            {s.seeAll}
            <Icon name="chevron" />
          </Link>
        )}
      </header>
      <FullNotice page={page} />
      <div className="screen-invite-stack" data-edges={edges}>
        <InviteNotice key={front.id} invite={front} onDone={onDone} />
        {/* Only the edges show: the head names how many. */}
        {Array.from({ length: edges }, (_, i) => (
          <div
            key={i}
            className="screen-invite-stack__edge"
            data-edge={i + 1}
            aria-hidden="true"
            onClick={() => navigate(INVITES_PATH)}
          />
        ))}
      </div>
    </div>
  );
}

/** Every invite here, 20 to a page: open ones first, then ended ones. */
export function Invites() {
  const client = useClient();
  const toast = useToast();
  const clear = useAction();
  const [page, setPage] = useState<InvitePage>();
  const [offset, setOffset] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  // The page shown, for reloading it when invites arrive or are handled.
  const at = useRef(0);
  const request = useRef(0);

  // The page from `from`; past the end, once the last ones there were
  // handled, the last page there is.
  const load = useCallback(
    async (from: number) => {
      setBusy(true);
      setError(undefined);
      const ticket = ++request.current;
      try {
        let next = await client.listInvites({ offset: from, limit: PAGE });
        const all = next.waiting + next.ended;
        if (next.invites.length === 0 && from > 0) {
          from = all > 0 ? Math.floor((all - 1) / PAGE) * PAGE : 0;
          if (all > 0) next = await client.listInvites({ offset: from, limit: PAGE });
        }
        if (ticket !== request.current) return;
        at.current = from;
        setOffset(from);
        setPage(next);
      } catch (e) {
        if (ticket === request.current) setError(errorMessage(e));
      } finally {
        if (ticket === request.current) setBusy(false);
      }
    },
    [client],
  );

  useEffect(() => {
    void load(0);
    const arrived = () => void load(at.current);
    window.addEventListener(INVITES_ARRIVED, arrived);
    return () => {
      request.current += 1;
      window.removeEventListener(INVITES_ARRIVED, arrived);
    };
  }, [load]);

  const total = page ? page.waiting + page.ended : 0;
  const items = page?.invites ?? [];
  // Another page starts at the top, as another screen does.
  const go = async (from: number) => {
    await load(from);
    window.scrollTo(0, 0);
  };

  const handled = () => {
    // The sidebar's count follows at once.
    invitesHandled();
    void load(at.current);
  };

  return (
    <div className="screen-column">
      <ScreenHeader title={s.invitesLabel} lede={page && total > 0 ? s.invitesLede(page.waiting, page.ended) : undefined}>
        {page && page.ended > 0 && (
          <Button
            disabled={clear.busy}
            onClick={async () => {
              const ended = page.ended;
              if (await clear.run(() => client.clearEndedInvites())) {
                toast(s.clearedEnded(ended));
                handled();
              }
            }}
          >
            {s.clearEnded}
          </Button>
        )}
      </ScreenHeader>
      {clear.error && <ErrorText>{clear.error}</ErrorText>}
      {page && <FullNotice page={page} />}
      {page && total === 0 ? (
        <EmptyState
          icon="person-plus"
          title={s.noInvites}
          action={
            <Link to="/sharing" className="oik-link">
              {strings.nav.sharing}
            </Link>
          }
        />
      ) : (
        items.length > 0 && (
          <ul className="screen-invite-list" aria-label={s.invitesLabel}>
            {items.map((invite) => (
              <InviteNotice key={invite.id} invite={invite} onDone={handled} row />
            ))}
          </ul>
        )
      )}
      {error && (
        <>
          <ErrorText>{error}</ErrorText>
          <Button disabled={busy} onClick={() => void load(offset)}>
            {strings.common.retry}
          </Button>
        </>
      )}
      {/* Pages only when there is more than one, as a collection's rows have them. */}
      {total > PAGE && items.length > 0 && (
        <div className="screen-pager">
          <span className="screen-muted">{s.invitesRange(offset + 1, offset + items.length, total)}</span>
          <span>
            <Button variant="quiet" disabled={busy || offset === 0} onClick={() => void go(Math.max(0, offset - PAGE))}>
              {strings.collections.previous}
            </Button>
            <Button variant="quiet" disabled={busy || offset + items.length >= total} onClick={() => void go(offset + PAGE)}>
              {strings.collections.next}
            </Button>
          </span>
        </div>
      )}
    </div>
  );
}
