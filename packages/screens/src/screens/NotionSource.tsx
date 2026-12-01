// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Add Notion through an internal connection's API token. The token is sent
// only to the owner's node; search uses it in memory and adding the source
// stores it in the node's secret backend.

import { useState } from "react";
import { Button, Checkbox, Dialog, ErrorText, Segmented, Select, TextField } from "@oikome/ui";
import type { NotionSearchItem, SourceSummary } from "@oikome/client";
import { useAction, useClient, useLoad } from "../data";
import { strings } from "../strings";

const s = strings.sources.notion;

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
          <fieldset className="screen-plugin-reads">
            <legend className="oik-field__label">{s.choose}</legend>
            {items.length === 0 ? (
              <p className="screen-help">{s.none}</p>
            ) : (
              <ul className="screen-lend-people screen-notion-list">
                {items.map((item) => (
                  <li key={item.root.id}>
                    <Checkbox
                      label={
                        <span>
                          {item.title} <span className="screen-help">{s.kinds[item.root.kind]}</span>
                        </span>
                      }
                      checked={selected.has(item.root.id)}
                      onChange={(on) => {
                        const next = new Set(selected);
                        if (on) next.add(item.root.id);
                        else next.delete(item.root.id);
                        setSelected(next);
                      }}
                    />
                  </li>
                ))}
              </ul>
            )}
          </fieldset>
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
