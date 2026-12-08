// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// What a table holds, read from its columns and rows rather than from its
// name: photos (a column of images), notes (a few columns, one of them long
// text), readings (numbers over time, nothing else), or anything else, shown
// as a table. Covers, Home and a collection's page all show content this way.

import { DataType } from "apache-arrow";
import type { Field, Table } from "apache-arrow";
import type { FileItem, NodeClient, SpaceSummary, TableSummary } from "@oikome/client";
import { decimal, isoTime, listNames, measureLabel } from "./format";
import { numeric, show } from "./parts";

export type View = "photos" | "notes" | "table" | "series";

/** How to show a table, and which columns play which part. */
export interface Shape {
  view: View;
  /** The image column (photos). */
  image?: number;
  /** The long text (notes), a photo's title, or a row's first text. */
  text?: number;
  /** A second line under a photo's title, such as its place; a row's first number. */
  detail?: number;
  /** Where a photo comes from and under which licence. */
  credit?: number;
  /** The first date or time column: when. */
  when?: number;
  /** The number columns of readings, in table order. */
  measures?: number[];
}

/** An item of content as covers and Home show it. */
export interface Item {
  /** Its row in the table it was read from. */
  row: number;
  /** A file of a folder viewed in place: its path within the folder. */
  path?: string;
  /** That file's own name and kind. */
  name?: string;
  fileKind?: FileItem["kind"];
  image?: string;
  text?: string;
  detail?: string;
  credit?: string;
  /** Milliseconds since the epoch, when the table has a date. */
  when?: number;
  /** A calendar day, a time as written (no zone), or a moment. */
  whenKind?: "day" | "wall" | "moment";
}

/** The first rows of a collection's first table, read once per screen. */
export interface Preview {
  table?: TableSummary;
  shape: Shape;
  items: Item[];
  /** The newest of the same kind from all its folders, for Home, when the
   * cover shows only what a folder viewed in place holds itself. */
  recent?: Item[];
  /** Rows to show in a table cover: column labels and a few rows of text. */
  rows?: Table;
  /** Real files for an in-place folder without photos or notes for its cover. */
  files?: FileItem[];
  /** A folder where the photos or notes on its cover are not most of its files: counted as files. */
  mixed?: boolean;
  /** How many there are of what it shows, when not a table's rows: the
   * photos or notes of a folder viewed in place. */
  count?: number;
}

const MAGIC: [number[], string][] = [
  [[0xff, 0xd8, 0xff], "image/jpeg"],
  [[0x89, 0x50, 0x4e, 0x47], "image/png"],
  [[0x47, 0x49, 0x46, 0x38], "image/gif"],
];

/** The image type of `bytes`, from its first bytes; undefined for anything else. */
export function imageType(bytes: Uint8Array): string | undefined {
  for (const [magic, type] of MAGIC) {
    if (magic.every((b, i) => bytes[i] === b)) return type;
  }
  // RIFF....WEBP
  if (bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[8] === 0x57 && bytes[9] === 0x45) {
    return "image/webp";
  }
  return undefined;
}

/**
 * An image as a `data:` URL, the one kind of image source besides the
 * page's own that the web app's content security policy allows.
 */
export function imageSrc(bytes: Uint8Array): string | undefined {
  const type = imageType(bytes);
  if (!type) return undefined;
  let text = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    text += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return `data:${type};base64,${btoa(text)}`;
}

const isText = (f: Field) => DataType.isUtf8(f.type) || DataType.isLargeUtf8(f.type);
const isBytes = (f: Field) => DataType.isBinary(f.type) || DataType.isLargeBinary(f.type);
const isWhen = (f: Field) => DataType.isDate(f.type) || DataType.isTimestamp(f.type);
const named = (f: Field, ...words: string[]) => words.includes(f.name.toLowerCase());

/** Readings need a few rows before they read as a line. */
const SERIES_MIN_ROWS = 12;

/** A number column's name as a label and the unit its suffix names: living_room_celsius reads "Living room", "°C". */
export const measure = measureLabel;

/** "21.4 °C", or the value alone. */
export function withUnit(value: string, unit?: string): string {
  return unit ? `${value} ${unit}` : value;
}

/** A number cell as a number, for drawing; undefined when empty. */
export function numberAt(table: Table, column: number, row: number): number | undefined {
  const field = table.schema.fields[column]!;
  const value = table.getChildAt(column)?.get(row) as unknown;
  if (value === null || value === undefined) return undefined;
  if (DataType.isDate(field.type) || DataType.isTimestamp(field.type)) return undefined;
  // Read from the value, not as the language writes it ("21,4").
  const text = DataType.isDecimal(field.type) ? decimal(String(value), field.type.scale, ".") : String(value);
  const n = Number(text.replace(/,/g, ""));
  return Number.isFinite(n) ? n : undefined;
}

/** Read how to show `table` from its columns and first rows. */
export function shapeOf(table: Table): Shape {
  const fields = table.schema.fields;
  const value = (c: number, r: number): unknown => table.getChildAt(c)?.get(r);
  // A text column of days or times, as files and SQLite keep them.
  const isoColumn = (c: number) => {
    let seen = 0;
    for (let r = 0; r < table.numRows; r++) {
      const v = value(c, r);
      if (v === null || v === undefined || v === "") continue;
      if (typeof v !== "string" || !isoTime(v)) return false;
      seen++;
    }
    return seen > 0;
  };
  const typed = fields.findIndex(isWhen);
  const when = typed >= 0 ? typed : fields.findIndex((f, c) => isText(f) && isoColumn(c));
  const firstValue = (c: number): unknown => {
    for (let r = 0; r < table.numRows; r++) {
      const v = value(c, r);
      if (v !== null && v !== undefined) return v;
    }
    return undefined;
  };

  const image = fields.findIndex(
    (f, c) => isBytes(f) && (() => {
      const v = firstValue(c);
      return v instanceof Uint8Array && imageType(v) !== undefined;
    })(),
  );
  const texts = fields.map((f, c) => (isText(f) && c !== when ? c : -1)).filter((c) => c >= 0);
  const numbers = fields.map((f, c) => (numeric(f) ? c : -1)).filter((c) => c >= 0);
  // A row's number or key is not something measured: a whole-number column
  // named as one ("id", "order_id"), or going up by one every row.
  const identifier = (c: number) => {
    const f = fields[c]!;
    if (!DataType.isInt(f.type)) return false;
    if (/^(?:id|rowid|key|index|seq|no)$|_id$/i.test(f.name)) return true;
    if (table.numRows < 3) return false;
    for (let r = 1; r < table.numRows; r++) {
      const [a, b] = [value(c, r - 1), value(c, r)];
      if (a === null || a === undefined || b === null || b === undefined) return false;
      if (Number(b) - Number(a) !== 1) return false;
    }
    return true;
  };
  const measures = numbers.filter((c) => !identifier(c));
  if (image >= 0) {
    const credit = texts.find((c) => named(fields[c]!, "credit", "source", "attribution", "license"));
    const rest = texts.filter((c) => c !== credit);
    const title =
      rest.find((c) => named(fields[c]!, "title", "name", "caption")) ?? rest[0];
    // A photo's second line is where it was; never its file name.
    const detail =
      rest.find((c) => c !== title && named(fields[c]!, "place", "location", "where", "city")) ??
      rest.find((c) => c !== title && !named(fields[c]!, "file", "filename", "path"));
    return { view: "photos", image, text: title, detail, credit, when: when >= 0 ? when : undefined };
  }

  // Readings: numbers over time and nothing else, such as a thermometer's.
  if (when >= 0 && measures.length > 0 && texts.length === 0 && table.numRows >= SERIES_MIN_ROWS) {
    return { view: "series", when, measures };
  }

  // Notes: a few columns, one of them text people wrote (long on average).
  if (fields.length <= 3 && table.numRows > 0) {
    const long = texts.find((c) => {
      let total = 0;
      for (let r = 0; r < table.numRows; r++) total += String(value(c, r) ?? "").length;
      return total / table.numRows >= 40;
    });
    if (long !== undefined) return { view: "notes", text: long, when: when >= 0 ? when : undefined };
  }
  const number = fields.findIndex(numeric);
  return {
    view: "table",
    text: texts[0],
    detail: number >= 0 ? number : undefined,
    when: when >= 0 ? when : undefined,
  };
}

/** The rows of `table` as items, in the parts `shape` gave them. */
export function itemsOf(table: Table, shape: Shape): Item[] {
  const at = (c: number | undefined, r: number): unknown =>
    c === undefined ? undefined : table.getChildAt(c)?.get(r);
  const text = (c: number | undefined, r: number) =>
    c === undefined ? undefined : (show(table.schema.fields[c]!, at(c, r)) ?? undefined);
  const whenField = shape.when === undefined ? undefined : table.schema.fields[shape.when];
  // A reading reads as its first two measures: "Living room 21.4 °C, Bedroom 19.9 °C".
  const reading = (r: number) =>
    listNames(
      (shape.measures ?? [])
        .slice(0, 2)
        .map((c) => {
          const value = text(c, r);
          if (value === undefined) return undefined;
          const { label, unit } = measure(table.schema.fields[c]!.name);
          return `${label} ${withUnit(value, unit)}`;
        })
        .filter((part): part is string => part !== undefined),
    ) || undefined;
  return Array.from({ length: table.numRows }, (_, r) => {
    const bytes = at(shape.image, r);
    const raw = at(shape.when, r);
    const iso = typeof raw === "string" ? isoTime(raw) : undefined;
    const when = iso ? iso.ms : raw;
    return {
      row: r,
      image: bytes instanceof Uint8Array ? imageSrc(bytes) : undefined,
      text: shape.view === "series" ? reading(r) : text(shape.text, r),
      detail: text(shape.detail, r),
      credit: text(shape.credit, r),
      when: when === null || when === undefined ? undefined : Number(when),
      whenKind: !whenField
        ? undefined
        : iso
          ? iso.day
            ? "day"
            : "wall"
          : DataType.isDate(whenField.type)
            ? "day"
            : DataType.isTimestamp(whenField.type) && !whenField.type.timezone
              ? "wall"
              : "moment",
    };
  });
}

/** Rows a cover or Home reads: enough to pick the latest and fill a collage. */
export const PREVIEW_ROWS = 12;
/** The latest readings a cover draws: three days of hourly ones. */
const SERIES_ROWS = 72;

const previews = new Map<string, Promise<Preview>>();

/** Files of a folder viewed in place as items: a photo by its thumbnail,
 * caption and place, a note by its text and date. */
/** Whether a file is shown as a picture: an image, or a file an installed
 * plugin makes a picture of (a RAW file's stored one). */
export function showsPicture(file: FileItem): boolean {
  return file.content.views.includes("image") || Boolean(file.preview);
}

/** Where a file's picture is: the file itself, or the preview a plugin made. */
export function pictureUrl(client: NodeClient, space: string, file: FileItem): string {
  return client.fileUrl(file.preview ? "preview" : "original", { space, path: file.path });
}

/** Whether a file has a thumbnail: one the index made, or one of its preview. */
export function hasThumbnail(file: FileItem): boolean {
  return (file.kind === "image" && file.thumbnail) || Boolean(file.preview);
}

export function fileItems(client: NodeClient, space: string, files: FileItem[]): Item[] {
  return files.map((file, row) => {
    const at = file.kind === "image" ? (file.taken ?? file.modified) : (file.written ?? file.modified);
    const iso = isoTime(at);
    return {
      row,
      path: file.path,
      name: file.name,
      fileKind: file.kind,
      image: hasThumbnail(file) ? client.fileUrl("thumb", { space, path: file.path }) : undefined,
      text: file.kind === "note" ? (file.text ?? file.title ?? file.name) : (file.title ?? file.name),
      detail: file.place ?? undefined,
      credit: file.credit ?? undefined,
      when: iso?.ms,
      whenKind: iso ? (iso.day ? "day" : "wall") : undefined,
    };
  });
}

/** What a folder viewed in place shows on a cover: the latest photos it
 * holds itself, else its own notes; only when it holds neither, the latest
 * photos or notes of its folders; else any real files. Read from its index
 * even while its place is offline. */
async function folderPreview(client: NodeClient, space: SpaceSummary): Promise<Preview> {
  const name = space.name;
  const own = (kind: "image" | "note") =>
    client.listFiles({ space: name, kind, sort: "modified", descending: true, limit: PREVIEW_ROWS });
  const inside = (kind: "image" | "note") => client.listFiles({ space: name, deep: true, kind, limit: PREVIEW_ROWS });
  for (const read of [own, inside]) {
    for (const kind of ["image", "note"] as const) {
      const listed = await read(kind);
      if (listed.files.length === 0) continue;
      // Counted in all its folders. Where they are not most of what the
      // folder holds, it is a folder of files and counted as such; a caption
      // file beside photos changes nothing.
      const [ofKind, all] = await Promise.all([
        read === inside ? listed : inside(kind),
        client.listFiles({ space: name, deep: true, limit: 1 }),
      ]);
      const mixed = Number(ofKind.total) * 2 <= Number(all.total);
      return {
        shape: { view: kind === "image" ? "photos" : "notes" },
        items: chronological(fileItems(client, name, listed.files)),
        recent: read === own ? chronological(fileItems(client, name, ofKind.files)) : undefined,
        count: Number(mixed ? all.total : ofKind.total),
        mixed,
      };
    }
  }
  const listed = await client.listFiles({ space: name, deep: true, limit: PREVIEW_ROWS });
  return {
    shape: { view: "table" },
    items: chronological(fileItems(client, name, listed.files)),
    files: listed.files,
    count: Number(listed.total),
  };
}

/**
 * The first table of `space` and its first rows, read once and shared by
 * every cover and Home tile on the screen. A collection shared by someone
 * else is not read just for a cover: its owner's computer may be off.
 */
export function loadPreview(client: NodeClient, space: SpaceSummary): Promise<Preview> {
  // One shared with you is read from its owner's data center; when that is
  // off, the read fails and its cover stays plain.
  let preview = previews.get(space.name);
  if (!preview && space.inPlace) {
    preview = folderPreview(client, space);
    preview.catch(() => previews.delete(space.name));
    previews.set(space.name, preview);
  }
  if (!preview) {
    preview = (async () => {
      const tables = await client.listTables({ space: space.name });
      const saved = tables.find((table) => table.name === "_oikome_files");
      if (saved) return { ...(await folderPreview(client, space)), table: saved };
      const table = tables[0];
      if (!table || table.rows === 0) return { table, shape: { view: "table" as View }, items: [] };
      const { table: rows } = await client.readRows({
        space: space.name,
        table: table.name,
        limit: PREVIEW_ROWS,
      });
      const shape = shapeOf(rows);
      // Readings are drawn from the latest ones, at the end of the table.
      const total = Number(table.rows ?? 0);
      if (shape.view === "series" && total > rows.numRows) {
        const count = Math.min(SERIES_ROWS, total);
        const { table: tail } = await client.readRows({
          space: space.name,
          table: table.name,
          limit: count,
          offset: total - count,
        });
        return { table, shape, items: chronological(itemsOf(tail, shape)), rows: tail };
      }
      const items = itemsOf(rows, shape);
      return { table, shape, items: shape.view === "table" ? items : chronological(items), rows };
    })();
    // A failed read is tried again next time.
    preview.catch(() => previews.delete(space.name));
    previews.set(space.name, preview);
  }
  return preview;
}

/** Forget what was read, after collections were made or removed. */
export function forgetPreviews(name?: string) {
  if (name) previews.delete(name);
  else previews.clear();
}

/** Items in the order they happened, when they have dates; as read otherwise. */
export function chronological(items: Item[]): Item[] {
  if (!items.some((item) => item.when !== undefined)) return items;
  return [...items].sort((a, b) => (a.when ?? 0) - (b.when ?? 0));
}

/** A tag: `#` and a word, after a space or at the start of a line. */
const TAG = /(?:^|\s)#([\p{L}\p{N}][\p{L}\p{N}_\-/]*)/gu;
/** A line of tags and nothing else, as notes apps write them. */
const TAG_LINE = /^\s*(?:#[\p{L}\p{N}][\p{L}\p{N}_\-/]*\s*)+$/u;

/** The tags of a note, each once, in the order written. */
export function tagsOf(text: string | undefined): string[] {
  if (!text) return [];
  return [...new Set(Array.from(text.matchAll(TAG), (m) => m[1]!))];
}

/**
 * A note's text without its lines of tags only, which are shown as tags;
 * tags inside a sentence stay where they are.
 */
export function withoutTagLines(text: string | undefined): string | undefined {
  if (text === undefined) return undefined;
  return text
    .split("\n")
    .filter((line) => !TAG_LINE.test(line))
    .join("\n")
    .trim();
}

/**
 * A note's text without the block between `---` lines at its top (front
 * matter, as `date: 2026-11-25`), read as the node reads it: the date it
 * gives is shown with the note, so the block itself isn't.
 */
export function withoutFrontMatter(text: string | undefined): string | undefined {
  if (text === undefined) return undefined;
  const bare = text.startsWith("﻿") ? text.slice(1) : text;
  const rest = bare.startsWith("---\n") ? bare.slice(4) : bare.startsWith("---\r\n") ? bare.slice(5) : undefined;
  const end = rest?.indexOf("\n---") ?? -1;
  if (rest === undefined || end < 0) return text;
  return rest.slice(end + 4).replace(/^-+/, "").trimStart();
}

/**
 * A note's words without its Markdown signs, for a cover or a list line:
 * headings, quotes, list marks, emphasis, code marks and link addresses go.
 */
export function plainText(text: string | undefined): string | undefined {
  if (text === undefined) return undefined;
  return text
    .split("\n")
    .filter((line) => !/^\s*(?:```|~~~)/.test(line))
    .map((line) =>
      line
        .replace(/^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+(?:\[[ xX]\]\s+)?|\d+[.)]\s+)/, "")
        .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
        .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
        .replace(/(\*\*|__|~~|`)(.+?)\1/g, "$2")
        .replace(/(^|[\s(])[*_]([^*_\s][^*_]*)[*_](?=$|[\s).,;:!?])/g, "$1$2"),
    )
    .join("\n")
    .trim();
}

/** The first line of a note that says something, without Markdown signs. */
export function firstLine(text: string | undefined): string | undefined {
  return plainText(text)
    ?.split("\n")
    .find((line) => line.trim() !== "")
    ?.trim();
}

/** The newest item, by its date; the first one when there are no dates. */
export function latest(items: Item[]): Item | undefined {
  return items.reduce<Item | undefined>(
    (best, item) => (!best || (item.when ?? 0) > (best.when ?? 0) ? item : best),
    undefined,
  );
}
