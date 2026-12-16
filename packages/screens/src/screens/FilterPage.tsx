// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// A saved filter collection: the files it holds now, or the ones it kept
// when it was saved.

import { useEffect, useState } from "react";
import { Button, Card, ConfirmDialog, EmptyState, Icon } from "@oikome/ui";
import type { TaggedFile } from "@oikome/client";
import { FileArt } from "../FileArt";
import { useAction, useCapabilities, useClient, useLoad } from "../data";
import { EditFilterDialog } from "../filter-dialogs";
import { filterConditions } from "../filters";
import { itemPath } from "../item";
import { Link, navigate, plainClick } from "../router";
import { strings } from "../strings";
import { FavoriteMark, TagChips } from "../tags";
import { FileView } from "../viewer";
import { ScreenHeader } from "../parts";

const s = strings.filters;

export function FilterPage({ name }: { name: string }) {
  const client = useClient();
  const capabilities = useCapabilities();
  const [version, setVersion] = useState(0);
  const [opened, setOpened] = useState<TaggedFile>();
  const [deleting, setDeleting] = useState(false);
  const [editing, setEditing] = useState(false);
  const page = useLoad(() => client.listFilterFiles({ name }), [name, version]);
  const remove = useAction();
  useEffect(() => setOpened(undefined), [name]);

  const filter = page.data?.filter;
  const files = page.data?.files ?? [];
  const refresh = () => setVersion((current) => current + 1);
  const openedAt = opened ? files.findIndex((item) => item.space === opened.space && item.file.path === opened.file.path) : -1;
  const current = openedAt >= 0 ? files[openedAt] : opened;
  const nav = opened && openedAt >= 0
    ? {
        position: openedAt + 1,
        total: files.length,
        previous: openedAt > 0 ? () => setOpened(files[openedAt - 1]) : undefined,
        next: openedAt < files.length - 1 ? () => setOpened(files[openedAt + 1]) : undefined,
      }
    : undefined;

  if (page.error) {
    return (
      <>
        <Link to="/collections" className="screen-home-back">
          <Icon name="back" />
          <span>{strings.nav.collections}</span>
        </Link>
        <Card>
          <EmptyState title={page.error} action={<Link to="/collections">{strings.nav.collections}</Link>} />
        </Card>
      </>
    );
  }
  if (!page.data || !filter) return <div className="screen-page-skeleton oik-skel" aria-hidden="true" />;

  const conditions = filterConditions(filter);
  return (
    <>
      <Link to="/collections" className="screen-home-back">
        <Icon name="back" />
        <span>{strings.nav.collections}</span>
      </Link>
      <ScreenHeader
        title={<span translate="no">{filter.name}</span>}
        label={s.badge}
        labelAsIs
        lede={
          <span>
            {s.from}{" "}
            <Link to={`/collections/${encodeURIComponent(filter.source)}`}>
              <span translate="no">{filter.source}</span>
            </Link>
            {conditions.map((condition, index) => (
              <span key={`${condition}\u0000${index}`}> · {condition}</span>
            ))}
            {" · "}
            {strings.collections.folderFiles(files.length)}
          </span>
        }
      >
        {!capabilities.readOnly && (
          <>
            <Button variant="quiet" onClick={() => setEditing(true)}>
              {s.edit}
            </Button>
            <Button variant="quiet" onClick={() => setDeleting(true)}>
              {s.delete}
            </Button>
          </>
        )}
      </ScreenHeader>
      {files.length === 0 ? (
        <p className="screen-none">{s.noFiles}</p>
      ) : (
        <ul className="screen-ftiles" aria-label={s.badge}>
          {files.map((item) => {
            const { space, file } = item;
            const href = itemPath({ collection: space, table: "files", key: [file.path] });
            return (
              <li key={`${space}\u0000${file.path}`}>
                <a
                  className="screen-ftile"
                  href={href}
                  onClick={(event) => {
                    if (!plainClick(event)) return;
                    event.preventDefault();
                    setOpened(item);
                  }}
                >
                  <FileArt
                    file={file}
                    image={file.thumbnail ? client.fileUrl("thumb", { space, path: file.path }) : undefined}
                    source={client.fileUrl("original", { space, path: file.path })}
                  />
                  <span className="screen-ftile__heading">
                    <span className="screen-ftile__name" translate="no" title={file.name}>
                      {file.name}
                    </span>
                    <FavoriteMark favorite={file.favorite} />
                  </span>
                  <span className="screen-ftile__meta" translate="no" title={space}>
                    {space}
                  </span>
                  <TagChips fit tags={file.tags} />
                </a>
              </li>
            );
          })}
        </ul>
      )}
      {current && (
        <FileView
          space={current.space}
          path={current.file.path}
          file={current.file}
          facts={{ cameFrom: <span translate="no">{filter.name}</span> }}
          placeLabel=""
          local={false}
          nav={nav}
          onChanged={refresh}
          onClose={() => setOpened(undefined)}
        />
      )}
      {editing && (
        <EditFilterDialog
          filter={filter}
          onClose={() => setEditing(false)}
          onSaved={() => {
            setEditing(false);
            refresh();
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={s.deleteTitle(filter.name)}
          body={s.deleteBody}
          confirmLabel={s.delete}
          cancelLabel={strings.common.cancel}
          busy={remove.busy}
          error={remove.error}
          onCancel={() => {
            setDeleting(false);
            remove.clear();
          }}
          onConfirm={async () => {
            const done = await remove.run(() => client.deleteFilter({ name }));
            if (done !== undefined) navigate("/collections", { replace: true });
          }}
        />
      )}
    </>
  );
}
