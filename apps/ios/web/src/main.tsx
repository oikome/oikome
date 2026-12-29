// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

// One of Home's cards, drawn as the web app draws it: `?card=<id>`, with `&full=1` on its own page. Calls go to the
// data center through the app (`oikome` message handler); taps on links inside the card open the app's own screens.

import { StrictMode, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { HttpClient, OikomeError } from "@oikome/client";
import type { ErrorCode, HomeCard, Plugin, SpaceSummary } from "@oikome/client";
import {
  CapabilitiesProvider,
  ClientProvider,
  HomeChartCard,
  LatestCard,
  PluginCard,
  TotalsCard,
  loadPreview,
  savedTheme,
  startLanguage,
} from "@oikome/screens";
import "@oikome/ui/tokens.css";
import "@oikome/ui/ui.css";
import "@oikome/screens/screens.css";
import "./card.css";

interface Reply {
  ok: boolean;
  body?: string;
  contentType?: string;
  truncated?: boolean;
  failure?: { code?: ErrorCode; message?: string; reason?: string; params?: Record<string, string> };
}

interface Bridge {
  postMessage(message: object): Promise<Reply>;
}

const bridge = (window as unknown as { webkit: { messageHandlers: { oikome: Bridge } } }).webkit.messageHandlers.oikome;

const STATUS: Partial<Record<ErrorCode | "network", number>> = {
  invalid: 400,
  unauthenticated: 401,
  permission_denied: 403,
  not_found: 404,
  conflict: 409,
};

/** `fetch` for HttpClient: `/api/<operation>` becomes a call through the app. */
async function appFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const path = String(input);
  const operation = path.split("/api/")[1];
  if (!operation) throw new OikomeError("invalid", `unsupported URL: ${path}`, 400);
  const body: unknown = init?.body ? JSON.parse(String(init.body)) : {};
  const reply = await bridge.postMessage({ operation, body });
  if (!reply.ok) {
    const failure = reply.failure ?? {};
    const code = failure.code ?? "network";
    throw new OikomeError(code, failure.message ?? "", STATUS[code] ?? 0, failure.reason, failure.params ?? {});
  }
  const bytes = Uint8Array.from(atob(reply.body ?? ""), (c) => c.charCodeAt(0));
  return new Response(bytes, {
    status: 200,
    headers: { "content-type": reply.contentType ?? "application/json", "oikome-truncated": String(reply.truncated ?? false) },
  });
}

const client = new HttpClient({ baseUrl: "oikome-file://node", fetch: appFetch as typeof fetch });

// Links inside a card open the app's screens, not a page in here.
document.addEventListener(
  "click",
  (event) => {
    const link = (event.target as Element | null)?.closest("a[href]");
    if (!link) return;
    event.preventDefault();
    event.stopPropagation();
    void bridge.postMessage({ open: link.getAttribute("href") });
  },
  true,
);

function Card({ id }: { id: string }): ReactNode {
  const [found, setFound] = useState<ReactNode>();
  useEffect(() => {
    let live = true;
    void (async () => {
      const shown = await draw(id);
      if (live) setFound(shown);
    })();
    return () => {
      live = false;
    };
  }, [id]);
  return found === undefined ? <div className="oik-skel" /> : found;
}

async function draw(id: string): Promise<ReactNode> {
  if (id.startsWith("chart:")) {
    const info = await client.nodeInfo();
    const card = (info.homeCards ?? []).find((c: HomeCard) => c.id === id);
    if (!card?.chart) return null;
    const chart = card.chart;
    const analysis = await client.fileAnalysis({ space: chart.space }).then(
      (data) => ({ data }),
      (error: unknown) => ({ error }),
    );
    return <HomeChartCard card={{ ...card, chart }} analysis={analysis} revision={0} onRetry={() => location.reload()} />;
  }
  if (id.startsWith("plugin:")) {
    const [, plugin, card = "card"] = id.split(":");
    const found = (await client.listPlugins()).find((p: Plugin) => p.id === plugin);
    const capability = found?.capabilities.cards.find((c) => c.id === card);
    return found && capability ? <PluginCard plugin={found} card={capability} /> : null;
  }
  const name = id.slice(id.indexOf(":") + 1);
  const space = (await client.listSpaces()).find((s: SpaceSummary) => s.name === name);
  if (!space) return null;
  if (id.startsWith("totals:")) return <TotalsCard space={space} />;
  if (id.startsWith("latest:")) return <LatestCard space={space} preview={await loadPreview(client, space)} />;
  return null;
}

const query = new URLSearchParams(location.search);
document.documentElement.dataset.theme = savedTheme();
document.documentElement.dataset.client = "phone";
document.documentElement.dataset.card = query.get("full") ? "full" : "tile";

const root = document.getElementById("root");
if (root) {
  void startLanguage().then(() =>
    createRoot(root).render(
      <StrictMode>
        <ClientProvider client={client}>
          <CapabilitiesProvider
            value={{
              readOnly: true,
              platform: "ios",
              pluginUrl: (id, entry) => `oikome-plugin://localhost/plugins/${encodeURIComponent(id)}/${entry}`,
            }}
          >
            <Card id={query.get("card") ?? ""} />
          </CapabilitiesProvider>
        </ClientProvider>
      </StrictMode>,
    ),
  );
}
