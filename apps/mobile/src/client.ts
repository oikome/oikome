// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { HttpClient, OikomeError } from "@oikome/client";
import type { ErrorCode } from "@oikome/client";
import { tauri } from "./tauri";

interface NativeReply {
  contentType: string;
  truncated: boolean;
  body: number[];
}

interface NativeFailure {
  code?: ErrorCode;
  message?: string;
  reason?: string;
  params?: Record<string, string>;
}

function statusOf(code?: ErrorCode): number {
  switch (code) {
    case "invalid": return 400;
    case "unauthenticated": return 401;
    case "permission_denied": return 403;
    case "not_found": return 404;
    case "conflict": return 409;
    default: return 0;
  }
}

async function mobileFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const path = String(input);
  const operation = path.split("/api/")[1];
  if (!operation) throw new OikomeError("invalid", `unsupported URL: ${path}`, 400);
  const body = init?.body ? JSON.parse(String(init.body)) : {};
  try {
    const reply = await tauri().invoke<NativeReply>("device_call", { operation, body });
    return new Response(Uint8Array.from(reply.body), {
      status: 200,
      headers: {
        "content-type": reply.contentType,
        "oikome-truncated": String(reply.truncated),
      },
    });
  } catch (error) {
    const failure = error as NativeFailure;
    throw new OikomeError(
      failure.code ?? "network",
      failure.message ?? String(error),
      statusOf(failure.code),
      failure.reason,
      failure.params ?? {},
    );
  }
}

export const mobileClient = new HttpClient({
  baseUrl: "oikome-file://node",
  fetch: mobileFetch as typeof fetch,
});
