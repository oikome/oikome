// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Save a folder's filter as a collection, or change a saved filter's
// conditions. Both use the same name, mode and condition fields.

import { useId, useState } from "react";
import { Button, Checkbox, ChoiceList, Dialog, ErrorText, TextField } from "@oikome/ui";
import type { SavedFilter } from "@oikome/client";
import { asSentence, useAction, useClient, useLoad } from "./data";
import { suggestFilterName } from "./filters";
import { strings } from "./strings";

const s = strings.filters;
const keyOf = (name: string) => name.toLowerCase();

/** Save the collection filter of a folder as a collection of its own. */
export function SaveFilterDialog(props: {
  source: string;
  folder: string;
  tags: string[];
  favorite: boolean;
  count: number;
  onClose: () => void;
  onSaved: (saved: SavedFilter) => void;
}) {
  return <FilterDialog mode="save" {...props} />;
}

/** Change the conditions of a saved filter, keeping its name and source. */
export function EditFilterDialog({
  filter,
  onClose,
  onSaved,
}: {
  filter: SavedFilter;
  onClose: () => void;
  onSaved: (saved: SavedFilter) => void;
}) {
  return <FilterDialog mode="edit" filter={filter} onClose={onClose} onSaved={onSaved} />;
}

type FilterDialogProps =
  | {
      mode: "save";
      source: string;
      folder: string;
      tags: string[];
      favorite: boolean;
      count: number;
      onClose: () => void;
      onSaved: (saved: SavedFilter) => void;
    }
  | {
      mode: "edit";
      filter: SavedFilter;
      onClose: () => void;
      onSaved: (saved: SavedFilter) => void;
    };

function FilterDialog(props: FilterDialogProps) {
  const client = useClient();
  const save = useAction();
  const formId = useId();
  const { onClose, onSaved } = props;
  const count = props.mode === "save" ? props.count : undefined;
  const existing = props.mode === "edit" ? props.filter : undefined;
  const source = props.mode === "edit" ? props.filter.source : props.source;
  const folder = props.mode === "edit" ? (props.filter.folder ?? "") : props.folder;
  const initialTags = props.mode === "edit" ? props.filter.tags : props.tags;
  const initialFavorite = props.mode === "edit" ? props.filter.favorite : props.favorite;
  const initialUpdated = props.mode === "edit" ? props.filter.updated : true;
  const [name, setName] = useState(() =>
    props.mode === "edit" ? props.filter.name : suggestFilterName(source, initialTags, initialFavorite),
  );
  const [tags, setTags] = useState(() => [...initialTags]);
  const [favorite, setFavorite] = useState(initialFavorite);
  const [how, setHow] = useState<"updated" | "files">(initialUpdated ? "updated" : "files");
  const [fresh, setFresh] = useState("");
  const [added, setAdded] = useState<string[]>([]);
  const [problem, setProblem] = useState<string>();
  const known = useLoad(() => client.listTags(), []);

  const names = new Map<string, string>();
  for (const tag of known.data ?? []) names.set(keyOf(tag.name), tag.name);
  for (const tag of [...initialTags, ...tags, ...added]) {
    if (!names.has(keyOf(tag))) names.set(keyOf(tag), tag);
  }
  const options = [...names.values()].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  const addTag = () => {
    const raw = fresh.trim();
    if (!raw) {
      setProblem(strings.common.nameRequired);
      return;
    }
    const key = keyOf(raw);
    const canonical = names.get(key) ?? raw;
    if (!names.has(key)) setAdded((current) => [...current, raw]);
    setTags((current) => (current.some((tag) => keyOf(tag) === key) ? current : [...current, canonical]));
    setFresh("");
    setProblem(undefined);
    save.clear();
  };

  return (
    <Dialog
      title={existing ? s.edit : s.saveTitle}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button type="submit" form={formId} variant="primary" disabled={save.busy}>
            {strings.common.save}
          </Button>
        </>
      }
    >
      <form
        id={formId}
        className="screen-form"
        onSubmit={async (event) => {
          event.preventDefault();
          if (!existing) {
            const trimmed = name.trim();
            if (!trimmed) {
              setProblem(strings.common.nameRequired);
              return;
            }
            if (Array.from(trimmed).length > 64 || /[\u0000-\u001f\u007f-\u009f]/.test(trimmed)) {
              setProblem(s.nameRule);
              return;
            }
          }
          setProblem(undefined);
          const chosen = [...tags].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
          const saved = await save.run(
            () =>
              existing
                ? client.updateFilter({
                    name: existing.name,
                    tags: chosen,
                    favorite,
                    kind: existing.kind,
                    updated: how === "updated",
                  })
                : client.saveFilter({
                    name: name.trim(),
                    source,
                    ...(folder ? { folder } : {}),
                    tags: chosen,
                    favorite,
                    updated: how === "updated",
                  }),
            (error) => (error.code === "conflict" || error.code === "invalid" ? asSentence(error) : undefined),
          );
          if (saved) onSaved(saved);
        }}
      >
        <TextField
          label={s.nameLabel}
          name="filter-name"
          value={name}
          onChange={(value) => {
            setName(value);
            setProblem(undefined);
            save.clear();
          }}
          error={problem}
          autoFocus={!existing}
          selectOnFocus={!existing}
          readOnly={Boolean(existing)}
        />
        {existing && (
          <>
            <span className="oik-label">{strings.tags.title}</span>
            {known.error && <ErrorText>{known.error}</ErrorText>}
            {options.length === 0 ? (
              <p className="screen-help">{strings.tags.noTags}</p>
            ) : (
              <div className="screen-tag-edit-list">
                {options.map((tag) => (
                  <Checkbox
                    key={keyOf(tag)}
                    label={`#${tag}`}
                    checked={tags.some((chosen) => keyOf(chosen) === keyOf(tag))}
                    onChange={(checked) => {
                      setTags((current) =>
                        checked
                          ? current.some((chosen) => keyOf(chosen) === keyOf(tag))
                            ? current
                            : [...current, tag]
                          : current.filter((chosen) => keyOf(chosen) !== keyOf(tag)),
                      );
                      save.clear();
                    }}
                  />
                ))}
              </div>
            )}
            <div
              className="screen-inline-form"
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                event.preventDefault();
                addTag();
              }}
            >
              <TextField
                label={strings.tags.addTag}
                name="filter-tag"
                value={fresh}
                onChange={(value) => {
                  setFresh(value);
                  setProblem(undefined);
                  save.clear();
                }}
                autoFocus
              />
              <Button type="button" icon="plus" disabled={!fresh.trim()} onClick={addTag}>
                {strings.tags.add}
              </Button>
            </div>
            <Checkbox
              label={strings.tags.favoritesOnly}
              checked={favorite}
              onChange={(checked) => {
                setFavorite(checked);
                save.clear();
              }}
            />
          </>
        )}
        <ChoiceList
          label={s.modeLabel}
          name="filter-mode"
          value={how}
          onChange={(value) => {
            setHow(value as "updated" | "files");
            save.clear();
          }}
          choices={[
            { value: "updated", title: s.keepUpdated, meta: s.keepUpdatedBody },
            {
              value: "files",
              title: s.onlyTheseFiles,
              meta: existing && !existing.updated ? s.fixedFilesBody : s.onlyTheseFilesBody,
            },
          ]}
        />
        {count !== undefined && <p className="screen-help">{s.nothingCopied(count)}</p>}
        {save.error && <ErrorText>{save.error}</ErrorText>}
      </form>
    </Dialog>
  );
}
