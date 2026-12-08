// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Invites contacts deliver (#37): how many wait, for the sidebar's Sharing,
// looked at while the page is seen; one that arrives shows a passing toast
// with a way to it, and never asks for an answer. The desktop app's shell
// tells of them with the system's notification while its window is away.

import { useEffect, useRef, useState } from "react";
import type { Invite } from "@oikome/client";
import { useToast } from "@oikome/ui";
import { useClient } from "./data";
import { navigate } from "./router";
import { strings } from "./strings";

const s = strings.sharing;

/** How often the page looks for invites while it is seen. */
const EVERY_MS = 30_000;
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
  const known = useRef<Set<string> | undefined>(undefined);
  useEffect(() => {
    if (!enabled) return;
    let stopped = false;
    // Quiet: the first look, and after this page changed them itself.
    const look = async (quiet: boolean) => {
      if (document.visibilityState !== "visible") return;
      let invites: Invite[];
      try {
        invites = await client.listInvites();
      } catch {
        return;
      }
      if (stopped) return;
      const waiting = invites.filter((invite) => !invite.ended);
      setCount(waiting.length || undefined);
      const before = known.current;
      known.current = new Set(invites.map((invite) => invite.id));
      if (quiet || !before) return;
      const arrived = waiting.filter((invite) => !before.has(invite.id));
      if (arrived.length === 0) return;
      window.dispatchEvent(new Event(INVITES_ARRIVED));
      toast(arrived.length === 1 ? line(arrived[0]!) : s.newInvites(arrived.length), {
        icon: "person-plus",
        action: { label: s.viewInvites, onClick: () => navigate("/sharing") },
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
