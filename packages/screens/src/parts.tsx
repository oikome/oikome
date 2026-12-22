// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Pieces several screens share: a Back link, a table of rows and the
// recovery key panel.

import { useLayoutEffect, useRef, useState } from "react";
import type { CSSProperties, ReactNode } from "react";
import { Button, Checkbox, CopyField, ErrorText, Icon, InsetWell, Select } from "@oikome/ui";
import type { NodeInfo } from "@oikome/client";
import { DataType } from "apache-arrow";
import type { Field, Table } from "apache-arrow";
import { useAction, useClient, useLoad } from "./data";
import { calendarDate, cell, columnLabel, dateTime, decimal, isoTime, wallTime } from "./format";
import { navigate, plainClick, previousPage } from "./router";
import { strings } from "./strings";
import { LANGUAGES, locale, setLanguage, useLanguage } from "./i18n/languages";
import type { Language } from "./i18n/languages";

/** A screen's title, a small label over it and a line under it, actions on the right. */
export function ScreenHeader({
  title,
  label,
  labelAsIs,
  lede,
  mono,
  children,
}: {
  title: ReactNode;
  label?: ReactNode;
  /** The label holds a name the owner gave: written as given. */
  labelAsIs?: boolean;
  lede?: ReactNode;
  /** A collection's name: set in the data face. */
  mono?: boolean;
  children?: ReactNode;
}) {
  return (
    <header className="screen-header">
      <div className="screen-header__text">
        {label && <span className={labelAsIs ? "oik-label oik-label--asis" : "oik-label"}>{label}</span>}
        <h1 className={mono ? "screen-title screen-title--mono" : "screen-title"}>{title}</h1>
        {lede && <p className="screen-lede">{lede}</p>}
      </div>
      {children && <div className="screen-header__actions">{children}</div>}
    </header>
  );
}

/**
 * One line of text that never wraps or cuts its end off: when it is longer
 * than its box it travels slowly to its end and back, pausing at both.
 * With reduced motion it stays still and can be scrolled sideways instead.
 */
export function Marquee({
  children,
  className,
  title,
}: {
  children: ReactNode;
  className?: string;
  /** What pointing at it says, when that is more than its own words: a path in full. */
  title?: string;
}) {
  const box = useRef<HTMLSpanElement>(null);
  const text = useRef<HTMLSpanElement>(null);
  const [shift, setShift] = useState(0);
  // Pointing at it says all of it at once, whatever part is in view.
  const [whole, setWhole] = useState<string>();
  useLayoutEffect(() => {
    const outer = box.current;
    const inner = text.current;
    if (!outer || !inner) return;
    const measure = () => {
      const over = inner.scrollWidth - outer.clientWidth;
      setShift(over > 1 ? Math.ceil(over) : 0);
      setWhole(over > 1 ? (inner.textContent ?? undefined) : undefined);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(outer);
    observer.observe(inner);
    return () => observer.disconnect();
  }, []);
  const style =
    shift > 0
      ? ({
          "--marquee-shift": `-${shift}px`,
          // A steady pace whatever the length, plus the pauses at both ends.
          "--marquee-time": `${(4 + shift / 24).toFixed(1)}s`,
        } as CSSProperties)
      : undefined;
  return (
    <span
      ref={box}
      className={className ? `screen-marquee ${className}` : "screen-marquee"}
      data-moving={shift > 0 ? "" : undefined}
      title={title ?? whole}
      style={style}
    >
      <span ref={text} className="screen-marquee__text">
        {children}
      </span>
    </span>
  );
}

/** A path on one line: its root and last two parts stay visible while the middle gives way. */
export function PathText({ path }: { path: string }) {
  const root = /^(?:~[\\/]|[\\/]|[A-Za-z]:[\\/])/.exec(path)?.[0] ?? "";
  const separator = path.includes("\\") ? "\\" : "/";
  const parts = path.slice(root.length).split(/[\\/]/).filter(Boolean);
  const middle = parts.slice(0, -2).join(separator);
  const tail = parts.slice(-2).join(separator);
  return (
    <span className="screen-path-value">
      <span className="screen-path-value__root">{root}</span>
      {middle && <span className="screen-path-value__middle">{middle}{separator}</span>}
      <span className="screen-path-value__tail">{tail}</span>
    </span>
  );
}

/** What a page is called in a Back link. */
function pageTitle(url: string): string | undefined {
  const path = new URL(url, window.location.origin).pathname;
  if (path === "/collections/tags/") return strings.tags.title;
  // A tag's page, a saved filter's or a collection's: called by its name.
  const named = ["/collections/tags/", "/collections/filters/", "/collections/"].find((prefix) => path.startsWith(prefix));
  if (named) {
    try {
      return decodeURIComponent(path.slice(named.length));
    } catch {
      return undefined;
    }
  }
  const titles: Record<string, string> = {
    "/": strings.nav.home,
    "/collections": strings.nav.collections,
    "/sources": strings.nav.sources,
    "/plugins": strings.nav.plugins,
    "/sharing": strings.nav.sharing,
    "/activity": strings.nav.activity,
    "/settings": strings.nav.settings,
  };
  return titles[path];
}

/**
 * Back to the page this one was opened from, named after it. A page opened
 * directly (a bookmark, a reload of a fresh tab) goes up to `parent`.
 */
export function BackLink({
  parent,
  parentLabel,
  bare,
}: {
  parent: string;
  parentLabel: string;
  /** In a breadcrumb: the name alone, no arrow. */
  bare?: boolean;
}) {
  const from = previousPage();
  const title = from ? pageTitle(from) : undefined;
  return (
    <a
      href={title ? from : parent}
      className={bare ? "screen-crumb__link screen-back" : "oik-link screen-back"}
      onClick={(e) => {
        if (!plainClick(e)) return;
        e.preventDefault();
        if (title) window.history.back();
        else navigate(parent);
      }}
    >
      {!bare && <Icon name="back" />}
      {title ?? parentLabel}
    </a>
  );
}

/**
 * The page numbers a pager shows: the first and the last, the current one
 * and its neighbors, with `null` for each run left out ("1 2 3 … 13").
 */
export function pageNumbers(current: number, count: number): (number | null)[] {
  if (count <= 7) return Array.from({ length: count }, (_, i) => i + 1);
  const shown = new Set([1, count, current - 1, current, current + 1]);
  // Near either end, five in a row there, so the run is never one number long.
  if (current <= 4) [2, 3, 4, 5].forEach((page) => shown.add(page));
  if (current >= count - 3) [count - 4, count - 3, count - 2, count - 1].forEach((page) => shown.add(page));
  const pages = [...shown].filter((page) => page >= 1 && page <= count).sort((a, b) => a - b);
  const out: (number | null)[] = [];
  pages.forEach((page, i) => {
    const before = pages[i - 1];
    if (before !== undefined && page - before === 2) out.push(page - 1);
    else if (before !== undefined && page - before > 2) out.push(null);
    out.push(page);
  });
  return out;
}

/**
 * Pages of a list whose length is known, the one pager every such list
 * shares: "1–24 of 312" at the start, "Previous 1 2 3 … 13 Next" at the end.
 * Nothing when everything fits on one page.
 */
export function Pager({
  offset,
  size,
  total,
  busy,
  onPage,
  className,
}: {
  /** Where the page shown starts, from 0. */
  offset: number;
  size: number;
  total: number;
  busy?: boolean;
  /** Go to the page that starts at `offset`. */
  onPage: (offset: number) => void;
  className?: string;
}) {
  if (total <= size) return null;
  const current = Math.floor(offset / size) + 1;
  const count = Math.ceil(total / size);
  const go = (page: number) => onPage((page - 1) * size);
  return (
    <nav className={["screen-pager", className].filter(Boolean).join(" ")} aria-label={strings.common.pages}>
      <span className="screen-muted">{strings.common.range(offset + 1, Math.min(offset + size, total), total)}</span>
      <span className="screen-pager__pages">
        <Button variant="quiet" disabled={busy || current === 1} onClick={() => go(current - 1)}>
          {strings.collections.previous}
        </Button>
        {pageNumbers(current, count).map((page, i) =>
          page === null ? (
            <span key={`gap-${i}`} className="screen-pager__gap" aria-hidden="true">
              …
            </span>
          ) : (
            <button
              key={page}
              type="button"
              className="screen-pager__page"
              aria-label={strings.common.page(page)}
              aria-current={page === current ? "page" : undefined}
              disabled={busy}
              onClick={() => page !== current && go(page)}
            >
              {page}
            </button>
          ),
        )}
        <Button variant="quiet" disabled={busy || current === count} onClick={() => go(current + 1)}>
          {strings.collections.next}
        </Button>
      </span>
    </nav>
  );
}

/** A value of a column as text; dates and times the way people write them. */
export function show(field: Field, value: unknown): string | null {
  if (value === null || value === undefined) return null;
  if (DataType.isDate(field.type)) return calendarDate(Number(value));
  if (DataType.isTimestamp(field.type)) {
    return field.type.timezone ? dateTime(Number(value)) : wallTime(Number(value));
  }
  if (DataType.isDecimal(field.type)) return decimal(String(value), field.type.scale);
  // A day or a time kept as text reads as one.
  if (typeof value === "string") {
    const iso = isoTime(value);
    if (iso) return iso.day ? calendarDate(iso.ms) : wallTime(iso.ms);
  }
  return cell(value);
}

/** Integer, float and decimal columns: right-aligned so digits line up. */
export function numeric(field: Field): boolean {
  return DataType.isInt(field.type) || DataType.isFloat(field.type) || DataType.isDecimal(field.type);
}

/**
 * The decimals a column of fractional numbers shows: the most any of its
 * values has (up to 4), so the column's figures line up: 46.2, 40 and 31.75
 * read 46.20, 40.00 and 31.75.
 */
export function columnDecimals(table: Table, column: number): number {
  let most = 0;
  const vector = table.getChildAt(column);
  for (let r = 0; r < table.numRows; r++) {
    const v = vector?.get(r) as unknown;
    if (typeof v !== "number" || !Number.isFinite(v)) continue;
    const text = String(v);
    if (text.includes("e")) continue;
    most = Math.max(most, text.split(".")[1]?.length ?? 0);
  }
  return Math.min(most, 4);
}

/** Rows of an Arrow table; empty cells show a dash. */
export function RowsTable({ table, label }: { table: Table; label: string }) {
  const fields = table.schema.fields;
  // Fractional columns share their decimals, with thousands grouped.
  const formats = fields.map((field, c) => {
    if (!DataType.isFloat(field.type)) return undefined;
    const digits = columnDecimals(table, c);
    return new Intl.NumberFormat(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits });
  });
  // Days, times and numbers stay on one line: Chinese and Japanese may
  // break between any two characters, which would stack a date a character
  // a line in a narrow column. The table scrolls in its card instead.
  const oneLine = fields.map((field, c) => {
    if (numeric(field) || DataType.isDate(field.type) || DataType.isTimestamp(field.type)) return true;
    const first = table.getChildAt(c)?.get(0) as unknown;
    return typeof first === "string" && isoTime(first) !== undefined;
  });
  const rows = Array.from({ length: table.numRows }, (_, r) =>
    fields.map((field, c) => {
      const value = table.getChildAt(c)?.get(r) as unknown;
      const format = formats[c];
      return format && typeof value === "number" && Number.isFinite(value) ? format.format(value) : show(field, value);
    }),
  );
  return (
    <div className="oik-table-wrap">
      <table className="oik-table" aria-label={label}>
        <thead>
          <tr>
            {fields.map((f) => (
              <th key={f.name} scope="col" title={f.name} className={numeric(f) ? "oik-num" : undefined}>
                {columnLabel(f.name)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, i) => (
            <tr key={i}>
              {row.map((value, j) => (
                <td
                  key={j}
                  className={numeric(fields[j]!) ? "oik-num oik-table__one-line" : oneLine[j] ? "oik-table__one-line" : "oik-table__text"}
                >
                  {value === null ? (
                    <span className="oik-table__null" aria-label="empty">
                      —
                    </span>
                  ) : (
                    value
                  )}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function download(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

/** Show the recovery key, and record that the owner stored it. */
export function RecoveryKeyPanel({
  doneLabel,
  onDone,
  onLater,
  laterLabel = strings.recovery.later,
}: {
  doneLabel: string;
  onDone: (info: NodeInfo) => void;
  onLater?: () => void;
  laterLabel?: string;
}) {
  const client = useClient();
  const key = useLoad(() => client.recoveryKey(), []);
  const [stored, setStored] = useState(false);
  const confirm = useAction();
  return (
    <div className="screen-recovery">
      <InsetWell>
        {key.data ? (
          <CopyField
            value={key.data.key}
            copyLabel={strings.common.copy}
            copiedLabel={strings.common.copied}
          />
        ) : key.error ? (
          <ErrorText>{key.error}</ErrorText>
        ) : (
          <p className="screen-muted">{strings.common.loading}</p>
        )}
        <p className="screen-muted screen-recovery__hint">{strings.recovery.hint}</p>
      </InsetWell>
      <Checkbox label={strings.recovery.stored} checked={stored} onChange={setStored} />
      {confirm.error && <ErrorText>{confirm.error}</ErrorText>}
      <div className="screen-actions">
        {/* One crimson action at a time: save the key first, then go on. */}
        {stored ? (
          <Button
            variant="primary"
            large
            disabled={!key.data || confirm.busy}
            onClick={async () => {
              const info = await confirm.run(() => client.confirmRecoveryKey());
              if (info) onDone(info);
            }}
          >
            {doneLabel}
          </Button>
        ) : (
          <Button
            variant="primary"
            large
            icon="download"
            disabled={!key.data}
            onClick={() =>
              download(
                strings.recovery.fileName,
                `${strings.recovery.fileIntro}\n\n${key.data?.key ?? ""}\n`,
              )
            }
          >
            {strings.recovery.download}
          </Button>
        )}
        {onLater && (
          <Button variant="text" onClick={onLater}>
            {laterLabel}
          </Button>
        )}
      </div>
    </div>
  );
}

/**
 * The app's language on this device, each named in its own words. A pick
 * draws the app in it at once and is kept here.
 */
export function LanguageSelect({ label, compact }: { label: string; compact?: boolean }) {
  const current = useLanguage();
  return (
    <Select
      label={label}
      inline={compact}
      hideLabel={compact}
      value={current}
      leading={<Icon name="globe" />}
      onChange={(code) => void setLanguage(code as Language)}
      options={LANGUAGES.map((l) => ({ value: l.code, label: l.name }))}
    />
  );
}
