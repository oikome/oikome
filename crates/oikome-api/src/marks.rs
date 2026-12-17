// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! The owner's tags and favorites for files: a mark is kept in the node's
//! own `marks.sqlite`, apart from the rebuildable in-place index. The same
//! marks serve every file kind.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oikome_node::inplace;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    Api, ApiError, Caller, EditTags, Empty, FileRef, OrganizingSummary, OrganizingUndone,
    RenameTag, SetFavorite, TagName, TagPage, TagSummary, TaggedFile, UndoAssistantOrganizing,
};

const MARKS_FILE: &str = "marks.sqlite";
const MAX_TAG_CHARS: usize = 64;

const SCHEMA: &str = "
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS tags(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  key TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS file_tags(
  space TEXT NOT NULL,
  path TEXT NOT NULL,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  added_ms INTEGER NOT NULL,
  by TEXT,
  PRIMARY KEY(space, path, tag_id)
);
CREATE INDEX IF NOT EXISTS file_tags_tag ON file_tags(tag_id);
CREATE TABLE IF NOT EXISTS xmp_tags(
  space TEXT NOT NULL,
  path TEXT NOT NULL,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  PRIMARY KEY(space, path, tag_id)
);
CREATE INDEX IF NOT EXISTS xmp_tags_tag ON xmp_tags(tag_id);
CREATE TABLE IF NOT EXISTS favorites(
  space TEXT NOT NULL,
  path TEXT NOT NULL,
  added_ms INTEGER NOT NULL,
  by TEXT,
  PRIMARY KEY(space, path)
);
CREATE TABLE IF NOT EXISTS organize_batches(
  id INTEGER PRIMARY KEY,
  assistant_did TEXT NOT NULL,
  space TEXT NOT NULL,
  minute INTEGER NOT NULL,
  at_ms INTEGER NOT NULL,
  undone_ms INTEGER
);
CREATE INDEX IF NOT EXISTS organize_batches_run
  ON organize_batches(assistant_did, space, minute);
CREATE TABLE IF NOT EXISTS organize_items(
  batch_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  before_tags TEXT NOT NULL,
  after_tags TEXT NOT NULL,
  before_favorite INTEGER NOT NULL,
  after_favorite INTEGER NOT NULL,
  PRIMARY KEY(batch_id, path)
);
CREATE TABLE IF NOT EXISTS organize_filters(
  batch_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  created TEXT NOT NULL,
  PRIMARY KEY(batch_id, name)
);
";

fn sql(e: rusqlite::Error) -> ApiError {
    ApiError::internal(e)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn clean_path(path: &str) -> Result<String, ApiError> {
    let path = path.trim_matches('/');
    if path.is_empty() || !inplace::is_path_within(path) {
        return Err(ApiError::invalid(format!("{path} is not a file in it")));
    }
    Ok(path.to_string())
}

/// A tag's lowercase key, and the name as typed. Tags compare without case.
fn clean_tag(name: &str) -> Result<(String, String), ApiError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::invalid("a tag needs a name"));
    }
    if name.chars().count() > MAX_TAG_CHARS {
        return Err(ApiError::invalid(format!(
            "a tag is at most {MAX_TAG_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(ApiError::invalid("a tag has a control character"));
    }
    Ok((name.to_lowercase(), name.to_string()))
}

fn tags_text(tags: &[String]) -> String {
    serde_json::to_string(tags).unwrap_or_else(|_| "[]".to_string())
}

fn read_tags(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

fn effective_tags_on(conn: &Connection, space: &str, path: &str) -> Result<Vec<String>, ApiError> {
    let mut stmt = conn
        .prepare(
            "SELECT t.name FROM (\
               SELECT tag_id FROM file_tags WHERE space = ?1 AND path = ?2 \
               UNION SELECT tag_id FROM xmp_tags WHERE space = ?1 AND path = ?2 \
             ) a JOIN tags t ON t.id = a.tag_id ORDER BY t.name COLLATE NOCASE",
        )
        .map_err(sql)?;
    let rows = stmt
        .query_map(params![space, path], |r| r.get::<_, String>(0))
        .map_err(sql)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sql)
}

fn favorite_on(conn: &Connection, space: &str, path: &str) -> Result<bool, ApiError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM favorites WHERE space = ?1 AND path = ?2",
            params![space, path],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?;
    Ok(found.is_some())
}

fn snapshot_on(
    conn: &Connection,
    space: &str,
    path: &str,
) -> Result<(Vec<String>, bool), ApiError> {
    Ok((
        effective_tags_on(conn, space, path)?,
        favorite_on(conn, space, path)?,
    ))
}

/// The open batch for `did`, `space` and the minute of `at_ms`, made when
/// there is none.
fn organize_batch_on(
    conn: &Connection,
    did: &str,
    space: &str,
    at_ms: u64,
) -> Result<i64, ApiError> {
    let minute = (at_ms / 60_000) as i64;
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM organize_batches WHERE assistant_did = ?1 AND space = ?2 \
             AND minute = ?3 AND undone_ms IS NULL ORDER BY id DESC LIMIT 1",
            params![did, space, minute],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?;
    if let Some(id) = existing {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO organize_batches (assistant_did, space, minute, at_ms) \
         VALUES (?1, ?2, ?3, ?4)",
        params![did, space, minute, at_ms as i64],
    )
    .map_err(sql)?;
    Ok(conn.last_insert_rowid())
}

/// Keep the state before the first change of `path` in the batch.
fn organize_before(conn: &Connection, batch: i64, space: &str, path: &str) -> Result<(), ApiError> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM organize_items WHERE batch_id = ?1 AND path = ?2)",
            params![batch, path],
            |r| r.get(0),
        )
        .map_err(sql)?;
    if exists {
        return Ok(());
    }
    let (tags, favorite) = snapshot_on(conn, space, path)?;
    let text = tags_text(&tags);
    conn.execute(
        "INSERT INTO organize_items (batch_id, path, before_tags, after_tags, \
         before_favorite, after_favorite) VALUES (?1, ?2, ?3, ?3, ?4, ?4)",
        params![batch, path, text, i64::from(favorite)],
    )
    .map_err(sql)?;
    Ok(())
}

/// Keep the state right after this change of `path`.
fn organize_after(conn: &Connection, batch: i64, space: &str, path: &str) -> Result<(), ApiError> {
    let (tags, favorite) = snapshot_on(conn, space, path)?;
    conn.execute(
        "UPDATE organize_items SET after_tags = ?3, after_favorite = ?4 \
         WHERE batch_id = ?1 AND path = ?2",
        params![batch, path, tags_text(&tags), i64::from(favorite)],
    )
    .map_err(sql)?;
    Ok(())
}

/// Add and remove tags in one transaction; `by` says who did it.
fn apply_tag_change(
    conn: &Connection,
    space: &str,
    paths: &BTreeSet<String>,
    add: &[(String, String)],
    remove: &[String],
    by: Option<&str>,
    timestamp: i64,
) -> Result<(), ApiError> {
    for (key, name) in add {
        let existing: Option<i64> = conn
            .query_row("SELECT id FROM tags WHERE key = ?1", [key], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .map_err(sql)?;
        let id = match existing {
            Some(id) => id,
            None => {
                conn.execute(
                    "INSERT INTO tags (name, key) VALUES (?1, ?2)",
                    params![name, key],
                )
                .map_err(sql)?;
                conn.last_insert_rowid()
            }
        };
        for path in paths {
            conn.execute(
                "INSERT OR IGNORE INTO file_tags (space, path, tag_id, added_ms, by) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![space, path, id, timestamp, by],
            )
            .map_err(sql)?;
        }
    }
    for key in remove {
        if let Some(id) = conn
            .query_row("SELECT id FROM tags WHERE key = ?1", [key], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .map_err(sql)?
        {
            for path in paths {
                conn.execute(
                    "DELETE FROM file_tags WHERE space = ?1 AND path = ?2 AND tag_id = ?3",
                    params![space, path, id],
                )
                .map_err(sql)?;
                conn.execute(
                    "DELETE FROM xmp_tags WHERE space = ?1 AND path = ?2 AND tag_id = ?3",
                    params![space, path, id],
                )
                .map_err(sql)?;
            }
        }
    }
    conn.execute(
        "DELETE FROM tags WHERE NOT EXISTS (SELECT 1 FROM file_tags WHERE tag_id = tags.id) \
         AND NOT EXISTS (SELECT 1 FROM xmp_tags WHERE tag_id = tags.id)",
        [],
    )
    .map_err(sql)?;
    Ok(())
}

fn apply_favorite_change(
    conn: &Connection,
    space: &str,
    paths: &BTreeSet<String>,
    favorite: bool,
    by: Option<&str>,
    timestamp: i64,
) -> Result<(), ApiError> {
    for path in paths {
        if favorite {
            conn.execute(
                "INSERT OR IGNORE INTO favorites (space, path, added_ms, by) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![space, path, timestamp, by],
            )
            .map_err(sql)?;
        } else {
            conn.execute(
                "DELETE FROM favorites WHERE space = ?1 AND path = ?2",
                params![space, path],
            )
            .map_err(sql)?;
        }
    }
    Ok(())
}

/// One tags request, cleaned: its files and the tags to add and remove.
struct TagEdit {
    paths: BTreeSet<String>,
    add: Vec<(String, String)>,
    remove: Vec<String>,
}

struct Marks {
    conn: Connection,
}

impl Marks {
    fn open(dir: &Path) -> Result<Self, ApiError> {
        std::fs::create_dir_all(dir).map_err(ApiError::internal)?;
        let conn = Connection::open(dir.join(MARKS_FILE)).map_err(sql)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(sql)?;
        conn.execute_batch(SCHEMA).map_err(sql)?;
        Ok(Self { conn })
    }

    fn summaries(&self) -> Result<Vec<TagSummary>, ApiError> {
        let mut stmt = self
            .conn
            .prepare(
                "WITH all_tags AS (\
                   SELECT space, path, tag_id FROM file_tags \
                   UNION SELECT space, path, tag_id FROM xmp_tags \
                 ) \
                 SELECT t.name, COUNT(a.path), COUNT(DISTINCT a.space) \
                 FROM tags t JOIN all_tags a ON a.tag_id = t.id \
                 GROUP BY t.id ORDER BY COUNT(a.path) DESC, t.name COLLATE NOCASE",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TagSummary {
                    name: r.get(0)?,
                    files: r.get::<_, i64>(1)? as u64,
                    collections: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(sql)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql)
    }

    fn tag_id(&self, key: &str) -> Result<Option<i64>, ApiError> {
        self.conn
            .query_row("SELECT id FROM tags WHERE key = ?1", [key], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .map_err(sql)
    }

    fn summary_of(&self, name: &str) -> Result<Option<TagSummary>, ApiError> {
        self.conn
            .query_row(
                "WITH all_tags AS (\
                   SELECT space, path, tag_id FROM file_tags \
                   UNION SELECT space, path, tag_id FROM xmp_tags \
                 ) \
                 SELECT t.name, COUNT(a.path), COUNT(DISTINCT a.space) \
                 FROM tags t JOIN all_tags a ON a.tag_id = t.id \
                 WHERE t.key = ?1 GROUP BY t.id",
                [name.to_lowercase()],
                |r| {
                    Ok(TagSummary {
                        name: r.get(0)?,
                        files: r.get::<_, i64>(1)? as u64,
                        collections: r.get::<_, i64>(2)? as u64,
                    })
                },
            )
            .optional()
            .map_err(sql)
    }

    fn tags_by_path(&self, space: &str) -> Result<HashMap<String, Vec<String>>, ApiError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT a.path, t.name FROM (\
                   SELECT path, tag_id FROM file_tags WHERE space = ?1 \
                   UNION SELECT path, tag_id FROM xmp_tags WHERE space = ?1 \
                 ) a JOIN tags t ON t.id = a.tag_id ORDER BY t.name COLLATE NOCASE",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map([space], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(sql)?;
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for row in rows {
            let (path, name) = row.map_err(sql)?;
            out.entry(path).or_default().push(name);
        }
        Ok(out)
    }

    fn favorites(&self, space: &str) -> Result<HashSet<String>, ApiError> {
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM favorites WHERE space = ?1")
            .map_err(sql)?;
        let rows = stmt
            .query_map([space], |r| r.get::<_, String>(0))
            .map_err(sql)?;
        rows.collect::<Result<HashSet<_>, _>>().map_err(sql)
    }

    fn set_xmp_tags(&mut self, space: &str, path: &str, tags: &[String]) -> Result<(), ApiError> {
        let tx = self.conn.transaction().map_err(sql)?;
        tx.execute(
            "DELETE FROM xmp_tags WHERE space = ?1 AND path = ?2",
            params![space, path],
        )
        .map_err(sql)?;
        for raw in tags {
            let (key, name) = clean_tag(raw)?;
            let existing: Option<i64> = tx
                .query_row("SELECT id FROM tags WHERE key = ?1", [&key], |r| r.get(0))
                .optional()
                .map_err(sql)?;
            let id = match existing {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO tags (name, key) VALUES (?1, ?2)",
                        params![name, key],
                    )
                    .map_err(sql)?;
                    tx.last_insert_rowid()
                }
            };
            tx.execute(
                "INSERT OR IGNORE INTO xmp_tags (space, path, tag_id) VALUES (?1, ?2, ?3)",
                params![space, path, id],
            )
            .map_err(sql)?;
        }
        tx.execute(
            "DELETE FROM tags WHERE NOT EXISTS (SELECT 1 FROM file_tags WHERE tag_id = tags.id) \
             AND NOT EXISTS (SELECT 1 FROM xmp_tags WHERE tag_id = tags.id)",
            [],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(())
    }

    fn all_tagged_paths(&self, space: &str) -> Result<Vec<String>, ApiError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path FROM file_tags WHERE space = ?1 \
                 UNION SELECT path FROM xmp_tags WHERE space = ?1",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map([space], |r| r.get::<_, String>(0))
            .map_err(sql)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql)
    }

    fn effective_tags(&self, space: &str, path: &str) -> Result<Vec<String>, ApiError> {
        effective_tags_on(&self.conn, space, path)
    }
}

impl Api {
    fn marks(&self) -> Result<Marks, ApiError> {
        Marks::open(&self.catalog.oikome_dir())
    }

    /// The owner's tags: each with its file and collection counts.
    pub async fn list_tags(&self, caller: &Caller, _: Empty) -> Result<Vec<TagSummary>, ApiError> {
        caller.require_read()?;
        self.marks()?.summaries()
    }

    /// Every file carrying a tag, across collections.
    pub async fn list_tag_files(&self, caller: &Caller, req: TagName) -> Result<TagPage, ApiError> {
        caller.require_read()?;
        let (summary, pairs) = {
            let marks = self.marks()?;
            let Some(summary) = marks.summary_of(req.name.trim())? else {
                return Err(ApiError::not_found(format!("there is no tag {}", req.name)));
            };
            let Some(id) = marks.tag_id(&req.name.trim().to_lowercase())? else {
                return Err(ApiError::not_found(format!("there is no tag {}", req.name)));
            };
            let mut stmt = marks
                .conn
                .prepare(
                    "SELECT space, path FROM file_tags WHERE tag_id = ?1 \
                     UNION SELECT space, path FROM xmp_tags WHERE tag_id = ?1 \
                     ORDER BY space, path",
                )
                .map_err(sql)?;
            let rows = stmt
                .query_map([id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(sql)?;
            let mut pairs = Vec::new();
            for row in rows {
                pairs.push(row.map_err(sql)?);
            }
            (summary, pairs)
        };
        let mut files = Vec::new();
        for (space, path) in pairs {
            match self
                .read_file(
                    caller,
                    FileRef {
                        space: space.clone(),
                        path,
                    },
                )
                .await
            {
                Ok(file) => files.push(TaggedFile { space, file }),
                Err(ApiError {
                    code: crate::ErrorCode::NotFound,
                    ..
                }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(TagPage {
            tag: summary,
            files,
        })
    }

    /// Check one tags request: its collection, files and tags, cleaned.
    fn clean_tag_edit(&self, req: &EditTags) -> Result<TagEdit, ApiError> {
        self.catalog.get_space(&req.space)?;
        if req.paths.is_empty() {
            return Err(ApiError::invalid("choose at least one file"));
        }
        let paths: BTreeSet<String> = req
            .paths
            .iter()
            .map(|p| clean_path(p))
            .collect::<Result<_, _>>()?;
        let mut add: Vec<(String, String)> = Vec::new();
        for raw in &req.add {
            let (key, name) = clean_tag(raw)?;
            if !add.iter().any(|(k, _)| *k == key) {
                add.push((key, name));
            }
        }
        let mut remove: Vec<String> = Vec::new();
        for raw in &req.remove {
            let (key, _) = clean_tag(raw)?;
            if !remove.contains(&key) {
                remove.push(key);
            }
        }
        Ok(TagEdit { paths, add, remove })
    }

    /// Add and remove tags on some files of one collection. A tag that
    /// already exists keeps its first spelling; its key is without case.
    pub async fn edit_tags(&self, caller: &Caller, req: EditTags) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let TagEdit { paths, add, remove } = self.clean_tag_edit(&req)?;
        let mut marks = self.marks()?;
        let tx = marks.conn.transaction().map_err(sql)?;
        apply_tag_change(
            &tx,
            &req.space,
            &paths,
            &add,
            &remove,
            None,
            now_ms() as i64,
        )?;
        tx.commit().map_err(sql)?;
        let edited: Vec<String> = paths.iter().cloned().collect();
        self.write_xmp_for_paths(&req.space, &edited)?;
        Ok(Empty {})
    }

    fn favorite_paths(&self, req: &SetFavorite) -> Result<BTreeSet<String>, ApiError> {
        self.catalog.get_space(&req.space)?;
        if req.paths.is_empty() {
            return Err(ApiError::invalid("choose at least one file"));
        }
        req.paths.iter().map(|p| clean_path(p)).collect()
    }

    /// Mark files as favorites, or take the mark away.
    pub async fn set_favorite(&self, caller: &Caller, req: SetFavorite) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let paths = self.favorite_paths(&req)?;
        let mut marks = self.marks()?;
        let tx = marks.conn.transaction().map_err(sql)?;
        apply_favorite_change(&tx, &req.space, &paths, req.favorite, None, now_ms() as i64)?;
        tx.commit().map_err(sql)?;
        Ok(Empty {})
    }

    /// An assistant's tags and favorites on a collection it may organize;
    /// the change and the batch's before and after states in one transaction.
    pub(crate) async fn organize_tags_as(
        &self,
        did: &str,
        req: &EditTags,
        at_ms: u64,
    ) -> Result<(), ApiError> {
        let TagEdit { paths, add, remove } = self.clean_tag_edit(req)?;
        let mut marks = self.marks()?;
        let tx = marks.conn.transaction().map_err(sql)?;
        let batch = organize_batch_on(&tx, did, &req.space, at_ms)?;
        for path in &paths {
            organize_before(&tx, batch, &req.space, path)?;
        }
        apply_tag_change(
            &tx,
            &req.space,
            &paths,
            &add,
            &remove,
            Some(did),
            at_ms as i64,
        )?;
        for path in &paths {
            organize_after(&tx, batch, &req.space, path)?;
        }
        tx.commit().map_err(sql)?;
        let edited: Vec<String> = paths.iter().cloned().collect();
        self.write_xmp_for_paths(&req.space, &edited)?;
        Ok(())
    }

    /// An assistant's favorites on a collection it may organize.
    pub(crate) async fn organize_favorite_as(
        &self,
        did: &str,
        req: &SetFavorite,
        at_ms: u64,
    ) -> Result<(), ApiError> {
        let paths = self.favorite_paths(req)?;
        let mut marks = self.marks()?;
        let tx = marks.conn.transaction().map_err(sql)?;
        let batch = organize_batch_on(&tx, did, &req.space, at_ms)?;
        for path in &paths {
            organize_before(&tx, batch, &req.space, path)?;
        }
        apply_favorite_change(
            &tx,
            &req.space,
            &paths,
            req.favorite,
            Some(did),
            at_ms as i64,
        )?;
        for path in &paths {
            organize_after(&tx, batch, &req.space, path)?;
        }
        tx.commit().map_err(sql)?;
        Ok(())
    }

    /// Keep the collection an assistant saved in the batch of that minute.
    pub(crate) fn note_organize_filter(
        &self,
        did: &str,
        space: &str,
        at_ms: u64,
        name: &str,
        created: &str,
    ) -> Result<(), ApiError> {
        let mut marks = self.marks()?;
        let tx = marks.conn.transaction().map_err(sql)?;
        let batch = organize_batch_on(&tx, did, space, at_ms)?;
        tx.execute(
            "INSERT OR REPLACE INTO organize_filters (batch_id, name, created) \
             VALUES (?1, ?2, ?3)",
            params![batch, name, created],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(())
    }

    /// What the assistant's batch of one minute did, for its Activity line.
    pub(crate) fn organizing_summary(
        &self,
        did: &str,
        space: &str,
        at_ms: u64,
    ) -> Option<OrganizingSummary> {
        let marks = self.marks().ok()?;
        let minute = (at_ms / 60_000) as i64;
        let (batch, undone): (i64, Option<i64>) = marks
            .conn
            .query_row(
                "SELECT id, undone_ms FROM organize_batches WHERE assistant_did = ?1 \
                 AND space = ?2 AND minute = ?3 ORDER BY id DESC LIMIT 1",
                params![did, space, minute],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()??;
        let mut files = 0u64;
        let mut tags = false;
        let mut favorites = false;
        {
            let mut stmt = marks
                .conn
                .prepare(
                    "SELECT before_tags, after_tags, before_favorite, after_favorite \
                     FROM organize_items WHERE batch_id = ?1",
                )
                .ok()?;
            let rows = stmt
                .query_map([batch], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })
                .ok()?;
            for row in rows.flatten() {
                if row.0 != row.1 || row.2 != row.3 {
                    files += 1;
                    if row.0 != row.1 {
                        tags = true;
                    }
                    if row.2 != row.3 {
                        favorites = true;
                    }
                }
            }
        }
        let filters: Vec<String> = marks
            .conn
            .prepare("SELECT name FROM organize_filters WHERE batch_id = ?1 ORDER BY name")
            .ok()?
            .query_map([batch], |r| r.get(0))
            .ok()?
            .flatten()
            .collect();
        Some(OrganizingSummary {
            files,
            tags,
            favorites,
            filters,
            undone: undone.is_some(),
        })
    }

    /// Undo one organizing batch: put back the tags and favorites the
    /// assistant changed, skipping files changed since, and remove a saved
    /// collection still as the assistant left it.
    pub(crate) async fn undo_organizing(
        &self,
        req: &UndoAssistantOrganizing,
    ) -> Result<OrganizingUndone, ApiError> {
        self.catalog.get_space(&req.space)?;
        let minute = (req.at_ms / 60_000) as i64;
        let mut marks = self.marks()?;
        let found: Option<(i64, Option<i64>)> = marks
            .conn
            .query_row(
                "SELECT id, undone_ms FROM organize_batches WHERE assistant_did = ?1 \
                 AND space = ?2 AND minute = ?3 ORDER BY id DESC LIMIT 1",
                params![req.did, req.space, minute],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql)?;
        let Some((batch, undone)) = found else {
            return Err(ApiError::not_found("there is no organizing run to undo"));
        };
        if undone.is_some() {
            return Err(ApiError::new(
                crate::ErrorCode::Conflict,
                "this organizing run was undone already",
            ));
        }
        struct Item {
            path: String,
            before_tags: Vec<String>,
            after_tags: Vec<String>,
            before_favorite: bool,
            after_favorite: bool,
        }
        let items: Vec<Item> = {
            let mut stmt = marks
                .conn
                .prepare(
                    "SELECT path, before_tags, after_tags, before_favorite, after_favorite \
                     FROM organize_items WHERE batch_id = ?1 ORDER BY path",
                )
                .map_err(sql)?;
            let rows = stmt
                .query_map([batch], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(sql)?;
            let mut items = Vec::new();
            for row in rows {
                let (path, before, after, before_fav, after_fav) = row.map_err(sql)?;
                items.push(Item {
                    path,
                    before_tags: read_tags(&before),
                    after_tags: read_tags(&after),
                    before_favorite: before_fav != 0,
                    after_favorite: after_fav != 0,
                });
            }
            items
        };
        let filters: Vec<(String, String)> = {
            let mut stmt = marks
                .conn
                .prepare("SELECT name, created FROM organize_filters WHERE batch_id = ?1")
                .map_err(sql)?;
            let rows: Vec<(String, String)> = stmt
                .query_map([batch], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(sql)?;
            rows
        };
        let timestamp = now_ms() as i64;
        let mut files_changed = 0u64;
        let mut files_skipped = 0u64;
        let mut rewrote_xmp: Vec<String> = Vec::new();
        let tx = marks.conn.transaction().map_err(sql)?;
        for item in &items {
            let current_tags = effective_tags_on(&tx, &req.space, &item.path)?;
            let current_favorite = favorite_on(&tx, &req.space, &item.path)?;
            if current_tags != item.after_tags || current_favorite != item.after_favorite {
                files_skipped += 1;
                continue;
            }
            let before_keys: BTreeSet<String> =
                item.before_tags.iter().map(|t| t.to_lowercase()).collect();
            let current_keys: BTreeSet<String> =
                current_tags.iter().map(|t| t.to_lowercase()).collect();
            let mut add: Vec<(String, String)> = Vec::new();
            for name in &item.before_tags {
                let (key, clean) = clean_tag(name)?;
                if !current_keys.contains(&key) && !add.iter().any(|(k, _)| *k == key) {
                    add.push((key, clean));
                }
            }
            let mut remove: Vec<String> = Vec::new();
            for name in &current_tags {
                let (key, _) = clean_tag(name)?;
                if !before_keys.contains(&key) && !remove.contains(&key) {
                    remove.push(key);
                }
            }
            let paths = BTreeSet::from([item.path.clone()]);
            if !add.is_empty() || !remove.is_empty() {
                apply_tag_change(&tx, &req.space, &paths, &add, &remove, None, timestamp)?;
                rewrote_xmp.push(item.path.clone());
            }
            if current_favorite != item.before_favorite {
                apply_favorite_change(
                    &tx,
                    &req.space,
                    &paths,
                    item.before_favorite,
                    None,
                    timestamp,
                )?;
            }
            files_changed += 1;
        }
        tx.execute(
            "UPDATE organize_batches SET undone_ms = ?1 WHERE id = ?2",
            params![timestamp, batch],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        if !rewrote_xmp.is_empty() {
            self.write_xmp_for_paths(&req.space, &rewrote_xmp)?;
        }
        let mut filters_removed = 0u64;
        let mut filters_skipped = 0u64;
        let current = self.settings()?.saved_filters;
        let mut remove: Vec<String> = Vec::new();
        for (_, created) in &filters {
            if current
                .iter()
                .any(|f| serde_json::to_string(f).ok().as_deref() == Some(created.as_str()))
            {
                remove.push(created.clone());
            } else {
                filters_skipped += 1;
            }
        }
        if !remove.is_empty() {
            filters_removed = remove.len() as u64;
            self.update_settings(|settings| {
                settings
                    .saved_filters
                    .retain(|f| !remove.contains(&serde_json::to_string(f).unwrap_or_default()));
            })?;
        }
        Ok(OrganizingUndone {
            files_changed,
            files_skipped,
            filters_removed,
            filters_skipped,
        })
    }

    /// Rename a tag, or merge it into another tag when the new name exists.
    pub async fn rename_tag(&self, caller: &Caller, req: RenameTag) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let (from_key, _) = clean_tag(&req.from)?;
        let (to_key, to_name) = clean_tag(&req.to)?;
        let mut marks = self.marks()?;
        let tx = marks.conn.transaction().map_err(sql)?;
        let from_id: Option<i64> = tx
            .query_row("SELECT id FROM tags WHERE key = ?1", [&from_key], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .map_err(sql)?;
        let Some(from_id) = from_id else {
            return Err(ApiError::not_found(format!("there is no tag {}", req.from)));
        };
        let affected: Vec<(String, String)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT space, path FROM file_tags WHERE tag_id = ?1 \
                     UNION SELECT space, path FROM xmp_tags WHERE tag_id = ?1",
                )
                .map_err(sql)?;
            let rows = stmt
                .query_map([from_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(sql)?;
            let mut paths = Vec::new();
            for row in rows {
                paths.push(row.map_err(sql)?);
            }
            paths
        };
        let to_existing: Option<i64> = tx
            .query_row("SELECT id FROM tags WHERE key = ?1", [&to_key], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .map_err(sql)?;
        match to_existing {
            Some(to_id) if to_id != from_id => {
                tx.execute(
                    "INSERT OR IGNORE INTO file_tags (space, path, tag_id, added_ms, by) \
                     SELECT space, path, ?1, added_ms, by FROM file_tags WHERE tag_id = ?2",
                    params![to_id, from_id],
                )
                .map_err(sql)?;
                tx.execute(
                    "INSERT OR IGNORE INTO xmp_tags (space, path, tag_id) \
                     SELECT space, path, ?1 FROM xmp_tags WHERE tag_id = ?2",
                    params![to_id, from_id],
                )
                .map_err(sql)?;
                tx.execute("DELETE FROM tags WHERE id = ?1", [from_id])
                    .map_err(sql)?;
            }
            Some(_) => {
                tx.execute(
                    "UPDATE tags SET name = ?1 WHERE id = ?2",
                    params![to_name, from_id],
                )
                .map_err(sql)?;
            }
            None => {
                tx.execute(
                    "UPDATE tags SET key = ?1, name = ?2 WHERE id = ?3",
                    params![to_key, to_name, from_id],
                )
                .map_err(sql)?;
            }
        }
        tx.commit().map_err(sql)?;
        drop(marks);
        let mut by_space: HashMap<String, Vec<String>> = HashMap::new();
        for (space, path) in affected {
            by_space.entry(space).or_default().push(path);
        }
        for (space, paths) in by_space {
            self.write_xmp_for_paths(&space, &paths)?;
        }
        Ok(Empty {})
    }

    /// Remove a tag from every file. The files themselves are untouched.
    pub async fn delete_tag(&self, caller: &Caller, req: TagName) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let key = req.name.trim().to_lowercase();
        let affected = {
            let marks = self.marks()?;
            let id: Option<i64> = marks
                .conn
                .query_row("SELECT id FROM tags WHERE key = ?1", [&key], |r| r.get(0))
                .optional()
                .map_err(sql)?;
            let Some(id) = id else {
                return Ok(Empty {});
            };
            let mut stmt = marks
                .conn
                .prepare(
                    "SELECT space, path FROM file_tags WHERE tag_id = ?1 \
                     UNION SELECT space, path FROM xmp_tags WHERE tag_id = ?1",
                )
                .map_err(sql)?;
            let rows = stmt
                .query_map([id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(sql)?;
            let mut paths = Vec::new();
            for row in rows {
                paths.push(row.map_err(sql)?);
            }
            marks
                .conn
                .execute("DELETE FROM tags WHERE id = ?1", [id])
                .map_err(sql)?;
            paths
        };
        let mut by_space: HashMap<String, Vec<String>> = HashMap::new();
        for (space, path) in affected {
            by_space.entry(space).or_default().push(path);
        }
        for (space, paths) in by_space {
            self.write_xmp_for_paths(&space, &paths)?;
        }
        Ok(Empty {})
    }

    fn xmp_sidecars_enabled(&self) -> Result<bool, ApiError> {
        Ok(self.settings()?.xmp_sidecars)
    }

    /// Whether tags are written to the Lightroom sidecars of RAW files in
    /// folders on this computer.
    pub async fn xmp_sidecars(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<crate::XmpSidecars, ApiError> {
        caller.require_owner()?;
        Ok(crate::XmpSidecars {
            enabled: self.xmp_sidecars_enabled()?,
        })
    }

    /// Turn RAW Lightroom sidecars on or off. Turning them on writes the
    /// tags already on RAW files now.
    pub async fn set_xmp_sidecars(
        &self,
        caller: &Caller,
        req: crate::XmpSidecars,
    ) -> Result<crate::XmpSidecars, ApiError> {
        caller.require_owner()?;
        self.update_settings(|settings| settings.xmp_sidecars = req.enabled)?;
        if req.enabled {
            for space in self.list_spaces(caller, Empty {}).await? {
                if space.in_place.is_none() {
                    continue;
                }
                let paths = self.marks()?.all_tagged_paths(&space.name)?;
                self.write_xmp_for_paths(&space.name, &paths)?;
            }
        }
        Ok(crate::XmpSidecars {
            enabled: self.xmp_sidecars_enabled()?,
        })
    }

    /// The tags and favorites of every marked file in a collection, for
    /// putting them in file items after a listing or a read.
    pub(crate) fn file_marks(&self, space: &str) -> Result<FileMarks, ApiError> {
        let marks = self.marks()?;
        Ok(FileMarks {
            tags: marks.tags_by_path(space)?,
            favorites: marks.favorites(space)?,
        })
    }

    /// Read the XMP sidecars of local RAW files again and keep the tags
    /// they carry beside the owner's own tags.
    pub(crate) fn sync_xmp_for_paths(&self, space: &str, paths: &[String]) -> Result<(), ApiError> {
        let Ok(location) = self.in_place_of(space) else {
            return Ok(());
        };
        let oikome_catalog::LocationFormat::InPlace {
            place: None, path, ..
        } = &location.format
        else {
            return Ok(());
        };
        let mut marks = self.marks()?;
        let root = std::path::Path::new(path);
        for relative in paths {
            let raw = crate::xmp::is_raw(relative);
            let embedded = crate::xmp::has_embedded(relative);
            let note = std::path::Path::new(relative)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown")
                });
            if !raw && !embedded && !note {
                continue;
            }
            let mut names = Vec::new();
            let mut saw_metadata = false;
            if raw {
                if let Some(sidecar) = crate::xmp::sidecar_path(relative) {
                    let file = root.join(sidecar);
                    read_sidecar_tags(&file, &mut names, &mut saw_metadata);
                }
            }
            if embedded {
                let file = root.join(relative);
                match std::fs::read(&file) {
                    Ok(bytes) => {
                        saw_metadata = true;
                        if let Some(mut found) = crate::xmp::embedded_keywords(&bytes) {
                            names.append(&mut found);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => {}
                }
            }
            if note {
                if let Ok(text) = std::fs::read_to_string(root.join(relative)) {
                    saw_metadata = true;
                    names.append(&mut crate::xmp::note_tags(&text));
                }
            }
            if saw_metadata {
                marks.set_xmp_tags(space, relative, &names)?;
            }
        }
        Ok(())
    }

    /// Write the effective tags of local RAW files to Lightroom's sidecars.
    fn write_xmp_for_paths(&self, space: &str, paths: &[String]) -> Result<(), ApiError> {
        if !self.xmp_sidecars_enabled()? {
            return Ok(());
        }
        let Ok(location) = self.in_place_of(space) else {
            return Ok(());
        };
        let oikome_catalog::LocationFormat::InPlace {
            place: None, path, ..
        } = &location.format
        else {
            return Ok(());
        };
        let marks = self.marks()?;
        let root = std::path::Path::new(path);
        for raw in paths {
            if !crate::xmp::is_raw(raw) {
                continue;
            }
            let Some(sidecar) = crate::xmp::sidecar_path(raw) else {
                continue;
            };
            let target = root.join(&sidecar);
            let existing = match std::fs::read_to_string(&target) {
                Ok(xml) => Some(xml),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(ApiError::internal(error)),
            };
            let tags = marks.effective_tags(space, raw)?;
            let xml = crate::xmp::with_keywords(existing.as_deref(), &tags)
                .ok_or_else(|| ApiError::invalid("the XMP sidecar cannot be read"))?;
            write_sidecar(&target, xml.as_bytes())?;
        }
        self.sync_xmp_for_paths(space, paths)?;
        Ok(())
    }
}

fn read_sidecar_tags(file: &Path, names: &mut Vec<String>, saw_metadata: &mut bool) {
    match std::fs::read_to_string(file) {
        Ok(xml) => {
            if let Some(mut found) = crate::xmp::keywords(&xml) {
                *saw_metadata = true;
                names.append(&mut found);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => *saw_metadata = true,
        Err(_) => {}
    }
}

fn write_sidecar(target: &Path, bytes: &[u8]) -> Result<(), ApiError> {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("sidecar");
    let temporary =
        target.with_file_name(format!(".oikome-xmp-{}-{n}-{name}.tmp", std::process::id()));
    let write = (|| -> Result<(), ApiError> {
        std::fs::write(&temporary, bytes).map_err(ApiError::internal)?;
        std::fs::rename(&temporary, target).map_err(ApiError::internal)?;
        Ok(())
    })();
    if write.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    write
}

/// The marks of a collection's files, as file items show them.
pub(crate) struct FileMarks {
    tags: HashMap<String, Vec<String>>,
    favorites: HashSet<String>,
}

impl FileMarks {
    pub(crate) fn apply(&self, file: &mut crate::FileItem) {
        file.tags = self.tags.get(&file.path).cloned().unwrap_or_default();
        file.favorite = self.favorites.contains(&file.path);
    }

    /// Whether a file has every given tag and, when asked, the heart.
    pub(crate) fn matches(&self, path: &str, tags: &[String], favorite_only: bool) -> bool {
        if favorite_only && !self.favorites.contains(path) {
            return false;
        }
        let Some(file_tags) = self.tags.get(path) else {
            return tags.is_empty();
        };
        tags.iter().all(|wanted| {
            let wanted = wanted.to_lowercase();
            file_tags.iter().any(|tag| tag.to_lowercase() == wanted)
        })
    }
}
