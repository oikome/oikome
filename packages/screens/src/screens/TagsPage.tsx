// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Every tag: its name, how many files and collections carry it, and a way
// to rename, merge or delete it.

import { useState } from "react";
import { ErrorText, Icon, Menu } from "@oikome/ui";
import type { TagSummary } from "@oikome/client";
import { useCapabilities, useClient, useLoad } from "../data";
import { ScreenHeader } from "../parts";
import { Link, navigate } from "../router";
import { strings } from "../strings";
import { DeleteTagDialog, RenameTagDialog } from "../tag-dialogs";
import { tagPath } from "../tags";

const s = strings.tags;

export function TagsPage() {
  const client = useClient();
  const capabilities = useCapabilities();
  const tags = useLoad(() => client.listTags(), []);
  const [renaming, setRenaming] = useState<TagSummary>();
  const [deleting, setDeleting] = useState<TagSummary>();
  const list = tags.data ?? [];

  return (
    <>
      <Link to="/collections" className="screen-home-back">
        <Icon name="back" />
        <span>{s.back}</span>
      </Link>
      <ScreenHeader title={s.title} lede={tags.data && list.length > 0 ? s.count(list.length) : undefined} />
      {tags.error && <ErrorText>{tags.error}</ErrorText>}
      {!tags.data && !tags.error && <div className="screen-page-skeleton oik-skel" aria-hidden="true" />}
      {tags.data && list.length === 0 && <p className="screen-none">{s.noTags}</p>}
      {list.length > 0 && (
        <div className="screen-table-card oik-table-wrap">
          <table className="oik-table screen-rows-table">
            <thead>
              <tr>
                <th scope="col">{s.colName}</th>
                <th scope="col" className="oik-num">
                  {s.colFiles}
                </th>
                <th scope="col" className="oik-num">
                  {s.colCollections}
                </th>
                {!capabilities.readOnly && (
                  <th scope="col" className="screen-tags-actions">
                    <span className="oik-visually-hidden">{s.colActions}</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {list.map((tag) => (
                <tr
                  key={tag.name}
                  className="screen-rows-table__row"
                  onClick={(e) => {
                    if (!(e.target as HTMLElement).closest("a, button")) navigate(tagPath(tag.name));
                  }}
                >
                  <td>
                    <span className="screen-rows-table__name">
                      <Icon name="tag" />
                      <Link to={tagPath(tag.name)} className="screen-rows-table__link">
                        <span translate="no">{tag.name}</span>
                      </Link>
                    </span>
                  </td>
                  <td className="oik-num">{tag.files}</td>
                  <td className="oik-num">{tag.collections}</td>
                  {!capabilities.readOnly && (
                    <td className="screen-tags-actions">
                      <Menu
                        label={strings.common.moreActions(tag.name)}
                        items={[
                          { label: s.rename, onSelect: () => setRenaming(tag) },
                          { label: s.delete, destructive: true, onSelect: () => setDeleting(tag) },
                        ]}
                      />
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {renaming && (
        <RenameTagDialog
          tag={renaming}
          tags={list}
          onClose={() => setRenaming(undefined)}
          onDone={() => {
            setRenaming(undefined);
            tags.reload();
          }}
        />
      )}
      {deleting && (
        <DeleteTagDialog
          tag={deleting}
          onClose={() => setDeleting(undefined)}
          onDone={() => {
            setDeleting(undefined);
            tags.reload();
          }}
        />
      )}
    </>
  );
}
