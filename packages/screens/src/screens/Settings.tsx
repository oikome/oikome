// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Settings, as grouped rows: the recovery key, the data center itself and
// its backups, where collections are kept, language.

import { useEffect, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import {
  Button,
  ConfirmDialog,
  CopyButton,
  Dialog,
  ErrorText,
  Group,
  GroupPanel,
  Menu,
  Row,
  Segmented,
  Select,
  Status,
  Switch,
  TextField,
  Tile,
  useToast,
} from "@oikome/ui";
import type { Network, NodeInfo, ReachPolicy, StorageSummary } from "@oikome/client";
import type { StatusKind } from "@oikome/ui";
import { useAction, useClient, useLoad } from "../data";
import { LanguageSelect, RecoveryKeyPanel, ScreenHeader } from "../parts";
import { bytes, dateFromMs, homeRelative, listNames } from "../format";
import { AddStorage, STORAGE_LOOK, googleMessage } from "../storage";
import { applyTheme, savedTheme } from "../theme";
import type { Theme } from "../theme";
import { navigate } from "../router";
import { BackupSettings } from "./BackupSettings";
import { ModelsSettings } from "./Knowledge";
import { strings } from "../strings";
import {
  desktopInfo,
  installDesktopCommandLine,
  isDesktop,
  setDesktopBackground,
  setDesktopLaunchAtLogin,
} from "../desktop";

const s = strings.settings;

/** Free space and a bar, where the place says. */
function Room({ place }: { place: StorageSummary }) {
  if (place.freeBytes == null || place.totalBytes == null || place.totalBytes === 0) return null;
  const used = (place.totalBytes - place.freeBytes) / place.totalBytes;
  return (
    <span className="screen-room-mini">
      <span className="screen-room-mini__figure">{strings.home.freeShort(bytes(place.freeBytes))}</span>
      <span className="screen-bar">
        <i style={{ width: `${Math.max(2, used * 100)}%` }} />
      </span>
    </span>
  );
}

/**
 * Where collections can be kept, with how many are on each, and which one
 * new ones go to. `google` says how connecting Google Drive went on return.
 */
function Storage({ google }: { google: string | null }) {
  const client = useClient();
  const toast = useToast();
  const storages = useLoad(() => client.listStorages(), []);
  // Said once: the flag leaves the address, so a reload doesn't say it again.
  const [googleNote] = useState(() => googleMessage(google));
  useEffect(() => {
    if (!google) return;
    if (google === "added") toast(strings.toast.storageAdded(strings.storage.gdrive));
    navigate("/settings", { replace: true });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const spaces = useLoad(() => client.listSpaces(), []);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<StorageSummary>();
  const change = useAction();
  const remove = useAction();
  const stopRemoving = () => {
    setRemoving(undefined);
    remove.clear();
  };
  return (
    <Group
      title={s.storageTitle}
      action={
        <Button variant="quiet" icon="plus" onClick={() => setAdding(true)}>
          {strings.storage.add}
        </Button>
      }
    >
      {storages.error && <Row title={storages.error} muted />}
      {googleNote && <Row title={googleNote} muted />}
      {(storages.data ?? []).map((x) => {
        const [icon, tone] = STORAGE_LOOK[x.type];
        const label = x.name === null ? s.thisComputer : x.label;
        const meta = [
          s.storageCount(x.spaces),
          x.name === null ? null : s.storageKind[x.type],
          x.encrypted ? s.encrypted : null,
        ]
          .filter(Boolean)
          .join(" · ");
        return (
          <Row
            key={x.name ?? ""}
            leading={<Tile icon={icon} tone={tone} />}
            title={
              <>
                {label}
                {x.isDefault && <span className="oik-tag screen-tag-inline">{strings.storage.isDefault}</span>}
              </>
            }
            meta={
              <span className="screen-ellipsis" translate="no" title={x.place}>
                {homeRelative(x.place)} · {meta}
              </span>
            }
            trailing={
              <>
                <Room place={x} />
                {/* Local is always there; places added later can be removed. */}
                {(!x.isDefault || x.name !== null) && (
                  <Menu
                    label={strings.common.moreActions(label)}
                    items={[
                      ...(x.isDefault
                        ? []
                        : [
                            {
                              label: strings.storage.useForNew,
                              onSelect: async () => {
                                const updated = await change.run(() =>
                                  client.setDefaultStorage({ storage: x.name }),
                                );
                                if (updated) {
                                  toast(strings.toast.defaultStorage(label));
                                  storages.reload();
                                }
                              },
                            },
                          ]),
                      ...(x.name === null
                        ? []
                        : [{ label: strings.storage.remove, destructive: true, onSelect: () => setRemoving(x) }]),
                    ]}
                  />
                )}
              </>
            }
          />
        );
      })}
      {change.error && <Row title={change.error} muted />}
      {removing && removing.spaces > 0 && (
        <Dialog
          title={strings.storage.stillHoldsTitle(removing.label)}
          closeLabel={strings.common.close}
          onClose={stopRemoving}
          footer={
            <Button variant="primary" onClick={stopRemoving}>
              {strings.common.done}
            </Button>
          }
        >
          <p className="oik-dialog__text">
            {strings.storage.stillHoldsBody(
              (spaces.data ?? []).filter((space) => space.storage === removing.name).map((space) => space.name),
              removing.spaces,
            )}
          </p>
        </Dialog>
      )}
      {removing && removing.spaces === 0 && removing.name !== null && (
        <ConfirmDialog
          title={strings.storage.removeTitle(removing.label)}
          body={
            removing.type === "dropbox"
              ? strings.storage.removeBodyDropbox
              : removing.type === "gdrive"
                ? strings.storage.removeBodyGdrive
                : removing.encrypted
                ? strings.storage.removeBodyEncrypted
                : strings.storage.removeBody
          }
          confirmLabel={strings.storage.removeYes}
          cancelLabel={strings.common.cancel}
          busy={remove.busy}
          error={remove.error}
          onConfirm={async () => {
            const name = removing.name;
            if (name === null) return;
            const done = await remove.run(() => client.removeStorage({ storage: name }));
            if (done) {
              toast(strings.toast.storageRemoved(removing.label));
              stopRemoving();
              storages.reload();
            }
          }}
          onCancel={stopRemoving}
        />
      )}
      {adding && (
        <AddStorage
          returnTo="settings"
          onClose={() => setAdding(false)}
          onAdded={(label) => {
            toast(strings.toast.storageAdded(label));
            setAdding(false);
            storages.reload();
          }}
        />
      )}
    </Group>
  );
}

/** How the app looks here: its style and its language. */
function Appearance() {
  const [theme, setTheme] = useState<Theme>(savedTheme);
  return (
    <Group title={s.appearanceTitle}>
      <Row
        title={s.styleTitle}
        trailing={
          <Segmented
            label={s.styleTitle}
            value={theme}
            onChange={(value) => {
              const next = value as Theme;
              applyTheme(next);
              setTheme(next);
            }}
            options={[
              { value: "ink", label: s.ink },
              { value: "bold", label: s.bold },
            ]}
          />
        }
      />
      <GroupPanel>
        <LanguageSelect label={s.languageTitle} />
      </GroupPanel>
    </Group>
  );
}

function DesktopSettings() {
  const loaded = useLoad(() => desktopInfo(), []);
  const [current, setCurrent] = useState(loaded.data);
  const change = useAction();
  const info = current ?? loaded.data;
  return (
    <Group title={s.desktopTitle} footnote={info && info.platform !== "macos" ? s.desktopBodyOther : s.desktopBody}>
      {loaded.error && <Row title={loaded.error} muted />}
      {info && (
        <>
          <Row
            title={s.desktopBackground}
            trailing={
              <Switch
                label={s.desktopBackground}
                checked={info.background}
                disabled={change.busy}
                onChange={(enabled) => {
                  void change.run(async () => {
                    await setDesktopBackground(enabled);
                    setCurrent({ ...info, background: enabled });
                  });
                }}
              />
            }
          />
          <Row
            title={s.desktopLaunchAtLogin}
            trailing={
              <Switch
                label={s.desktopLaunchAtLogin}
                checked={info.launchAtLogin}
                disabled={change.busy}
                onChange={(enabled) => {
                  void change.run(async () => {
                    await setDesktopLaunchAtLogin(enabled);
                    setCurrent({ ...info, launchAtLogin: enabled });
                  });
                }}
              />
            }
          />
          <Row
            title={info.cliInstalled ? s.desktopCliInstalled : s.desktopCliBody}
            trailing={
              !info.cliInstalled && (
                <Button
                  variant="secondary"
                  disabled={change.busy}
                  onClick={() => {
                    void change.run(async () => {
                      await installDesktopCommandLine();
                      setCurrent({ ...info, cliInstalled: true });
                    });
                  }}
                >
                  {s.desktopInstallCli}
                </Button>
              )
            }
          />
        </>
      )}
      {change.error && <Row title={change.error} muted />}
    </Group>
  );
}

function SaveConfirmations() {
  const client = useClient();
  const toast = useToast();
  const saved = useLoad(() => client.listSaveConfirmations(), []);
  const revoke = useAction();
  if (!saved.error && !saved.data?.length) return null;
  return (
    <Group title={strings.editing.confirmationsTitle} footnote={strings.editing.confirmationsBody}>
      {saved.error && <Row title={saved.error} muted />}
      {(saved.data ?? []).map((confirmation) => (
        <Row
          key={confirmation.id}
          overline={confirmation.action === "source_save" ? strings.editing.sourceSave : strings.editing.overwrite}
          title={
            <span className="screen-ellipsis" translate="no" title={confirmation.path}>
              {homeRelative(confirmation.path)}
            </span>
          }
          meta={confirmation.scope === "identity" ? strings.editing.identity : strings.editing.directory}
          trailing={
            <Button
              variant="quiet"
              disabled={revoke.busy}
              onClick={async () => {
                const done = await revoke.run(() => client.revokeSaveConfirmation({ id: confirmation.id }));
                if (done) {
                  toast(strings.editing.revoked);
                  // The last one takes the group, and its button, with it.
                  if (saved.data?.length === 1) document.getElementById("main")?.focus({ preventScroll: true });
                  saved.reload();
                }
              }}
            >
              {strings.editing.revoke}
            </Button>
          }
        />
      ))}
      {revoke.error && <Row title={revoke.error} muted />}
    </Group>
  );
}

/** Whether tags are also written beside RAW files for Lightroom. */
function XmpSidecars() {
  const client = useClient();
  const loaded = useLoad(() => client.xmpSidecars(), []);
  const change = useAction();
  const [enabled, setEnabled] = useState<boolean>();
  const current = enabled ?? loaded.data?.enabled;
  return (
    <Group title={s.xmpTitle} footnote={s.xmpHelp}>
      {loaded.error && <Row title={loaded.error} muted />}
      {current !== undefined && (
        <Row
          overline={s.thisComputer}
          title={<span className="screen-row-prose">{s.xmpWrite}</span>}
          trailing={
            <Switch
              label={s.xmpWrite}
              checked={current}
              disabled={change.busy}
              onChange={(next) => {
                void change.run(async () => {
                  const saved = await client.setXmpSidecars({ enabled: next });
                  setEnabled(saved.enabled);
                });
              }}
            />
          }
        />
      )}
      {change.error && <Row title={change.error} muted />}
    </Group>
  );
}

const REACH_LOOK: Record<Network["reachable"], StatusKind> = {
  direct: "ok",
  through_contact: "ok",
  local_only: "off",
  opening: "run",
  router_refused: "bad",
  shared_address: "bad",
};

/**
 * Whether people outside this computer's network reach it, for what, and
 * what Oikome does when something needs that (3.12).
 */
function NetworkSettings() {
  const client = useClient();
  const toast = useToast();
  const network = useLoad(() => client.network(), []);
  const save = useAction();
  const [changed, setChanged] = useState<Network>();
  const n = changed ?? network.data;
  if (!n) return network.error ? <Group title={s.networkTitle}><Row title={network.error} muted /></Group> : null;
  const reachable =
    n.reachable === "through_contact" ? s.reachable.through_contact(n.through ?? "") : s.reachable[n.reachable];
  const help =
    n.reachable === "router_refused" || n.reachable === "shared_address" ? s.reachHelp[n.reachable] : undefined;
  const openFor =
    n.openFor.length === 0
      ? s.openForNothing
      : listNames(
          n.openFor.map((o) => (o.kind === "lend" ? s.openForLend(o.name) : s.openForShare(o.space ?? "", o.kind === "public" ? strings.publicShare.anyone : o.name))),
        );
  const change = async (request: { policy?: ReachPolicy; helpContacts?: boolean }) => {
    const updated = await save.run(() => client.setNetwork(request));
    if (updated) {
      setChanged(updated);
      toast(s.networkSaved);
    }
  };
  return (
    <Group title={s.networkTitle} footnote={s.networkFootnote}>
      <Row
        overline={s.reachableLabel}
        title={
          <span className="screen-row-stack">
            <Status kind={REACH_LOOK[n.reachable]}>{reachable}</Status>
            {help && <span className="screen-row-note">{help}</span>}
          </span>
        }
      />
      <Row overline={s.openForLabel} title={<span className="screen-row-prose">{openFor}</span>} />
      <GroupPanel>
        <Select
          label={s.whenNeeded}
          value={n.policy}
          onChange={(value) => void change({ policy: value as ReachPolicy })}
          options={[
            { value: "ask", label: s.policy.ask },
            { value: "always", label: s.policy.always },
            { value: "never", label: s.policy.never },
          ]}
        />
      </GroupPanel>
      <Row
        title={
          <span className="screen-row-stack">
            {s.helpContacts}
            <span className="screen-row-note">{s.helpContactsBody}</span>
          </span>
        }
        trailing={
          <Switch
            label={s.helpContacts}
            checked={n.helpContacts}
            disabled={save.busy}
            onChange={(on) => void change({ helpContacts: on })}
          />
        }
      />
      {save.error && <Row title={save.error} muted />}
    </Group>
  );
}

/** The groups of Settings a link or the ⌘K palette can open at. */
export type SettingsSection =
  | "storage"
  | "network"
  | "models"
  | "desktop"
  | "appearance"
  | "xmp"
  | "center"
  | "recovery"
  | "backup";

/**
 * Keeps the group `section` names at the top of the page while the groups
 * around it load, until the owner scrolls or a few seconds pass.
 */
function useReveal(section: string | null, page: RefObject<HTMLDivElement | null>) {
  useEffect(() => {
    const at = page.current;
    if (!section || !at) return;
    const started = performance.now();
    const reveal = () => document.getElementById(`settings-${section}`)?.scrollIntoView({ block: "start" });
    const observer = new ResizeObserver(reveal);
    const stop = (event?: Event) => {
      // The key or click that opened the page may still be on its way up.
      if (event && event.timeStamp < started) return;
      observer.disconnect();
      window.clearTimeout(timer);
      for (const name of STOP_EVENTS) window.removeEventListener(name, stop);
    };
    const timer = window.setTimeout(stop, 3000);
    for (const name of STOP_EVENTS) window.addEventListener(name, stop, { passive: true });
    // A column grows without the page growing when the other one is taller.
    observer.observe(at);
    for (const column of Array.from(at.children)) observer.observe(column);
    return () => stop();
  }, [section, page]);
}

const STOP_EVENTS = ["wheel", "touchstart", "keydown", "pointerdown"] as const;

export function Settings({
  info,
  onInfo,
  backup,
  section,
  google,
}: {
  info: NodeInfo;
  onInfo: (info: NodeInfo) => void;
  backup: boolean;
  /** The group to open the page at. */
  section: string | null;
  /** How connecting Google Drive went, on coming back from Google's page. */
  google: string | null;
}) {
  const client = useClient();
  const [showKey, setShowKey] = useState(backup);
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(info.name);
  const rename = useAction();
  const toast = useToast();
  const page = useRef<HTMLDivElement>(null);
  useReveal(section, page);
  // Opened from the banner (?backup=1): closing drops the flag, so a reload
  // or Forward does not open the key again.
  const close = () => {
    setShowKey(false);
    if (backup) navigate("/settings", { replace: true });
  };

  return (
    <>
      <ScreenHeader title={s.title} lede={s.lede} />
      <div ref={page} className="screen-dash screen-dash--start screen-dash--split">
        <div>
          <Section id="storage">
            <Storage google={google} />
          </Section>
          <Section id="network">
            <NetworkSettings />
          </Section>
          <Section id="models">
            <ModelsSettings />
          </Section>
        </div>
        <div>
          {isDesktop() && (
            <Section id="desktop">
              <DesktopSettings />
            </Section>
          )}
          <Section id="appearance">
            <Appearance />
          </Section>
          <SaveConfirmations />
          <Section id="xmp">
            <XmpSidecars />
          </Section>
          <Section id="center">
            <Group title={s.centerTitle}>
              {editing ? (
                <GroupPanel>
                  <form
                    className="screen-inline-form"
                    onSubmit={async (e) => {
                      e.preventDefault();
                      const updated = await rename.run(() =>
                        client.renameNode({ name: name.trim() || strings.defaultName }),
                      );
                      if (updated) {
                        toast(strings.toast.renamed(updated.name));
                        onInfo(updated);
                        setEditing(false);
                      }
                    }}
                  >
                    <TextField
                      label={s.nameLabel}
                      name="node-name"
                      value={name}
                      onChange={setName}
                      placeholder={strings.defaultName}
                      autoFocus
                    />
                    <Button
                      onClick={() => {
                        setEditing(false);
                        setName(info.name);
                        rename.clear();
                      }}
                    >
                      {strings.common.cancel}
                    </Button>
                    <Button type="submit" disabled={rename.busy}>
                      {strings.common.save}
                    </Button>
                  </form>
                  {rename.error && <ErrorText>{rename.error}</ErrorText>}
                </GroupPanel>
              ) : (
                <Row
                  overline={s.nameLabel}
                  title={info.name || strings.defaultName}
                  trailing={
                    <Button
                      variant="quiet"
                      onClick={() => {
                        setName(info.name);
                        setEditing(true);
                      }}
                    >
                      {s.rename}
                    </Button>
                  }
                />
              )}
              <Row
                overline={strings.sharing.yourId}
                title={<span className="oik-mono screen-id-full" translate="no">{info.did}</span>}
                trailing={
                  <CopyButton
                    value={info.did}
                    copyLabel={strings.common.copyId}
                    copiedLabel={strings.common.copied}
                    iconOnly
                  />
                }
              />
              <Row
                overline={s.dataFolder}
                title={
                  <span className="oik-mono screen-ellipsis" translate="no" title={info.dataDir}>
                    {homeRelative(info.dataDir)}
                  </span>
                }
              />
              <Row overline={s.version} title={<span className="oik-mono">{info.version}</span>} />
            </Group>
          </Section>
          <Section id="recovery">
            <Group
              title={s.recoveryTitle}
              action={
                info.recoveryKeySaved ? (
                  <Status kind="ok">
                    {info.recoveryKeySavedAtMs ? s.backedUpOn(dateFromMs(info.recoveryKeySavedAtMs)) : s.backedUp}
                  </Status>
                ) : (
                  <Status kind="bad">{s.notBackedUp}</Status>
                )
              }
            >
              <Row
                leading={<Tile icon="key" tone="apricot" />}
                title={<span className="screen-row-prose">{s.recoveryBody}</span>}
                trailing={
                  !showKey && (
                    <Button
                      variant={info.recoveryKeySaved ? "secondary" : "primary"}
                      onClick={() => setShowKey(true)}
                    >
                      {info.recoveryKeySaved ? s.showAgain : strings.recovery.title}
                    </Button>
                  )
                }
              />
              {showKey && (
                <GroupPanel>
                  <RecoveryKeyPanel
                    doneLabel={strings.common.done}
                    onDone={(updated) => {
                      toast(strings.toast.keySaved);
                      onInfo(updated);
                      close();
                    }}
                    onLater={close}
                    laterLabel={info.recoveryKeySaved ? strings.common.close : undefined}
                  />
                </GroupPanel>
              )}
            </Group>
          </Section>
          <Section id="backup">
            <BackupSettings dataDir={info.dataDir} />
          </Section>
        </div>
      </div>
    </>
  );
}

function Section({ id, children }: { id: SettingsSection; children: ReactNode }) {
  return (
    <div id={`settings-${id}`} className="screen-settings-section">
      {children}
    </div>
  );
}
