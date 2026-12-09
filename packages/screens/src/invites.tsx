// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Invites contacts deliver (#37): how many wait, for the sidebar's Sharing,
// looked at while the page is seen; one that arrives shows a passing toast
// with a way to it, and never asks for an answer. The desktop app's shell
// tells of them with the system's notification while its window is away.
// A look asks for the newest few only: up to 999 can wait.

import { useEffect, useRef, useState } from "react";
import type { Invite, InvitePage } from "@oikome/client";
import { useToast } from "@oikome/ui";
import { useClient } from "./data";
import { navigate } from "./router";
import { strings } from "./strings";

const s = strings.sharing;

/** How often the page looks for invites while it is seen. */
const EVERY_MS = 30_000;
/** How many a look asks for: open ones come first, newest first. */
const LOOK = 20;
/** Where all the invites are listed. */
export const INVITES_PATH = "/sharing/invites";
/** Sent by the shell when invites arrived, so a list of them reloads. */
export const INVITES_ARRIVED = "oikome:invites-arrived";
/** Sent by a page that added, accepted or declined one, so the count follows at once. */
export const INVITES_HANDLED = "oikome:invites-handled";

/** What a toast says of one invite. */
function line(invite: Invite): string {
  return invite.kind === "compute" ? s.lendsYou(invite.fromName) : s.invitedYou(invite.fromName, invite.space);
}

/** The invites waiting here (none: undefined), kept current while the page is seen. Off on a phone. */
export function useWaitingInvites(enabled: boolean): number | undefined {
  const client = useClient();
  const toast = useToast();
  const [count, setCount] = useState<number>();
  // When the newest invite seen arrived; none before the first look.
  const known = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (!enabled) return;
    let stopped = false;
    // Quiet: the first look, and after this page changed them itself.
    const look = async (quiet: boolean) => {
      if (document.visibilityState !== "visible") return;
      let page: InvitePage;
      try {
        page = await client.listInvites({ limit: LOOK });
      } catch {
        return;
      }
      if (stopped) return;
      setCount(page.waiting || undefined);
      const open = page.invites.filter((invite) => !invite.ended);
      const before = known.current;
      // By when they arrived: an older one moving into the first few, once
      // a newer one was handled, is not new.
      known.current = Math.max(before ?? 0, ...open.map((invite) => invite.receivedAtMs));
      if (quiet || before === undefined) return;
      const arrived = open.filter((invite) => invite.receivedAtMs > before);
      if (arrived.length === 0) return;
      window.dispatchEvent(new Event(INVITES_ARRIVED));
      // One alone is on Sharing; with others, the list of them all.
      const to = page.waiting + page.ended > 1 ? INVITES_PATH : "/sharing";
      toast(arrived.length === 1 ? line(arrived[0]!) : s.newInvites(arrived.length), {
        icon: "person-plus",
        action: { label: s.viewInvites, onClick: () => navigate(to) },
      });
    };
    void look(true);
    const timer = window.setInterval(() => void look(false), EVERY_MS);
    const onSeen = () => void look(false);
    const onHandled = () => void look(true);
    document.addEventListener("visibilitychange", onSeen);
    window.addEventListener(INVITES_HANDLED, onHandled);
    return () => {
      stopped = true;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onSeen);
      window.removeEventListener(INVITES_HANDLED, onHandled);
    };
  }, [client, toast, enabled]);
  return count;
}

/** Tell the shell that invites were added, accepted or declined here. */
export function invitesHandled() {
  window.dispatchEvent(new Event(INVITES_HANDLED));
}
