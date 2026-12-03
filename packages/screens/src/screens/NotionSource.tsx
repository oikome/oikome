// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Add Notion through an internal connection's API token. The token is sent
// only to the owner's node; search uses it in memory and adding the source
// stores it in the node's secret backend.

import { useState } from "react";
import { Button, Checkbox, ConfirmDialog, Dialog, ErrorText, Segmented, Select, TextField } from "@oikome/ui";
import type { NotionSearchItem, Plugin, SourceSummary } from "@oikome/client";
import { asSentence, useAction, useClient, useLoad } from "../data";
import { listNames } from "../format";
import { strings } from "../strings";

const s = strings.sources.notion;

const notionId = (id: string) => id.replaceAll("-", "").toLowerCase();

function NotionChoices({
  items,
  selected,
  onSelected,
}: {
  items: NotionSearchItem[];
  selected: Set<string>;
  onSelected: (selected: Set<string>) => void;
}) {
  return (
    <fieldset className="screen-plugin-reads">
      <legend className="oik-field__label">{s.choose}</legend>
      {items.length === 0 ? (
        <p className="screen-help">{s.none}</p>
      ) : (
        <ul className="screen-lend-people screen-notion-list">
          {items.map((item) => {
            const id = notionId(item.root.id);
            return (
              <li key={id}>
                <Checkbox
                  label={
                    <span>
                      {item.title} <span className="screen-help">{s.kinds[item.root.kind]}</span>
                    </span>
                  }
                  checked={selected.has(id)}
                  onChange={(on) => {
                    const next = new Set(selected);
                    if (on) next.add(id);
                    else next.delete(id);
                    onSelected(next);
                  }}
                />
              </li>
            );
          })}
        </ul>
      )}
    </fieldset>
  );
}

/** Plain names for the built-in Notion plugin's sites. Any other plugin, or
 *  any other site, is shown exactly as declared. */
const NOTION_SITES: Record<string, "api" | "files"> = {
  "api.notion.com": "api",
  "prod-files-secure.s3.us-west-2.amazonaws.com": "files",
};

/** The sites a plugin may reach, and where its secrets are sent. */
export function NetworkSiteList({ plugin }: { plugin: Plugin }) {
  const network = strings.plugins.network;
  const named = plugin.builtIn && plugin.id === "notion";
  const secretSites = [...new Set((plugin.network?.secrets ?? []).flatMap((secret) => secret.domains))];
  return (
    <>
      <ul className="screen-lend-people">
        {(plugin.network?.domains ?? []).map((domain) => {
          const site = named ? NOTION_SITES[domain] : undefined;
          return (
            <li key={domain} translate={site ? undefined : "no"}>
              {site ? network[site] : domain}
            </li>
          );
        })}
      </ul>
      {secretSites.length > 0 && <p className="screen-help">{network.token(listNames(secretSites))}</p>}
    </>
  );
}

export function PluginNetworkConsent({
  plugin,
  source,
  onClose,
  onAllowed,
}: {
  plugin: Plugin;
  source?: string;
  onClose: () => void;
  onAllowed: () => void;
}) {
  const client = useClient();
  const action = useAction();
  const network = strings.plugins.network;
  const allow = async () => {
    const done = await action.run(async () => {
      await client.setPluginNetwork({ id: plugin.id, allowed: true });
      if (source) await client.pullSource({ source });
      return true;
    }, asSentence);
    if (done) onAllowed();
  };
  return (
    <Dialog
      title={network.title(plugin.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{network.deny}</Button>
          <Button variant="primary" disabled={action.busy} onClick={() => void allow()}>
            {network.allow}
          </Button>
        </>
      }
    >
      <p>{network.body}</p>
      <NetworkSiteList plugin={plugin} />
      {action.error && <ErrorText>{action.error}</ErrorText>}
    </Dialog>
  );
}

export function AllowNotionNetwork({
  source,
  onAllowed,
}: {
  source: string;
  onAllowed: () => void;
}) {
  const client = useClient();
  const plugin = useLoad(async () => (await client.listPlugins()).find((item) => item.id === "notion"), []);
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button onClick={() => setOpen(true)}>{strings.plugins.network.allowAction}</Button>
      {open && plugin.data && (
        <PluginNetworkConsent
          plugin={plugin.data}
          source={source}
          onClose={() => setOpen(false)}
          onAllowed={() => {
            setOpen(false);
            onAllowed();
          }}
        />
      )}
    </>
  );
}

export function AddNotionSource({
  onClose,
  onAdded,
}: {
  onClose: () => void;
  onAdded: (source: SourceSummary) => void;
}) {
  const client = useClient();
  const spaces = useLoad(() => client.listSpaces(), []);
  const search = useAction();
  const add = useAction();
  const plugin = useLoad(async () => (await client.listPlugins()).find((item) => item.id === "notion"), []);
  const [networkAllowed, setNetworkAllowed] = useState(false);
  const [token, setToken] = useState("");
  const [items, setItems] = useState<NotionSearchItem[]>();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [destination, setDestination] = useState("new");
  const [newSpace, setNewSpace] = useState("Notion");
  const [space, setSpace] = useState("");
  const [folder, setFolder] = useState("Notion");
  const [confirmed, setConfirmed] = useState(false);
  const local = (spaces.data ?? []).filter((item) => item.inPlace && !item.inPlace.place);
  const existing = local.some((item) => item.name === space) ? space : (local[0]?.name ?? "");
  const chosen = (items ?? []).filter((item) => selected.has(item.root.id));

  const find = async () => {
    const found = await search.run(() => client.searchNotion({ token }));
    if (found) {
      setItems(found);
      setSelected(new Set());
    }
  };

  const create = async () => {
    const added = await add.run(() =>
      client.addNotionSource({
        token,
        roots: chosen.map((item) => item.root),
        newSpace: destination === "new" ? newSpace : undefined,
        space: destination === "existing" ? existing : undefined,
        folder: destination === "existing" ? folder : undefined,
        confirmExisting: destination !== "existing" || confirmed,
      }),
    );
    if (added) onAdded(added);
  };

  // Without the plugin (removed, or the list failed to load) the usual form
  // opens, and adding reports why it cannot continue.
  if (plugin.loading) return null;
  if (plugin.data?.network?.required && !networkAllowed) {
    return (
      <PluginNetworkConsent
        plugin={plugin.data}
        onClose={onClose}
        onAllowed={() => setNetworkAllowed(true)}
      />
    );
  }

  return (
    <Dialog
      title="Notion"
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          {items ? (
            <Button
              variant="primary"
              disabled={
                add.busy ||
                chosen.length === 0 ||
                (destination === "new" ? !newSpace.trim() : !existing || !folder.trim() || !confirmed)
              }
              onClick={() => void create()}
            >
              {add.busy ? s.adding : s.add}
            </Button>
          ) : (
            <Button variant="primary" disabled={!token.trim() || search.busy} onClick={() => void find()}>
              {search.busy ? s.finding : s.find}
            </Button>
          )}
        </>
      }
    >
      <ol className="screen-notion-steps">
        <li>
          <a href="https://www.notion.so/profile/integrations" target="_blank" rel="noreferrer">
            {s.stepIntegration}
          </a>
        </li>
        <li>{s.stepConnections}</li>
        <li>{s.stepSecret}</li>
      </ol>
      <TextField
        label={s.secret}
        name="notion-secret"
        type="password"
        value={token}
        hint={s.secretHint}
        onChange={(value) => {
          setToken(value);
          setItems(undefined);
          setSelected(new Set());
          search.clear();
          add.clear();
        }}
      />
      {search.error && <ErrorText>{search.error}</ErrorText>}
      {items && (
        <>
          <NotionChoices items={items} selected={selected} onSelected={setSelected} />
          <Segmented
            label={s.destination}
            value={destination}
            onChange={setDestination}
            options={[
              { value: "new", label: s.newCollection },
              { value: "existing", label: s.existingCollection },
            ]}
          />
          {destination === "new" ? (
            <TextField label={s.collectionName} name="notion-collection" value={newSpace} onChange={setNewSpace} />
          ) : (
            <>
              <Select
                label={s.targetCollection}
                value={existing}
                onChange={setSpace}
                options={local.map((item) => ({ value: item.name, label: item.name }))}
              />
              <TextField label={s.folderName} name="notion-folder" value={folder} onChange={setFolder} />
              <Checkbox label={s.confirm} checked={confirmed} onChange={setConfirmed} />
              {local.length === 0 && <p className="screen-help">{s.noLocal}</p>}
            </>
          )}
          <p className="screen-help">{s.syncHelp}</p>
          {add.error && <ErrorText>{add.error}</ErrorText>}
        </>
      )}
    </Dialog>
  );
}


export function EditNotionPages({
  source,
  onClose,
  onSaved,
}: {
  source: SourceSummary;
  onClose: () => void;
  onSaved: () => void;
}) {
  const client = useClient();
  const found = useLoad(() => client.searchNotionSource({ source: source.name }), [source.name], asSentence);
  const save = useAction();
  const original = source.notion?.roots ?? [];
  const [selected, setSelected] = useState<Set<string>>(new Set(original.map((root) => notionId(root.id))));
  const [confirming, setConfirming] = useState(false);
  const available = found.data ?? [];
  const items = [
    ...available,
    ...original
      .filter((root) => !available.some((item) => notionId(item.root.id) === notionId(root.id)))
      .map((root): NotionSearchItem => ({
        root: { ...root, id: notionId(root.id) },
        title: root.title || s.untitled,
        lastEditedTime: "",
      })),
  ];
  const chosen = items.filter((item) => selected.has(notionId(item.root.id)));
  const removed = original.filter((root) => !selected.has(notionId(root.id)));

  const update = async () => {
    const done = await save.run(() => client.updateNotionSource({ source: source.name, roots: chosen.map((item) => item.root) }), asSentence);
    if (done) {
      onSaved();
      onClose();
    }
  };

  return (
    <>
      <Dialog
        title={s.changePages}
        closeLabel={strings.common.close}
        onClose={onClose}
        footer={
          <>
            <Button onClick={onClose}>{strings.common.cancel}</Button>
            <Button
              variant="primary"
              disabled={!found.data || chosen.length === 0 || save.busy}
              onClick={() => {
                if (removed.length > 0) setConfirming(true);
                else void update();
              }}
            >
              {save.busy ? s.saving : s.save}
            </Button>
          </>
        }
      >
        {found.error && <ErrorText>{found.error}</ErrorText>}
        {!found.data && !found.error && <p className="screen-help">{s.finding}</p>}
        {found.data && <NotionChoices items={items} selected={selected} onSelected={setSelected} />}
        {removed.length > 0 && <p className="screen-help">{s.removeWarning}</p>}
        {save.error && <ErrorText>{save.error}</ErrorText>}
      </Dialog>
      {confirming && (
        <ConfirmDialog
          title={s.changePages}
          body={s.removeWarning}
          confirmLabel={s.save}
          cancelLabel={strings.common.cancel}
          busy={save.busy}
          error={save.error}
          onConfirm={() => void update()}
          onCancel={() => setConfirming(false)}
        />
      )}
    </>
  );
}

export function UpdateNotionToken({
  source,
  onClose,
  onSaved,
}: {
  source: SourceSummary;
  onClose: () => void;
  onSaved: () => void;
}) {
  const client = useClient();
  const update = useAction();
  const [token, setToken] = useState("");
  const save = async () => {
    const done = await update.run(async () => {
      await client.searchNotion({ token });
      return client.updateNotionSource({ source: source.name, token });
    }, asSentence);
    if (done) {
      onSaved();
      onClose();
    }
  };
  return (
    <Dialog
      title={s.updateToken}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={!token.trim() || update.busy} onClick={() => void save()}>
            {update.busy ? s.saving : s.save}
          </Button>
        </>
      }
    >
      <TextField
        label={s.secret}
        name="notion-secret-update"
        type="password"
        value={token}
        hint={s.secretHint}
        onChange={(value) => {
          setToken(value);
          update.clear();
        }}
      />
      {update.error && <ErrorText>{update.error}</ErrorText>}
    </Dialog>
  );
}
