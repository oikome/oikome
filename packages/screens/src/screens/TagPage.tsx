// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// One tag's page: every file that carries it, across collections.

import { useEffect, useState } from "react";
import { Card, EmptyState, ErrorText, Icon, Menu } from "@oikome/ui";
import type { TaggedFile, TagSummary } from "@oikome/client";
import { FileArt } from "../FileArt";
import { useCapabilities, useClient, useLoad } from "../data";
import { itemPath } from "../item";
import { Link, navigate, plainClick } from "../router";
import { strings } from "../strings";
import { DeleteTagDialog, RenameTagDialog } from "../tag-dialogs";
import { FavoriteMark, TagChips, tagPath } from "../tags";
import { FileView } from "../viewer";
import { ScreenHeader } from "../parts";

const s = strings.tags;

export function TagPage({ name }: { name: string }) {
  const client = useClient();
  const capabilities = useCapabilities();
  const [version, setVersion] = useState(0);
  const [opened, setOpened] = useState<TaggedFile>();
  const [renaming, setRenaming] = useState<TagSummary>();
  const [deleting, setDeleting] = useState<TagSummary>();
  const page = useLoad(() => client.listTagFiles({ name }), [name, version]);
  const allTags = useLoad(() => client.listTags(), [name, version]);
  useEffect(() => setOpened(undefined), [name]);

  const tag = page.data?.tag;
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
          <span>{s.back}</span>
        </Link>
        <Card>
          <EmptyState title={page.error} action={<Link to="/collections">{strings.nav.collections}</Link>} />
        </Card>
      </>
    );
  }
  if (!page.data) return <div className="screen-page-skeleton oik-skel" aria-hidden="true" />;

  return (
    <>
      <Link to="/collections" className="screen-home-back">
        <Icon name="back" />
        <span>{s.back}</span>
      </Link>
      <ScreenHeader
        title={<span translate="no">#{page.data.tag.name}</span>}
        label={s.title}
        labelAsIs
        lede={s.counts(page.data.tag.files, page.data.tag.collections)}
      >
        {tag && !capabilities.readOnly && (
          <Menu
            label={strings.common.moreActions(`#${tag.name}`)}
            items={[
              { label: s.rename, onSelect: () => setRenaming(tag) },
              { label: s.delete, destructive: true, onSelect: () => setDeleting(tag) },
            ]}
          />
        )}
      </ScreenHeader>
      {page.error && <ErrorText>{page.error}</ErrorText>}
      {files.length === 0 ? (
        <p className="screen-none">{s.noFiles(page.data.tag.name)}</p>
      ) : (
        <ul className="screen-ftiles" aria-label={s.title}>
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
          facts={{ cameFrom: <span translate="no">#{name}</span> }}
          placeLabel=""
          local={false}
          nav={nav}
          onChanged={() => {
            refresh();
            allTags.reload();
          }}
          onClose={() => setOpened(undefined)}
        />
      )}
      {renaming && (
        <RenameTagDialog
          tag={renaming}
          tags={allTags.data ?? [renaming]}
          onClose={() => setRenaming(undefined)}
          onDone={(next) => {
            setRenaming(undefined);
            navigate(tagPath(next), { replace: true });
          }}
        />
      )}
      {deleting && (
        <DeleteTagDialog
          tag={deleting}
          onClose={() => setDeleting(undefined)}
          onDone={() => navigate("/collections", { replace: true })}
        />
      )}
    </>
  );
}
