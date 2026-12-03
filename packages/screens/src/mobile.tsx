// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The phone-only shell: pairing, connection truth and this device.

import { createContext, useCallback, useContext, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { Button, Card, ConfirmDialog, ErrorText, Status } from "@oikome/ui";
import type { NodeInfo } from "@oikome/client";
import { strings } from "./strings";

export interface PhoneStatus {
  paired: boolean;
  debug: boolean;
  homeName: string;
  deviceName: string;
  appVersion: string;
  homeVersion: string;
  state: "home" | "away" | "offline" | "removed" | "incompatible" | "unpaired";
  reason: string;
}

/** Native capabilities of the phone shell, never available to plugin iframes. */
export interface PhonePlatform {
  status(): Promise<PhoneStatus>;
  inspect(qr: string): Promise<string>;
  pair(qr: string): Promise<void>;
  scan(): Promise<string>;
  disconnect(): Promise<void>;
  /** Forget the data center on this phone only, when it cannot be reached. */
  forget(): Promise<void>;
  debug?: boolean;
}

interface PhoneState {
  platform: PhonePlatform;
  status?: PhoneStatus;
  refresh: () => Promise<void>;
}

const PhoneContext = createContext<PhoneState | null>(null);
const s = strings.mobile;

export function usePhone(): PhoneState {
  const state = useContext(PhoneContext);
  if (!state) throw new Error("usePhone needs the phone shell");
  return state;
}

function failureReason(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function errorText(reason: string): string {
  const known = s.errors as Record<string, string>;
  return known[reason] ?? `${s.errors.unknown} (${reason})`;
}

/** Gate the whole app on the native session: no stale Home after removal. */
export function PhoneGate({ platform, children }: { platform: PhonePlatform; children: ReactNode }) {
  const [status, setStatus] = useState<PhoneStatus>();
  const refresh = useCallback(async () => {
    setStatus(await platform.status());
  }, [platform]);
  useEffect(() => {
    void refresh();
    const timer = window.setInterval(refresh, 5000);
    const visible = () => void refresh();
    document.addEventListener("visibilitychange", visible);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [refresh]);
  const value = { platform, status, refresh };
  return (
    <PhoneContext.Provider value={value}>
      {status === undefined ? null : !status.paired || status.state === "removed" || status.state === "incompatible" ? (
        <PhoneWelcome />
      ) : (
        children
      )}
    </PhoneContext.Provider>
  );
}

function PhoneWelcome() {
  const { platform, status, refresh } = usePhone();
  const [qr, setQr] = useState("");
  const [home, setHome] = useState("");
  const [busy, setBusy] = useState(false);
  // The native status already explains itself above; this is only for what
  // the owner does here.
  const [error, setError] = useState("");
  const inspect = async (text: string) => {
    setBusy(true);
    setError("");
    try {
      setHome(await platform.inspect(text));
      setQr(text);
    } catch (error) {
      setError(failureReason(error));
    } finally {
      setBusy(false);
    }
  };
  const scan = async () => inspect(await platform.scan());
  const connect = async () => {
    setBusy(true);
    setError("");
    try {
      await platform.pair(qr);
      await refresh();
    } catch (error) {
      setError(failureReason(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <main className="screen-onboarding screen-phone-welcome">
      <Card className="screen-onboarding__card">
        <h1>{s.welcomeTitle}</h1>
        <p>{s.welcomeBody}</p>
        <p>{s.sameWifi}</p>
        {status?.reason && <ErrorText>{errorText(status.reason)}</ErrorText>}
        {error && error !== status?.reason && <ErrorText>{errorText(error)}</ErrorText>}
        {!home ? (
          <>
            <Button variant="primary" disabled={busy} onClick={() => void scan().catch((error) => setError(failureReason(error)))}>
              {s.scan}
            </Button>
            {(platform.debug || status?.debug) && (
              <label className="screen-phone-debug">
                <span>{s.debugLabel}</span>
                <textarea
                  value={qr}
                  onChange={(event) => setQr(event.target.value)}
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                  rows={5}
                />
                <Button disabled={busy || !qr.trim()} onClick={() => void inspect(qr)}>
                  {s.debugRead}
                </Button>
              </label>
            )}
          </>
        ) : (
          <>
            <p>{s.connectConfirm(home)}</p>
            <Button variant="primary" disabled={busy} onClick={() => void connect()}>
              {s.connect}
            </Button>
            <Button onClick={() => { setHome(""); setQr(""); }}>{s.scanAgain}</Button>
          </>
        )}
      </Card>
    </main>
  );
}

/**
 * The data center did not answer the first read: say why, try again, or
 * forget it here when it is gone for good (a new computer, a removed data
 * center), so the phone is never stuck on an error.
 */
export function PhoneUnreachable({ error, onRetry }: { error: string; onRetry: () => void }) {
  const { platform, status, refresh } = usePhone();
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const retry = async () => {
    await refresh();
    onRetry();
  };
  const forget = async () => {
    setBusy(true);
    try {
      await platform.forget();
      await refresh();
    } catch (error) {
      setFailed(failureReason(error));
      setBusy(false);
      setConfirming(false);
    }
  };
  return (
    <main className="screen-onboarding screen-phone-welcome">
      <Card className="screen-onboarding__card">
        <h1>{s.states.offline}</h1>
        <ErrorText>{status?.reason ? errorText(status.reason) : error}</ErrorText>
        <p>{s.offlineNext}</p>
        {failed && <ErrorText>{errorText(failed)}</ErrorText>}
        <Button variant="primary" disabled={busy} onClick={() => void retry()}>{strings.common.retry}</Button>
        <Button disabled={busy} onClick={() => setConfirming(true)}>{s.disconnect}</Button>
      </Card>
      {confirming && (
        <ConfirmDialog
          title={s.disconnectTitle}
          body={s.forgetBody}
          confirmLabel={s.disconnect}
          cancelLabel={strings.common.cancel}
          onCancel={() => setConfirming(false)}
          onConfirm={() => void forget()}
        />
      )}
    </main>
  );
}

/** A quiet connection line, shown only when action or an explanation is needed. */
export function PhoneBanner() {
  const { status } = usePhone();
  if (!status || (status.state !== "offline" && status.state !== "removed" && status.state !== "incompatible")) return null;
  return (
    <div className="screen-phone-banner" role="status">
      <span>{errorText(status.reason)}</span>
      {status.state === "offline" && <span>{s.offlineNext}</span>}
    </div>
  );
}

/** More › This Phone. */
export function ThisPhone({ info }: { info: NodeInfo }) {
  const { platform, status, refresh } = usePhone();
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const disconnect = async () => {
    setBusy(true);
    try {
      await platform.disconnect();
      await refresh();
    } catch (error) {
      setError(failureReason(error));
      setBusy(false);
    }
  };
  const state = status?.state;
  return (
    <section className="screen-page-section screen-this-phone">
      <header className="screen-section-head">
        <h1>{s.thisPhone}</h1>
        <p>{status?.deviceName || s.thisPhone}</p>
      </header>
      <Card>
        <dl className="screen-phone-facts">
          <div><dt>{s.dataCenter}</dt><dd>{status?.homeName || info.name}</dd></div>
          <div><dt>{s.connection}</dt><dd><Status kind={state === "offline" ? "bad" : "ok"}>{s.states[state ?? "unpaired"]}</Status></dd></div>
          <div><dt>{s.phoneVersion}</dt><dd>{status?.appVersion || "0.1.0"}</dd></div>
          <div><dt>{s.nodeVersion}</dt><dd>{status?.homeVersion || info.version}</dd></div>
          <div><dt>{s.protocolVersion}</dt><dd>{info.mobileProtocol}</dd></div>
        </dl>
        {error && <ErrorText>{errorText(error)}</ErrorText>}
        <Button variant="destructive" disabled={busy} onClick={() => setConfirming(true)}>{s.disconnect}</Button>
      </Card>
      {confirming && (
        <ConfirmDialog
          title={s.disconnectTitle}
          body={s.disconnectBody}
          confirmLabel={s.disconnect}
          cancelLabel={strings.common.cancel}
          onCancel={() => setConfirming(false)}
          onConfirm={() => void disconnect()}
        />
      )}
    </section>
  );
}
