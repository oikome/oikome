// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The dialogs that edit a file's tags, and rename or remove a tag.

import { useState } from "react";
import { Button, Checkbox, ConfirmDialog, Dialog, ErrorText, TextField } from "@oikome/ui";
import type { FileItem, TagSummary } from "@oikome/client";
import { useAction, useClient, useLoad } from "./data";
import { strings } from "./strings";

const s = strings.tags;
const keyOf = (name: string) => name.toLowerCase();

/** Add and take tags on the files one collection's page selected. */
export function EditTagsDialog({
  space,
  files,
  onClose,
  onSaved,
}: {
  space: string;
  files: FileItem[];
  onClose: () => void;
  onSaved: () => void;
}) {
  const client = useClient();
  const edit = useAction();
  const known = useLoad(() => client.listTags(), []);
  const [fresh, setFresh] = useState("");
  const [added, setAdded] = useState<string[]>([]);
  // What the person changed, by a tag's case-insensitive name. Tags left
  // alone stay as they are, including a tag only some of the files carry.
  const [changed, setChanged] = useState<Map<string, boolean>>(new Map());
  const names = new Map<string, string>();
  for (const tag of known.data ?? []) names.set(keyOf(tag.name), tag.name);
  for (const file of files) {
    for (const tag of file.tags) if (!names.has(keyOf(tag))) names.set(keyOf(tag), tag);
  }
  for (const tag of added) if (!names.has(keyOf(tag))) names.set(keyOf(tag), tag);
  const options = [...names.entries()].sort((a, b) => a[1].localeCompare(b[1], undefined, { numeric: true }));
  const countOf = (key: string) => files.filter((file) => file.tags.some((tag) => keyOf(tag) === key)).length;
  const add = () => {
    const name = fresh.trim();
    if (!name) {
      edit.fail(strings.common.nameRequired);
      return;
    }
    const key = keyOf(name);
    if (!names.has(key)) setAdded((current) => [...current, name]);
    setChanged((current) => new Map(current).set(key, true));
    setFresh("");
    edit.clear();
  };
  const save = async () => {
    type Change = { add: string[]; remove: string[] };
    const groups = new Map<string, Change & { paths: string[] }>();
    for (const file of files) {
      const change: Change = { add: [], remove: [] };
      for (const [key, name] of options) {
        const chosen = changed.get(key);
        if (chosen === undefined) continue;
        const tags = file.tags.filter((tag) => keyOf(tag) === key);
        if (chosen && tags.length === 0) change.add.push(name);
        if (!chosen && tags.length > 0) change.remove.push(tags[0]!);
      }
      if (change.add.length === 0 && change.remove.length === 0) continue;
      change.add.sort();
      change.remove.sort();
      const groupKey = JSON.stringify([change.add, change.remove]);
      const group = groups.get(groupKey) ?? { ...change, paths: [] };
      group.paths.push(file.path);
      groups.set(groupKey, group);
    }
    const done = await edit.run(async () => {
      for (const group of groups.values()) {
        await client.editTags({ space, paths: group.paths, add: group.add, remove: group.remove });
      }
      return true;
    });
    if (done) {
      onSaved();
      onClose();
    }
  };

  return (
    <Dialog
      title={s.editTitle(files.length)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={edit.busy} onClick={() => void save()}>
            {strings.common.save}
          </Button>
        </>
      }
    >
      <div className="screen-form">
        {known.error && <ErrorText>{known.error}</ErrorText>}
        <form
          className="screen-inline-form"
          onSubmit={(event) => {
            event.preventDefault();
            add();
          }}
        >
          <TextField label={s.addTag} name="new-tag" value={fresh} onChange={setFresh} autoFocus />
          <Button type="submit" icon="plus" disabled={!fresh.trim()}>
            {s.add}
          </Button>
        </form>
        {options.length === 0 ? (
          <p className="screen-help">{s.noTags}</p>
        ) : (
          <div className="screen-tag-edit-list">
            {options.map(([key, name]) => {
              const count = countOf(key);
              const chosen = changed.get(key);
              const mixed = count > 0 && count < files.length;
              return (
                <Checkbox
                  key={key}
                  label={name}
                  checked={chosen ?? (count === files.length && files.length > 0)}
                  indeterminate={chosen === undefined && mixed}
                  onChange={(value) => {
                    setChanged((current) => new Map(current).set(key, value));
                    edit.clear();
                  }}
                />
              );
            })}
          </div>
        )}
        {edit.error && <ErrorText>{edit.error}</ErrorText>}
      </div>
    </Dialog>
  );
}

/** A tag's new name, saying up front when saving will merge it into another. */
export function RenameTagDialog({
  tag,
  tags,
  onClose,
  onDone,
}: {
  tag: TagSummary;
  tags: TagSummary[];
  onClose: () => void;
  onDone: (name: string) => void;
}) {
  const client = useClient();
  const rename = useAction();
  const [name, setName] = useState(tag.name);
  const trimmed = name.trim();
  const target = tags.find((other) => keyOf(other.name) === keyOf(trimmed) && other.name !== tag.name);
  const save = async () => {
    if (!trimmed) {
      rename.fail(strings.common.nameRequired);
      return;
    }
    if (trimmed === tag.name) {
      onClose();
      return;
    }
    const done = await rename.run(() => client.renameTag({ from: tag.name, to: trimmed }));
    if (done !== undefined) onDone(trimmed);
  };
  return (
    <Dialog
      title={s.renameTitle(tag.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={rename.busy || !trimmed} onClick={() => void save()}>
            {strings.common.save}
          </Button>
        </>
      }
    >
      <div className="screen-form">
        <TextField
          label={s.renameName}
          name="tag-name"
          value={name}
          onChange={(value) => {
            setName(value);
            rename.clear();
          }}
          error={rename.error}
          autoFocus
          selectOnFocus
        />
        {target && <p className="screen-help">{s.mergeNote(target.name)}</p>}
      </div>
    </Dialog>
  );
}

/** Remove a tag from every file that carries it. */
export function DeleteTagDialog({
  tag,
  onClose,
  onDone,
}: {
  tag: TagSummary;
  onClose: () => void;
  onDone: () => void;
}) {
  const client = useClient();
  const remove = useAction();
  return (
    <ConfirmDialog
      title={s.deleteTitle(tag.name)}
      body={s.deleteBody(tag.files)}
      confirmLabel={s.delete}
      cancelLabel={strings.common.cancel}
      busy={remove.busy}
      error={remove.error}
      onCancel={onClose}
      onConfirm={async () => {
        const done = await remove.run(() => client.deleteTag({ name: tag.name }));
        if (done !== undefined) onDone();
      }}
    />
  );
}

/** Every tag, with a way to rename, merge or remove each one. */
export function ManageTagsDialog({
  tags,
  onClose,
  onChanged,
}: {
  tags: TagSummary[];
  onClose: () => void;
  onChanged: () => void;
}) {
  const [renaming, setRenaming] = useState<TagSummary>();
  const [deleting, setDeleting] = useState<TagSummary>();
  if (renaming) {
    return (
      <RenameTagDialog
        tag={renaming}
        tags={tags}
        onClose={() => setRenaming(undefined)}
        onDone={() => {
          setRenaming(undefined);
          onChanged();
        }}
      />
    );
  }
  if (deleting) {
    return (
      <DeleteTagDialog
        tag={deleting}
        onClose={() => setDeleting(undefined)}
        onDone={() => {
          setDeleting(undefined);
          onChanged();
        }}
      />
    );
  }
  return (
    <Dialog
      title={s.manage}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={<Button onClick={onClose}>{strings.common.done}</Button>}
    >
      <div className="screen-tag-manage">
        {tags.map((tag) => (
          <div key={tag.name} className="screen-tag-manage__row">
            <span className="screen-tag-manage__name" translate="no">
              #{tag.name}
              <span className="screen-tag-manage__count">{s.counts(tag.files, tag.collections)}</span>
            </span>
            <Button variant="quiet" onClick={() => setRenaming(tag)}>
              {s.rename}
            </Button>
            <Button variant="quiet" onClick={() => setDeleting(tag)}>
              {s.delete}
            </Button>
          </div>
        ))}
      </div>
    </Dialog>
  );
}
