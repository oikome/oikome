// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Pinning a collection, or a folder or file in it, to Home from its own
// menu: whether it is pinned, the menu item that pins it or takes it off,
// and a line that goes to its card.

import { useState } from "react";
import { useToast } from "@oikome/ui";
import type { MenuItem } from "@oikome/ui";
import { OikomeError } from "@oikome/client";
import type { HomeCard, NodeInfo } from "@oikome/client";
import { asSentence, errorMessage, useCapabilities, useClient, useLoad } from "./data";
import { navigate } from "./router";
import { strings } from "./strings";

const s = strings.home;

/** Whether `card` is the pin of `space` itself, or of `path` in it. */
export function isPinOf(card: HomeCard, space: string, path?: string): boolean {
  return card.pin?.space === space && (card.pin.path ?? "") === (path ?? "");
}

/** Home, with one of its cards found and shown. */
export function homeCardPath(id: string): string {
  return `/?${new URLSearchParams({ card: id }).toString()}`;
}

export interface Pins {
  /** Whether Home's cards have been read: until then no item is offered. */
  ready: boolean;
  /** The card pinned from `space`, or from `path` in it. */
  cardOf: (space: string, path?: string) => HomeCard | undefined;
  /** Whether Home has a card pinned from `space` or anything in it. */
  anyIn: (space: string) => boolean;
  /** Pin to Home, or Unpin from Home; a folder's says which folder. */
  item: (space: string, path?: string, name?: string) => MenuItem | undefined;
}

/** Home's pins, as the owner pins and unpins them on this page. */
export function usePins(): Pins {
  const client = useClient();
  const capabilities = useCapabilities();
  const toast = useToast();
  const info = useLoad(() => client.nodeInfo(), []);
  const [kept, setKept] = useState<HomeCard[]>();
  const [busy, setBusy] = useState(false);
  const cards = kept ?? info.data?.homeCards ?? [];
  const cardOf = (space: string, path?: string) => cards.find((card) => isPinOf(card, space, path));
  const run = async (change: () => Promise<NodeInfo>, done: (next: NodeInfo) => void) => {
    if (busy) return;
    setBusy(true);
    try {
      const next = await change();
      setKept(next.homeCards ?? []);
      done(next);
    } catch (error) {
      const full = error instanceof OikomeError && error.reason === "home_full";
      toast(full ? s.pinHomeFull(error.params.max ?? "32") : errorMessage(error, asSentence), { icon: "info" });
    } finally {
      setBusy(false);
    }
  };
  const pin = (space: string, path?: string) =>
    run(
      () => client.pinToHome({ space, path }),
      (next) => {
        const card = (next.homeCards ?? []).find((candidate) => isPinOf(candidate, space, path));
        toast(s.pinned, card ? { action: { label: s.view, onClick: () => navigate(homeCardPath(card.id)) } } : undefined);
      },
    );
  const unpin = (space: string, path?: string) =>
    run(
      () => client.unpinFromHome({ space, path }),
      () => toast(s.unpinned),
    );
  const item = (space: string, path?: string, name?: string): MenuItem | undefined => {
    if (capabilities.readOnly || !info.data) return undefined;
    return cardOf(space, path)
      ? { label: name ? s.unpinNamedFromHome(name) : s.unpinFromHome, onSelect: () => void unpin(space, path) }
      : { label: name ? s.pinNamedToHome(name) : s.pinToHome, onSelect: () => void pin(space, path) };
  };
  return {
    ready: info.data !== undefined,
    cardOf,
    anyIn: (space) => cards.some((card) => card.pin?.space === space),
    item,
  };
}
