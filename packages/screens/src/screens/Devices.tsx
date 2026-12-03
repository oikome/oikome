// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Sharing › My devices: QR pairing, recent connections and removal.

import { useEffect, useState } from "react";
import { Avatar, Button, ConfirmDialog, Dialog, ErrorText, Status } from "@oikome/ui";
import type { Device, DevicePairing } from "@oikome/client";
import { useAction, useClient, useLoad } from "../data";
import { ago, dayAndTime } from "../format";
import { useReachPrompt } from "../reach";
import { strings } from "../strings";

const s = strings.mobile;

export function Devices() {
  const client = useClient();
  const devices = useLoad(() => client.listDevices(), []);
  const { ask, prompt } = useReachPrompt();
  const create = useAction();
  const [pairing, setPairing] = useState<DevicePairing>();
  const [now, setNow] = useState(Date.now());
  const [removing, setRemoving] = useState<Device>();
  const remove = useAction();

  const start = async () => {
    const choice = await ask({ kind: "device", name: "iPhone" });
    if (choice === null) return;
    const made = await create.run(() => client.createDevicePairing({ reach: choice ?? null }));
    if (made) setPairing(made);
  };

  useEffect(() => {
    if (!pairing || pairing.device) return;
    const timer = window.setInterval(async () => {
      setNow(Date.now());
      try {
        const current = await client.devicePairing({ id: pairing.id });
        setPairing(current);
        if (current.device) devices.reload();
      } catch {
        setPairing(undefined);
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [client, pairing?.id, pairing?.device]);

  const expired = pairing ? now >= pairing.expiresAtMs : false;
  return (
    <section className="oik-group" aria-labelledby="my-devices">
      <header className="oik-group__head">
        <h2 id="my-devices" className="oik-group__title">{s.myDevices}</h2>
        <Button icon="plus" onClick={() => void start()}>{s.addDevice}</Button>
      </header>
      {devices.error && <ErrorText>{devices.error}</ErrorText>}
      {(devices.data?.length ?? 0) === 0 ? (
        <p className="screen-panel__empty">{s.noDevices}</p>
      ) : (
        <ul className="oik-group__body">
          {devices.data!.map((device) => (
            <li key={device.did} className="oik-row screen-device-row">
              <Avatar name={device.name} small />
              <span className="oik-row__text">
                <strong>{device.name}</strong>
                <span className="screen-cell-sub">{s.deviceTimes(dayAndTime(device.addedAtMs), device.lastSeenMs > 0 ? ago(device.lastSeenMs) : s.notYet)}</span>
              </span>
              <Button variant="quiet" onClick={() => setRemoving(device)}>{s.remove}</Button>
            </li>
          ))}
        </ul>
      )}
      {pairing && (
        <Dialog
          title={pairing.device ? s.added(pairing.device.name) : s.addDevice}
          closeLabel={strings.common.close}
          onClose={() => setPairing(undefined)}
          footer={!pairing.device && expired ? <Button variant="primary" onClick={() => void start()}>{s.regenerate}</Button> : undefined}
        >
          {!pairing.device && !expired && (
            <>
              <img className="screen-device-qr" src={`data:image/svg+xml,${encodeURIComponent(pairing.qrSvg)}`} alt={s.qrAlt} />
              <p>{s.scanInstruction}</p>
              <p>{s.sameWifi}</p>
              <p><Status kind="run">{s.expiresIn(Math.max(0, Math.ceil((pairing.expiresAtMs - now) / 1000)))}</Status></p>
            </>
          )}
          {expired && !pairing.device && <p>{s.errors.pairing_expired}</p>}
          {pairing.device && <p>{s.addedBody(pairing.device.name)}</p>}
          {create.error && <ErrorText>{create.error}</ErrorText>}
        </Dialog>
      )}
      {removing && (
        <ConfirmDialog
          title={s.removeTitle(removing.name)}
          body={s.removeBody}
          confirmLabel={s.remove}
          cancelLabel={strings.common.cancel}
          busy={remove.busy}
          error={remove.error}
          onCancel={() => setRemoving(undefined)}
          onConfirm={async () => {
            const done = await remove.run(() => client.removeDevice({ did: removing.did }));
            if (done) {
              setRemoving(undefined);
              devices.reload();
            }
          }}
        />
      )}
      {prompt}
    </section>
  );
}
