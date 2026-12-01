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

use oikome_connect::{Connector, Value};

use crate::export::{memo_rows, parse_memos, FlomoExport};

const EXPORT: &str = r#"<html><body><div class="memos">
  <div class="memo"><div class="time">2026-10-01 08:00:00</div>
    <div class="content"><p>First <mark>idea</mark> #reading/books</p><p>second line</p></div></div>
  <div class="memo"><div class="time">2026-10-01 08:00:00</div>
    <div class="content"><ul><li>a</li><li>b #todo</li></ul></div></div>
  <div class="memo"><div class="time">2026-10-02 09:30:15</div>
    <div class="content"><p>#reading again, #todo.</p></div></div>
</div></body></html>"#;

#[test]
fn memos_tags_and_ids_come_from_the_export() {
    let memos = parse_memos(EXPORT).unwrap();
    assert_eq!(memos.len(), 3);
    assert_eq!(memos[0].content, "First idea #reading/books\nsecond line");
    assert!(memos[0].content_html.contains("<mark>idea</mark>"));
    assert_eq!(memos[0].tags, vec!["reading/books"]);
    assert_eq!(memos[1].content, "- a\n- b #todo");
    assert_eq!(memos[2].tags, vec!["reading", "todo"]);
    let rows = memo_rows(memos);
    let ids: Vec<_> = rows.iter().map(|r| r[0].clone()).collect();
    assert_eq!(
        ids,
        vec![
            Value::Text("2026-10-01 08:00:00#0".into()),
            Value::Text("2026-10-01 08:00:00#1".into()),
            Value::Text("2026-10-02 09:30:15#0".into()),
        ]
    );
    assert_eq!(rows[2][4], Value::Text(r#"["reading","todo"]"#.into()));
}

#[tokio::test]
async fn exports_are_read_from_a_zip_and_an_empty_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("flomo_backup.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("flomo@me-20261002/index.html", options)
            .unwrap();
        std::io::Write::write_all(&mut zip, EXPORT.as_bytes()).unwrap();
        zip.finish().unwrap();
    }
    let export = FlomoExport::new(zip_path);
    let pull = export.pull(None).await.unwrap();
    assert!(pull.complete);
    assert_eq!(pull.upserts[0].1.len(), 3);
    let again = export.pull(pull.cursor.as_deref()).await.unwrap();
    assert!(again.upserts.is_empty());

    let empty = dir.path().join("empty.html");
    std::fs::write(&empty, "<html><body>nothing</body></html>").unwrap();
    assert!(FlomoExport::new(empty).pull(None).await.is_err());
}
