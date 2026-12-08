// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The explorer of an analysis table: the charts kept with it in a row, the
// one shown, and beside it the panel that describes it the way BI tools do.
//
// A chart is a description, never SQL, and whatever is chosen takes effect
// at once. Its dimensions are all grouped by together, as SQL's GROUP BY
// is, and each goes in one of two places, as in Tableau or Power BI: along
// (a chart's axis, a table's rows), the time first at its grain, then the
// others; or across, pivoted (a chart's colour, a table's columns: one for
// each value). A pie, a treemap or a funnel has only its slices: a funnel's
// stages are its dimension's values or, with none, its metrics. The time keeps its
// own order; its range is a filter; an order by a metric and a number of
// groups are for the dimensions. A click on a group zooms a period into its next grain or
// breaks the group down by another column: either is an edit of the
// description (a filter, and a finer grain or another dimension), so the
// panel always says what is drawn, and the path above the chart steps back
// through them. The node writes the query and answers; this component draws
// it (a table here, the charts with ECharts, loaded on demand) and shows the
// query that ran.
//
// A new chart starts over the table's first column of time, by month, or,
// without one, with nothing chosen: the table's rows. A chart is kept when
// saved, under a name the first time, and opens again from the row above;
// what the owner changes is a draft until saved or discarded.
// Assistants allowed to read the collection may keep charts too; those say
// who made them.

import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { DragEvent as ReactDragEvent, KeyboardEvent as ReactKeyboardEvent } from "react";
import {
  Button,
  Card,
  Checkbox,
  ConfirmDialog,
  DateField,
  Dialog,
  ErrorText,
  Icon,
  IconButton,
  Menu,
  PointMenu,
  Popover,
  Select,
  Tag,
  TextField,
  useToast,
} from "@oikome/ui";
import type { MenuItem } from "@oikome/ui";
import type {
  AnalysisTable,
  ChartAggregate,
  ChartDates,
  ChartDimension,
  ChartFilter,
  ChartKind,
  ChartLevel,
  ChartMetric,
  ChartMetricFilter,
  ChartQuery,
  ChartResult,
  ChartSort,
  ChartSpec,
  ChartTime,
  DateGrain,
  FileAnalysis,
  MetricShow,
  NodeInfo,
  RangeUnit,
  TextMatch,
  TimeRange,
} from "@oikome/client";
import { useAction, useClient, useLoad } from "../data";
import { dateTime } from "../format";
import { strings } from "../strings";
import { locale } from "../i18n/languages";
import { navigate } from "../router";
import type { Drawing } from "../chartDraw";

const x = strings.explorer;

const CHARTS: ChartKind[] = ["table", "column", "bar", "line", "area", "pie", "treemap", "funnel"];
const GRAINS: DateGrain[] = ["year", "quarter", "month", "week", "day"];
/** A timestamp's grains, finer than a day. */
const TIMES_OF_DAY: DateGrain[] = ["hour", "minute", "second"];
/** The grain a period drills down to: a week opens into its days, a timestamp's day into its hours. */
const FINER: Partial<Record<DateGrain, DateGrain>> = { year: "quarter", quarter: "month", month: "day", week: "day", day: "hour", hour: "minute", minute: "second" };
export const finerOf = (grain: DateGrain, timestamp: boolean) => (grain === "day" && !timestamp ? undefined : FINER[grain]);
/**
 * The ranges of a column of time, as Power BI's and Metabase's date
 * filters group them: counted back from today (or from the latest day in
 * the data), whole calendar periods, and one's own days.
 */
const RELATIVE: TimeRange[] = ["today", "yesterday", "last7Days", "last30Days", "last90Days", "last365Days", "last"];
const CALENDAR: TimeRange[] = ["thisWeek", "lastWeek", "thisMonth", "lastMonth", "thisQuarter", "lastQuarter", "thisYear", "lastYear"];
const UNITS: RangeUnit[] = ["day", "week", "month", "year"];
const NUMBER_AGGREGATES: ChartAggregate[] = ["sum", "average", "median", "min", "max", "count", "distinct"];
const OTHER_AGGREGATES: ChartAggregate[] = ["count", "distinct"];
/** How many rows are shown: these to choose from, all of them, or a number of one's own; 1000 unless chosen. */
const LIMITS = [10, 20, 50, 100, 1000];
const GROUPS = 1000;
/** How many of a column's values the node offers to tick at once; a search finds the others. */
const OFFERED = 500;
/** The chart being made with + New Chart, not saved yet. */
const UNTITLED = "untitled";
/** A chart whose groups are its slices, with nothing laid across them. */
const sliced = (chart: ChartKind) => chart === "pie" || chart === "treemap" || chart === "funnel";
/** Where dimensions go, as the chart names the place: along it, and across it (none for slices). */
function placesOf(chart: ChartKind): { along: string; across?: string; acrossNote?: string } {
  if (chart === "table") return { along: x.rows, across: x.columns, acrossNote: x.columnsNote };
  if (sliced(chart)) return { along: chart === "pie" ? x.slices : chart === "funnel" ? x.stages : x.tiles };
  return { along: chart === "bar" ? x.yAxis : x.xAxis, across: x.color, acrossNote: x.colorNote };
}

interface View {
  id: string;
  /** Its name as shown: the chart a table starts with, kept with a blank name, is called the Default Chart. */
  name: string;
  /** Its name as kept. */
  kept: string;
  spec: ChartSpec;
  by?: string;
  savedAtMs?: number;
}

type Field = AnalysisTable["fields"][number];
/** What a column holds: as the owner has it read, else as DuckDB read it. */
function kindOf(field: Field): string {
  if (field.readAs) return ["integer", "number", "decimal"].includes(field.readAs) ? "number" : field.readAs;
  if (/^Date/.test(field.dataType)) return "date";
  if (/^Timestamp/.test(field.dataType)) return "timestamp";
  if (/^(U?Int|Float|Decimal)/.test(field.dataType)) return "number";
  if (/^Bool/.test(field.dataType)) return "boolean";
  return "text";
}
/** A field's kind as the field lists of BI tools mark it: text, a number, time, true or false. */
function iconOf(field: Field): NonNullable<MenuItem["icon"]> {
  const kind = kindOf(field);
  if (kind === "number") return "number";
  if (kind === "date" || kind === "timestamp") return "calendar";
  return kind === "boolean" ? "toggle" : "text";
}
export const isNumber = (field: Field | undefined) => field !== undefined && kindOf(field) === "number";
const isText = (field: Field | undefined) => field !== undefined && kindOf(field) === "text";
const isBoolean = (field: Field | undefined) => field !== undefined && kindOf(field) === "boolean";
/** A column of time: a date or a timestamp. */
const isTime = (field: Field | undefined) => field !== undefined && (kindOf(field) === "date" || kindOf(field) === "timestamp");
/** A column of time with times of day too. */
export const isTimestamp = (field: Field | undefined) => field !== undefined && kindOf(field) === "timestamp";
export const shownFields = (table: AnalysisTable) => table.fields.filter((f) => f.name !== "_source_file");
const fieldOf = (table: AnalysisTable, name: string | null) => table.fields.find((f) => f.name === name);

export const number = (value: number) => new Intl.NumberFormat(locale(), { maximumFractionDigits: 2 }).format(value);
/**
 * A number as it was entered, every digit kept, in the reader's way:
 * 12,123,123. Given as text, as a filter keeps it, so a long one loses no
 * digit (Intl formats a numeric string exactly); anything else as it is.
 */
function exact(value: string): string {
  if (!/^-?\d+(\.\d+)?$/.test(value.trim())) return value;
  const format = new Intl.NumberFormat(locale(), { maximumFractionDigits: 20 }).format as unknown as (value: string) => string;
  return format(value.trim());
}
/** A metric as SQL writes it, the way BI tools show one: SUM(cost), COUNT(DISTINCT author), COUNT(*). */
const FUNCTIONS: Record<ChartAggregate, string> = {
  sum: "SUM",
  average: "AVG",
  median: "MEDIAN",
  min: "MIN",
  max: "MAX",
  count: "COUNT",
  distinct: "COUNT(DISTINCT",
};
export const COUNT_ROWS: ChartMetric = { column: null, aggregate: "count" };
/** A metric's total as SQL writes it, however it is shown. */
const metricName = (m: ChartMetric) =>
  !m.column ? "COUNT(*)" : m.aggregate === "distinct" ? `COUNT(DISTINCT ${m.column})` : `${FUNCTIONS[m.aggregate]}(${m.column})`;
/** Two metrics are the same when they total the same column the same way and show it the same way. */
const sameMetric = (a: ChartMetric, b: ChartMetric) => a.column === b.column && a.aggregate === b.aggregate && (a.show ?? null) === (b.show ?? null);
/**
 * How a metric's total can be shown, as Excel's and Power BI's Show Value As
 * offer it, in this order: its share of all, of its row or its column; a
 * running total, a moving average, a rank. Comparisons with an earlier
 * period are a group of their own (`COMPARED`).
 */
const SHOWS: MetricShow[] = ["shareOfAll", "shareOfRow", "shareOfColumn", "runningTotal", "movingAverage", "rank"];
/**
 * What a metric is compared with, as Quick BI offers it (PR 36): the period
 * before at the time's grain (日环比, 月环比…), the same day a week or a month
 * before (周同比, 月同比), or the same period a year before (年同比).
 */
type Against = "previous" | "weekBefore" | "monthBefore" | "yearBefore";
/** And what is shown of it: its value (具体数值), the difference (对比差值), the difference as a share of it (差值百分比). */
type Compared = "value" | "difference" | "percentDifference";
const COMPARED: Record<Against, Record<Compared, MetricShow>> = {
  previous: { value: "valueOfPrevious", difference: "changeFromPrevious", percentDifference: "growthFromPrevious" },
  weekBefore: { value: "valueOfWeekBefore", difference: "changeFromWeekBefore", percentDifference: "growthFromWeekBefore" },
  monthBefore: { value: "valueOfMonthBefore", difference: "changeFromMonthBefore", percentDifference: "growthFromMonthBefore" },
  yearBefore: { value: "valueOfYearBefore", difference: "changeFromYearBefore", percentDifference: "growthFromYearBefore" },
};
const COMPARED_AS: Compared[] = ["value", "difference", "percentDifference"];
/** Every way of showing a metric a chart may keep. */
const ALL_SHOWS: MetricShow[] = [...SHOWS, ...Object.values(COMPARED).flatMap((c) => Object.values(c))];
/** A way of showing as a comparison: with what, and what of it; none for the others. */
function comparisonOf(show: MetricShow | null | undefined): { against: Against; as: Compared } | undefined {
  if (!show) return undefined;
  for (const against of Object.keys(COMPARED) as Against[]) {
    const as = COMPARED_AS.find((c) => COMPARED[against][c] === show);
    if (as) return { against, as };
  }
  return undefined;
}
/**
 * The comparisons a chart offers, by its time's grain, as Quick BI's:
 * by the day, the day before, the same day a week, a month and a year
 * before; by the week, month or quarter, the one before and the same one a
 * year before; by the year, the year before. A day is the finest: none by
 * the hour or finer, none without the time along, none on a pie, a
 * treemap or a funnel.
 */
function comparisonsFor(spec: ChartSpec): Against[] {
  if (!spec.time || sliced(spec.chart)) return [];
  switch (spec.time.grain) {
    case "day":
      return ["previous", "weekBefore", "monthBefore", "yearBefore"];
    case "week":
    case "month":
    case "quarter":
      return ["previous", "yearBefore"];
    case "year":
      return ["previous"];
    default:
      return [];
  }
}
/** Shown as a part of a whole or a difference as a share: a percentage. */
const PERCENTS: MetricShow[] = ["shareOfAll", "shareOfRow", "shareOfColumn", "growthFromPrevious", "growthFromWeekBefore", "growthFromMonthBefore", "growthFromYearBefore"];
/**
 * The ways the chart's metrics can be shown: a share of the total once
 * anything is grouped; with dimensions both along and across, a share of a
 * row's or a column's total in a table, of a group's (the colours at one
 * place along) in a chart; the comparisons its time's grain offers; a
 * running total, a moving average and a rank over the groups along.
 */
function showsFor(spec: ChartSpec): MetricShow[] {
  const along = spec.time !== null || spec.dimensions.length > 0;
  const across = spec.pivots.length > 0 && !sliced(spec.chart);
  const plain = SHOWS.filter((show) => {
    if (show === "shareOfAll") return along || across;
    if (show === "shareOfRow") return along && across;
    if (show === "shareOfColumn") return along && across && spec.chart === "table";
    return along;
  });
  return [...plain, ...comparisonsFor(spec).flatMap((against) => COMPARED_AS.map((as) => COMPARED[against][as]))];
}
/** Where a metric is shown: the chart, and the grain of its time, which names a comparison (月环比). */
export interface Shown {
  chart: ChartKind;
  grain?: DateGrain;
}
export const shownOf = (spec: ChartSpec): Shown => ({ chart: spec.chart, grain: spec.time?.grain });
/** A comparison's name at the time's grain: 月环比, 年同比 (Month over Month, Same Month Last Year). */
const againstName = (against: Against, where: Shown) => x.against[against]?.[where.grain ?? "day"] ?? against;
/** What a comparison is with, at the time's grain: 上个月 (the month before). */
const earlierName = (against: Against, where: Shown) => x.earlier[against]?.[where.grain ?? "day"] ?? against;
/** A way of showing, in the words BI tools use (FineBI, Quick BI, Excel): a share of a row in a table is of a group in a chart. */
function showName(show: MetricShow, where: Shown): string {
  if (show === "shareOfRow" && where.chart !== "table") return x.shows.shareOfGroup ?? show;
  return x.shows[show] ?? show;
}
/**
 * A metric as the chart shows it: its total, and how it is shown when it is
 * not as it is; a comparison as Quick BI names it (GMV_日环比（具体数值）):
 * SUM(amount) 月环比（差值百分比）.
 */
export function shownName(m: ChartMetric, where: Shown): string {
  const compared = comparisonOf(m.show);
  if (compared) return x.comparedAs(metricName(m), againstName(compared.against, where), x.compared[compared.as] ?? compared.as);
  return m.show ? x.shownAs(metricName(m), showName(m.show, where)) : metricName(m);
}
const percent = (value: number) => new Intl.NumberFormat(locale(), { style: "percent", maximumFractionDigits: 1 }).format(value);
/** How a metric's values are written: a share or a difference as a share as a percentage. */
const formatOf = (m: ChartMetric | undefined) => (m?.show && PERCENTS.includes(m.show) ? percent : number);
/** An aggregate function as a choice: its name, and what it does in words. */
const functionName = (a: ChartAggregate) => `${a === "distinct" ? "COUNT DISTINCT" : FUNCTIONS[a]} · ${x.aggregates[a] ?? a}`;
/**
 * A value a group is keyed by, as the node writes it: a period in a standard
 * way (2026, 2026Q3, 2026-10, 2026-W40, 2026-10-05, 2026-10-05 22, …), or
 * the value itself.
 */
export function keyName(_level: ChartLevel | undefined, key: string | null): string {
  return key ?? x.blank;
}
/** A column a chart's groups are keyed by, as a heading: the time with its grain. */
const levelName = (level: ChartLevel) => (level.grain ? x.colAt(level.column, x.grains[level.grain] ?? level.grain) : level.column);

/**
 * A new chart: over the table's first column of time, by month, when it has
 * one (what is wanted most often, and a click on a month goes on from
 * there); else nothing chosen, so the table's rows.
 */
function newChart(table: AnalysisTable): ChartSpec {
  const time = shownFields(table).find((f) => isTime(f));
  return time
    ? { chart: "column", time: { column: time.name, grain: "month", range: "all" }, dimensions: [], pivots: [], metrics: [COUNT_ROWS], filters: [], metricFilters: [], sort: [], limit: null }
    : { chart: "table", time: null, dimensions: [], pivots: [], metrics: [], filters: [], metricFilters: [], sort: [], limit: null };
}

/** A range's parts as kept, only those it has: its ends, the last few of a unit, counted from the latest day. */
function spanParts(s: Partial<ChartDates> | undefined): Omit<ChartDates, "range"> {
  if (!s) return {};
  return {
    ...(typeof s.from === "string" && s.from ? { from: s.from } : {}),
    ...(typeof s.to === "string" && s.to ? { to: s.to } : {}),
    ...(typeof s.count === "number" ? { count: s.count } : {}),
    ...(s.unit && UNITS.includes(s.unit) ? { unit: s.unit } : {}),
    ...(s.latest === true ? { latest: true } : {}),
  };
}

/** A chart's description with every part present, or nothing if it is not one. */
export function chartOf(raw: unknown): ChartSpec | undefined {
  if (typeof raw !== "object" || raw === null) return undefined;
  // Charts saved before pivots were named so call them `compare`.
  const given = raw as Partial<ChartSpec> & { compare?: ChartDimension[] };
  if (!CHARTS.includes(given.chart as ChartKind)) return undefined;
  const list = <T,>(value: T[] | undefined): T[] => (Array.isArray(value) ? value : []);
  const time =
    given.time && [...GRAINS, ...TIMES_OF_DAY].includes(given.time.grain)
      ? { column: given.time.column, grain: given.time.grain, range: given.time.range ?? "all", ...spanParts(given.time) }
      : null;
  return {
    chart: given.chart as ChartKind,
    time,
    dimensions: list(given.dimensions).map((d) => ({ column: d.column })),
    pivots: list(given.pivots ?? given.compare).map((d) => ({ column: d.column })),
    metrics: list(given.metrics).map((m) => ({
      column: m.column ?? null,
      aggregate: m.aggregate,
      ...(m.show && ALL_SHOWS.includes(m.show) ? { show: m.show } : {}),
    })),
    filters: list(given.filters).map((f) => ({
      column: f.column,
      values: list(f.values),
      min: f.min ?? null,
      max: f.max ?? null,
      ...(f.minExclusive ? { minExclusive: true } : {}),
      ...(f.maxExclusive ? { maxExclusive: true } : {}),
      ...(f.exclude ? { exclude: true } : {}),
      ...(f.period ? { period: { grain: f.period.grain, key: f.period.key } } : {}),
      ...(f.text ? { text: { match: f.text.match, value: f.text.value } } : {}),
      ...(typeof f.empty === "boolean" ? { empty: f.empty } : {}),
      ...(f.dates ? { dates: { range: f.dates.range, ...spanParts(f.dates) } } : {}),
    })),
    metricFilters: list(given.metricFilters).map((f) => ({
      metric: f.metric,
      min: f.min ?? null,
      max: f.max ?? null,
      ...(f.minExclusive ? { minExclusive: true } : {}),
      ...(f.maxExclusive ? { maxExclusive: true } : {}),
      ...(f.exclude ? { exclude: true } : {}),
    })),
    // Rules in order; a chart saved before PR 36 kept one rule, or none.
    sort: rulesOf(given.sort as unknown),
    limit: given.limit === "all" || (typeof given.limit === "number" && given.limit > 0) ? given.limit : null,
  };
}

/**
 * A list of fields in the panel whose order can be changed, as Power BI's,
 * Tableau's and Superset's can: by dragging a field onto another, or with
 * Alt+↑ and Alt+↓. The two places of the dimensions take each other's.
 */
type FieldList = "dimensions" | "pivots" | "metrics" | "filters" | "metricFilters" | "sort";
const together = (a: FieldList, b: FieldList) => a === b || ((a === "dimensions" || a === "pivots") && (b === "dimensions" || b === "pivots"));
/**
 * What a field takes to be moved: dragged, and the keys. Where it goes is
 * the place it is dropped into that works out (`dropZone`), between which
 * fields the pointer is.
 */
type Movable = {
  draggable: boolean;
  onDragStart: (event: ReactDragEvent) => void;
  onDragEnd: () => void;
  onKeyDown: (event: ReactKeyboardEvent) => void;
  "data-move": FieldList;
  "data-drop"?: string;
  "data-dragged"?: string;
};

/** A rule of an order as a choice: `m:0` a metric by its place, `c:date` a column. */
const ruleKey = (rule: ChartSort) => (rule.metric !== undefined ? `m:${rule.metric}` : `c:${rule.column ?? ""}`);
const ruleOf = (key: string): Omit<ChartSort, "descending"> => (key.startsWith("m:") ? { metric: Number(key.slice(2)) } : { column: key.slice(2) });

/** An order as kept: rules in order, or one rule as charts saved before PR 36 keep it. */
function rulesOf(kept: unknown): ChartSort[] {
  const rules = Array.isArray(kept) ? kept : kept && typeof kept === "object" ? [kept] : [];
  return rules.flatMap((rule: Partial<ChartSort>): ChartSort[] =>
    typeof rule.metric === "number"
      ? [{ metric: rule.metric, descending: Boolean(rule.descending) }]
      : typeof rule.column === "string"
        ? [{ column: rule.column, descending: Boolean(rule.descending) }]
        : [],
  );
}

function viewsOf(table: AnalysisTable): View[] {
  return table.views.flatMap((view): View[] => {
    let spec: ChartSpec | undefined;
    try {
      spec = chartOf(JSON.parse(view.config));
    } catch {
      // Kept in a shape this app can't read: left out.
    }
    return spec
      ? [{ id: view.id, name: view.name || x.defaultChart, kept: view.name, spec, by: view.by ?? undefined, savedAtMs: view.savedAtMs }]
      : [];
  });
}

/** What a filter keeps, in a few words. */
function filterText(filter: ChartFilter): string {
  if (filter.period) return keyName({ column: filter.column, grain: filter.period.grain }, filter.period.key);
  if (typeof filter.empty === "boolean") return filter.empty ? x.ops.empty! : x.ops.notEmpty!;
  if (filter.text) return x.textChip(x.ops[filter.text.match] ?? filter.text.match, filter.text.value);
  if (filter.dates) return spanText(filter.dates);
  // True or false, as a toggle's filter reads.
  if (filter.values.length === 1 && !filter.exclude && (filter.values[0] === "true" || filter.values[0] === "false")) {
    return filter.values[0] === "true" ? x.ops.isTrue! : x.ops.isFalse!;
  }
  if (filter.values.length > 0) {
    const shown = filter.values.length <= 2 ? filter.values.join(", ") : x.chosenCount(filter.values.length);
    return filter.exclude ? x.notChip(shown) : shown;
  }
  return boundsText(filter) ?? x.anyValue;
}

/**
 * A number's condition, as Notion and Airtable write one: its symbol
 * (= ≠ > ≥ < ≤), or between two values (both kept).
 */
type NumberOp = "eq" | "ne" | "gt" | "ge" | "lt" | "le" | "between";
const NUMBER_OPS: NumberOp[] = ["eq", "ne", "gt", "ge", "lt", "le", "between"];
const SYMBOLS: Partial<Record<NumberOp, string>> = { eq: "=", ne: "≠", gt: ">", ge: "≥", lt: "<", le: "≤" };
/** A number's ends as a filter keeps them: either open, each kept or left out; or outside them. */
interface Bounds {
  min: string | null;
  max: string | null;
  minExclusive?: boolean;
  maxExclusive?: boolean;
  exclude?: boolean;
}
/** The condition a number's ends are: one value (=, ≠), one end (> ≥ < ≤), or both (between). */
function opOf(b: Bounds): NumberOp | undefined {
  if (b.min !== null && b.max !== null) return b.min === b.max && !b.minExclusive && !b.maxExclusive ? (b.exclude ? "ne" : "eq") : "between";
  if (b.min !== null) return b.minExclusive ? "gt" : "ge";
  if (b.max !== null) return b.maxExclusive ? "lt" : "le";
  return undefined;
}
/** A condition as the ends a filter keeps; none when it asks nothing yet. */
function boundsOf(op: NumberOp, value: string, upTo: string): Omit<Bounds, "exclude"> & { exclude?: true } | undefined {
  const v = value.trim();
  const to = upTo.trim();
  if (op === "between") return v === "" && to === "" ? undefined : { min: v === "" ? null : v, max: to === "" ? null : to };
  if (v === "") return undefined;
  switch (op) {
    case "eq":
      return { min: v, max: v };
    case "ne":
      return { min: v, max: v, exclude: true };
    case "gt":
      return { min: v, max: null, minExclusive: true };
    case "ge":
      return { min: v, max: null };
    case "lt":
      return { min: null, max: v, maxExclusive: true };
    case "le":
      return { min: null, max: v };
  }
}
/**
 * A number's condition in a few characters: > 10, ≠ 0; between two values in
 * words, as Looker writes one (5 to 10), a dash reading as a minus beside a
 * negative number.
 */
function boundsText(b: Bounds): string | undefined {
  const op = opOf(b);
  if (!op) return undefined;
  if (op === "between") return b.min !== null && b.max !== null ? x.rangeOf(exact(b.min), exact(b.max)) : undefined;
  return `${SYMBOLS[op]} ${exact((op === "lt" || op === "le" ? b.max : b.min) ?? "")}`;
}
/**
 * A number as typed, in the reader's way or not (1,200.5; 1.200,5 in
 * German; full-width digits), as a filter keeps it: 1200.5. None when it
 * is not a number.
 */
function typedNumber(text: string): string | undefined {
  const parts = new Intl.NumberFormat(locale()).formatToParts(12345.6);
  const group = parts.find((p) => p.type === "group")?.value ?? ",";
  const decimal = parts.find((p) => p.type === "decimal")?.value ?? ".";
  let t = text
    .trim()
    .replace(/[０-９]/g, (d) => String.fromCharCode(d.charCodeAt(0) - 0xfee0))
    .replace(/[－−]/g, "-")
    .replace(/．/g, ".")
    .replace(/，/g, ",")
    .replace(/[\s\u00a0\u202f']/g, "");
  if (!/\s/.test(group)) t = t.split(group).join("");
  if (decimal !== ".") t = t.replace(decimal, ".");
  t = t.replace(/^\+/, "").replace(/^(-?)\./, "$10.").replace(/\.$/, "");
  return /^-?\d+(\.\d+)?$/.test(t) ? t : undefined;
}
/** A number's condition as typed: its ends, nothing asked yet, or what is wrong with it. */
function numberCheck(op: NumberOp, value: string, upTo: string): { bounds?: ReturnType<typeof boundsOf>; problem?: string } {
  const read = (t: string) => (t.trim() === "" ? "" : typedNumber(t));
  const v = read(value);
  const to = op === "between" ? read(upTo) : "";
  if (v === undefined || to === undefined) return { problem: x.notNumber };
  if (op === "between" && v !== "" && to !== "" && Number(v) > Number(to)) return { problem: x.numberOrder };
  return { bounds: boundsOf(op, v, to) };
}
/** A filter in the filter bar: its column, then what it keeps (amount > 10, city: Porto). */
const pillText = (name: string, kept: string) => (/^[=≠<>≤≥]/.test(kept) ? `${name} ${kept}` : x.pill(name, kept));
const emptyFilter = (column: string): ChartFilter => ({ column, values: [], min: null, max: null });
/** Whether a filter keeps only some rows: one just added, with no condition yet, keeps every row. */
const asks = (f: ChartFilter) =>
  f.values.length > 0 || f.min !== null || f.max !== null || Boolean(f.period || f.text || f.dates) || typeof f.empty === "boolean";
/** Days from one to another, either end open, in words: 2026-11-19 to 2026-11-25, on or after 2026-11-19. */
function daysText(from?: string | null, to?: string | null): string {
  if (from && to) return x.rangeOf(from, to);
  if (from) return x.fromDay(from);
  if (to) return x.toDay(to);
  return x.ranges.all ?? "";
}

/** A range of a column of time, as a chart's time or a filter keeps it. */
type Span = ChartDates;
/** A range in a few words: one of the ranges, the last few of a unit, or one's own days; from the latest day when so. */
function spanText(span: Span): string {
  const text =
    span.range === "custom"
      ? daysText(span.from, span.to)
      : span.range === "last" && span.count && span.unit
        ? x.lastOf(span.count, span.unit)
        : (x.ranges[span.range] ?? span.range);
  return span.latest && span.range !== "all" && span.range !== "custom" ? x.fromLatest(text) : text;
}
/** A range as it is being edited: what is typed and chosen, read only when done. */
interface RangeDraft {
  range: TimeRange;
  count: string;
  unit: RangeUnit;
  latest: boolean;
  from?: string;
  to?: string;
  fromTime: string;
  toTime: string;
}
const draftOf = (span: Span | undefined, start: TimeRange): RangeDraft => ({
  range: span?.range ?? start,
  count: String(span?.count ?? 3),
  unit: span?.unit ?? "month",
  latest: Boolean(span?.latest),
  from: span?.from?.slice(0, 10),
  to: span?.to?.slice(0, 10),
  fromTime: span?.from?.slice(11, 16) ?? "",
  toTime: span?.to?.slice(11, 16) ?? "",
});
/** The range a draft is: none when it keeps everything, or what is wrong with it. */
function spanOf(d: RangeDraft): { span?: Span; problem?: string } {
  const latest = d.latest ? { latest: true } : {};
  if (d.range === "all") return {};
  if (d.range === "custom") {
    const end = (day: string | undefined, time: string) => (day ? (time ? `${day} ${time}` : day) : undefined);
    const from = end(d.from, d.fromTime);
    const to = end(d.to, d.toTime);
    if (!from && !to) return {};
    return { span: { range: "custom", ...(from ? { from } : {}), ...(to ? { to } : {}) } };
  }
  if (d.range === "last") {
    const count = Number(typedNumber(d.count));
    if (!Number.isInteger(count) || count < 1 || count > 1000) return { problem: x.lastCountNote };
    return { span: { range: "last", count, unit: d.unit, ...latest } };
  }
  return { span: { range: d.range, ...latest } };
}

/**
 * A range edited: one of the ranges, grouped as Power BI's are; the last
 * few of a unit; one's own days, with times for a timestamp; and whether
 * it is counted from the latest day in the data rather than today.
 */
function RangeFields({ draft, onDraft, all, timestamp }: { draft: RangeDraft; onDraft: (next: RangeDraft) => void; all: boolean; timestamp: boolean }) {
  const set = (part: Partial<RangeDraft>) => onDraft({ ...draft, ...part });
  const options = [
    ...(all ? [{ value: "all", label: x.ranges.all ?? "all" }] : []),
    ...RELATIVE.map((r) => ({ value: r, label: x.ranges[r] ?? r, group: x.rangeGroups.relative })),
    ...CALENDAR.map((r) => ({ value: r, label: x.ranges[r] ?? r, group: x.rangeGroups.calendar })),
    // One's own days, on their own after the groups.
    { value: "custom", label: x.ranges.custom ?? "custom" },
  ];
  const relative = draft.range !== "all" && draft.range !== "custom";
  const { problem } = spanOf(draft);
  return (
    <>
      <Select label={x.range} value={draft.range} onChange={(value) => set({ range: value as TimeRange })} options={options} />
      {draft.range === "last" && (
        <div className="screen-explorer__last">
          <label className="oik-field">
            <span className="oik-field__label">{x.lastCount}</span>
            <input
              className="oik-input"
              type="text"
              inputMode="numeric"
              value={draft.count}
              aria-invalid={problem ? true : undefined}
              onChange={(e) => set({ count: e.target.value })}
            />
          </label>
          <Select label={x.lastUnit} value={draft.unit} onChange={(value) => set({ unit: value as RangeUnit })} options={UNITS.map((u) => ({ value: u, label: x.units[u] ?? u }))} />
        </div>
      )}
      {problem && <p className="screen-explorer__wrong">{problem}</p>}
      {draft.range === "custom" && (
        <div className="screen-explorer__days">
          {(
            [
              ["from", x.rangeFrom, "fromTime", x.startTime],
              ["to", x.rangeTo, "toTime", x.endTime],
            ] as const
          ).map(([end, label, time, timeLabel]) => (
            <div key={end} className="screen-explorer__moment">
              <DateField
                label={label}
                value={draft[end]}
                min={end === "to" ? draft.from : undefined}
                max={end === "from" ? draft.to : undefined}
                near={end === "to" ? draft.from : draft.to}
                locale={locale()}
                words={dayWords()}
                onChange={(day) => set({ [end]: day ?? undefined })}
              />
              {timestamp && draft[end] && (
                <label className="oik-field">
                  <span className="oik-field__label">{timeLabel}</span>
                  <input className="oik-input" type="time" value={draft[time]} onChange={(e) => set({ [time]: e.target.value })} />
                </label>
              )}
            </div>
          ))}
        </div>
      )}
      {relative && <Checkbox label={x.latest} checked={draft.latest} onChange={(latest) => set({ latest })} />}
      {relative && draft.latest && <p className="screen-help">{x.latestNote}</p>}
    </>
  );
}
/** What the app's calendar says, in the app's words. */
const dayWords = () => ({
  none: x.anyDay,
  previous: x.previousMonth,
  next: x.nextMonth,
  today: x.today,
  clear: x.clearDay,
  month: x.month,
  year: x.year,
  typed: x.typeDay,
  invalid: x.invalidDay,
});

/** A drill into a group, as an edit of the description. */
export type Step =
  | { zoom: { column: string; grain: DateGrain; key: string; to: DateGrain } }
  | { by: string; keep: [string, string][]; period?: { column: string; grain: DateGrain; key: string } };

export function drilled(spec: ChartSpec, step: Step): ChartSpec {
  // A filter replaces another on the same column.
  let filters = spec.filters;
  const only = (filter: ChartFilter) => {
    filters = [...filters.filter((f) => f.column !== filter.column), filter];
  };
  if ("zoom" in step) {
    const { column, grain, key, to } = step.zoom;
    only({ ...emptyFilter(column), period: { grain, key } });
    return { ...spec, filters, time: spec.time ? { ...spec.time, grain: to } : null };
  }
  for (const [column, value] of step.keep) only({ ...emptyFilter(column), values: [value] });
  if (step.period) only({ ...emptyFilter(step.period.column), period: { grain: step.period.grain, key: step.period.key } });
  const metrics = spec.metrics.length > 0 ? spec.metrics : [COUNT_ROWS];
  return { ...spec, filters, metrics, time: null, dimensions: [{ column: step.by }], limit: null, sort: spec.sort.length > 0 ? spec.sort : [{ metric: 0, descending: true }] };
}

/**
 * What a group of a chart can be drilled into, as a menu: its period
 * zoomed into, when the time can go finer, or broken down by a column not
 * in use. The analysis explorer and a Home card offer the same.
 */
export function drillItems(
  columns: ChartLevel[],
  keys: (string | null)[],
  { timestamp, by, drill }: { timestamp: boolean; by: Field[]; drill: (label: string, step: Step) => void },
): MenuItem[] {
  const items: MenuItem[] = [];
  const t = columns.findIndex((c) => c.grain);
  const period = t >= 0 && keys[t] !== null ? { column: columns[t]!.column, grain: columns[t]!.grain!, key: keys[t]! } : undefined;
  const to = period ? finerOf(period.grain, timestamp) : undefined;
  if (period && to) {
    const name = keyName(columns[t], period.key);
    items.push({ label: x.zoomInto(name), onSelect: () => drill(name, { zoom: { ...period, to } }) });
  }
  const keep = columns.flatMap((c, j): [string, string][] => (c.grain || keys[j] === null ? [] : [[c.column, keys[j]!]]));
  const label = columns.map((c, j) => keyName(c, keys[j] ?? null)).join(" / ");
  for (const f of by) {
    items.push({ label: x.breakDownBy(f.name), onSelect: () => drill(x.drillStep(label, f.name), { by: f.name, keep, period }) });
  }
  return items;
}

/** The drills that led to a chart, each a way back to the chart as it was there. */
export function DrillPath({ steps, onBack }: { steps: { label: string }[]; onBack: (to: number) => void }) {
  return (
    <nav className="screen-explorer__path" aria-label={x.drillPath}>
      {[x.drillAll, ...steps.map((s) => s.label)].map((name, j) =>
        j < steps.length ? (
          <span key={j} className="screen-explorer__step">
            <button type="button" onClick={() => onBack(j)}>
              {name}
            </button>
            <Icon name="chevron" />
          </span>
        ) : (
          <span key={j} className="screen-explorer__step screen-explorer__step--here" aria-current="location" translate="no">
            {name}
          </span>
        ),
      )}
    </nav>
  );
}

/**
 * A description made whole: an order and a number for what is along; rows
 * counted when grouped; a pie's, a treemap's or a funnel's pivots among its
 * slices.
 */
export function settle(made: ChartSpec): ChartSpec {
  const next = { ...made };
  if (sliced(next.chart) && next.pivots.length > 0) {
    next.dimensions = [...next.dimensions, ...next.pivots];
    next.pivots = [];
  }
  // An order and a number of groups are for what is along: the time, the dimensions.
  if (next.time === null && next.dimensions.length === 0) {
    next.sort = [];
    next.limit = null;
  }
  const grouped = next.time !== null || next.dimensions.length > 0 || next.pivots.length > 0;
  if (grouped && next.metrics.length === 0) next.metrics = [COUNT_ROWS];
  // By the year, the same period a year before is the year before: one
  // comparison, 年环比 (charts saved by PR 34 kept it as the year before).
  if (next.time?.grain === "year" && next.metrics.some((m) => comparisonOf(m.show)?.against === "yearBefore")) {
    next.metrics = next.metrics.map((m) => {
      const compared = comparisonOf(m.show);
      return compared?.against === "yearBefore" ? { ...m, show: COMPARED.previous[compared.as] } : m;
    });
  }
  // A way of showing a metric that the chart no longer allows goes: a
  // comparison without the time, or by the hour; the same day a week or a
  // month before once the time is not by the day. The period before and
  // the year before follow the grain (日环比 becomes 月环比).
  const shows = showsFor(next);
  if (next.metrics.some((m) => m.show && !shows.includes(m.show))) {
    next.metrics = next.metrics.map((m) => (m.show && !shows.includes(m.show) ? { column: m.column, aggregate: m.aggregate } : m));
  }
  // A filter on a metric goes with its metric.
  next.metricFilters = next.metricFilters.filter((f) => f.metric < next.metrics.length);
  // A rule of the order goes by a metric the chart has or a column along it
  // (the time, a dimension); one that no longer does goes.
  const along = new Set([next.time?.column, ...next.dimensions.map((d) => d.column)]);
  next.sort = next.sort.filter((rule) => (rule.metric !== undefined ? rule.metric < next.metrics.length : rule.column !== undefined && along.has(rule.column)));
  return next;
}

/**
 * A description fitted to the table's columns as they are read now: a
 * column's type may have changed since it was made (a time read as text, a
 * number as text). What no longer fits is left out, the time, a total, a
 * filter, a column gone, so the chart can still be drawn, as edited.
 */
export function fitted(spec: ChartSpec, table: AnalysisTable): ChartSpec {
  const field = (name: string | null) => fieldOf(table, name);
  const there = (name: string) => field(name) !== undefined && name !== "_source_file";
  const counts = (m: ChartMetric) => m.aggregate === "count" || m.aggregate === "distinct";
  const next: ChartSpec = {
    ...spec,
    // A time read as a date has no hours: its finest grain is the day.
    time:
      spec.time && isTime(field(spec.time.column))
        ? TIMES_OF_DAY.includes(spec.time.grain) && !isTimestamp(field(spec.time.column))
          ? { ...spec.time, grain: "day" }
          : spec.time
        : null,
    dimensions: spec.dimensions.filter((d) => there(d.column) && d.column !== spec.time?.column),
    pivots: spec.pivots.filter((d) => there(d.column)),
    metrics: spec.metrics.filter((m) => m.column === null || (there(m.column) && (counts(m) || isNumber(field(m.column))))),
    filters: spec.filters.filter(
      (f) =>
        there(f.column) &&
        (!f.period || isTime(field(f.column))) &&
        (!f.dates || isTime(field(f.column))) &&
        (!f.text || isText(field(f.column))) &&
        ((f.min === null && f.max === null) || isNumber(field(f.column))),
    ),
  };
  return JSON.stringify(next) === JSON.stringify(spec) ? spec : settle(next);
}

/**
 * One chosen part of a chart (a dimension, a metric, a filter), a row of
 * its own: its name, which opens what can be chosen of it (a way to total)
 * or does `onOpen` (a filter's dialog), and a cross that removes it.
 */
function Chip({
  text,
  over,
  wraps,
  on,
  label,
  items,
  onOpen,
  onRemove,
  removeLabel,
  movable,
  pill,
}: {
  text: string;
  /**
   * What it is about, named above it as a field's label is (a filter's
   * column): the text in the box then wraps as long as it is, the × and the
   * chevron on its first line, as a select has its arrow by its value.
   */
  over?: string;
  /** Its text wraps as long as it is, with no name above (a filter in the filter bar). */
  wraps?: boolean;
  /** In effect (a filter that keeps only some rows): set apart, as Metabase's and Notion's filters are. */
  on?: boolean;
  label: string;
  items?: MenuItem[];
  onOpen?: () => void;
  /** None when it can't be removed (the one metric of a grouped chart). */
  onRemove?: () => void;
  removeLabel: string;
  /** What moves it: dragged onto another field, or Alt+↑ and Alt+↓. */
  movable?: Movable;
  /** A pill of the filter bar: what its popover finds it by. */
  pill?: string;
}) {
  const wrap = over !== undefined || Boolean(wraps);
  const chip = (
    <span
      className={["screen-explorer__chip", wrap && "screen-explorer__chip--wrap", on && "screen-explorer__chip--on"].filter(Boolean).join(" ")}
      // On a field the × is inside its box, before the chevron when there is one.
      data-x={wrap && onRemove ? (items || onOpen ? "beside" : "end") : undefined}
      data-pill={pill}
    >
      {items ? (
        <Menu label={label} trigger={{ chip: true, text, wrap }} items={items} />
      ) : (
        <button
          type="button"
          className={wrap ? "oik-menu__chip oik-menu__chip--wrap" : "oik-menu__chip"}
          title={label}
          aria-label={label}
          onClick={onOpen}
          disabled={!onOpen}
        >
          <span className="oik-menu__shown">{text}</span>
          {onOpen && <Icon name="chevron" />}
        </button>
      )}
      {onRemove && (
        <button type="button" className="screen-explorer__chip-x" aria-label={removeLabel} title={removeLabel} onClick={onRemove}>
          <Icon name="close" />
        </button>
      )}
    </span>
  );
  // Moved in a box of its own, its handle in the margin beside it, shown
  // on pointing at it as Notion's blocks show theirs; the line saying where
  // it goes is drawn outside the chip, which clips what it holds.
  if (over === undefined)
    return movable ? (
      <div className="screen-explorer__movable" {...movable}>
        <Grip />
        {chip}
      </div>
    ) : (
      chip
    );
  return (
    <div className="screen-explorer__field" {...movable}>
      {/* The box's own label says it again, with what choosing does. */}
      <span className="screen-explorer__field-name" aria-hidden="true">
        {over}
      </span>
      {chip}
    </div>
  );
}

/** A field's handle, by which it is dragged: in the margin beside it, seen when pointed at. */
function Grip() {
  return (
    <span className="screen-explorer__grip" aria-hidden="true">
      <Icon name="drag" />
    </span>
  );
}

/**
 * Add a metric: how it is totalled, then of which column (only those it can
 * total), with what that means. The number of rows needs no column.
 */
function AddMetric({
  table,
  taken,
  onAdd,
  onClose,
}: {
  table: AnalysisTable;
  taken: ChartMetric[];
  onAdd: (metric: ChartMetric) => void;
  onClose: () => void;
}) {
  const fields = shownFields(table);
  const numbers = fields.filter((f) => isNumber(f));
  const ways: ("rows" | ChartAggregate)[] = ["rows", ...(numbers.length > 0 ? NUMBER_AGGREGATES : OTHER_AGGREGATES)];
  const usableFor = (w: "rows" | ChartAggregate) => (w === "rows" ? [] : OTHER_AGGREGATES.includes(w) ? fields : numbers);
  const free = (w: "rows" | ChartAggregate, column: string | null) =>
    !taken.some((m) => sameMetric(m, w === "rows" ? COUNT_ROWS : { column, aggregate: w }));
  // The first metric not in the chart yet: a sum of a number, else a count.
  type Choice = { how: "rows" | ChartAggregate; column: string | null };
  const choices: Choice[] = ways.flatMap((w): Choice[] =>
    w === "rows" ? [{ how: w, column: null }] : usableFor(w).map((f) => ({ how: w, column: f.name })),
  );
  const first = [...choices.filter((c) => c.how === "sum"), ...choices.filter((c) => c.how !== "sum")].find((c) => free(c.how, c.column));
  const [how, setHow] = useState<"rows" | ChartAggregate>(first?.how ?? "rows");
  const usable = usableFor(how);
  const [column, setColumn] = useState<string>(first?.column ?? usable[0]?.name ?? "");
  const chosen = usable.some((f) => f.name === column) ? column : (usable[0]?.name ?? "");
  const metric: ChartMetric = how === "rows" ? COUNT_ROWS : { column: chosen, aggregate: how };
  const already = taken.some((m) => sameMetric(m, metric));
  return (
    <Dialog
      title={x.addMetricTitle}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={already || (how !== "rows" && !chosen)} onClick={() => onAdd(metric)}>
            {x.add}
          </Button>
        </>
      }
    >
      <div className="screen-explorer__metric-form">
        <Select
          label={x.totalledBy}
          value={how}
          onChange={(value) => setHow(value as "rows" | ChartAggregate)}
          options={ways.map((w) => ({ value: w, label: w === "rows" ? `COUNT(*) · ${x.rowCount}` : functionName(w) }))}
        />
        {how !== "rows" && (
          <Select label={x.column} value={chosen} onChange={setColumn} options={usable.map((f) => ({ value: f.name, label: f.name }))} />
        )}
        <p className="screen-help">{x.aggregateNotes[how]}</p>
        <p className="screen-explorer__will" translate="no">
          {already ? x.already : x.willAdd(metricName(metric))}
        </p>
      </div>
    </Dialog>
  );
}

/** Name a chart: saved the first time, saved as another, or renamed. */
function NameView({
  title,
  start,
  hint,
  busy,
  error,
  onSave,
  onClose,
}: {
  title: string;
  start: string;
  hint?: string;
  busy: boolean;
  error?: string;
  onSave: (name: string) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(start);
  const ready = name.trim().length > 0 && !busy;
  return (
    <Dialog
      title={title}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={!ready} onClick={() => onSave(name.trim())}>
            {busy ? x.saving : strings.common.save}
          </Button>
        </>
      }
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (ready) onSave(name.trim());
        }}
      >
        <TextField label={x.viewName} name="view-name" value={name} onChange={setName} hint={hint} autoFocus selectOnFocus />
      </form>
      {error && <ErrorText>{error}</ErrorText>}
    </Dialog>
  );
}

/**
 * A chart's time range, by its pill: the ranges of a column of time and
 * All Time. Done (or Enter) sets it; Cancel, Escape or a click elsewhere
 * leaves it as it was.
 */
function TimePopover({
  time,
  timestamp,
  anchor,
  onApply,
  onClose,
}: {
  time: ChartTime;
  timestamp: boolean;
  anchor: () => HTMLElement | null;
  onApply: (span: Span) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState(() => draftOf(time, "all"));
  const { span, problem } = spanOf(draft);
  const apply = () => {
    if (!problem) onApply(span ?? { range: "all" });
  };
  return (
    <Popover
      anchor={anchor}
      label={x.rangeFor(time.column)}
      onSubmit={apply}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" type="submit" disabled={Boolean(problem)}>
            {strings.common.done}
          </Button>
        </>
      }
    >
      <RangeFields draft={draft} onDraft={setDraft} all timestamp={timestamp} />
    </Popover>
  );
}

/** How a filter keeps rows: a condition, as BI tools ask for one. */
type FilterHow = "is" | "isNot" | TextMatch | "empty" | "notEmpty" | NumberOp | "dates" | "isTrue" | "isFalse";

/**
 * A filter on a column, by its pill, as Metabase's and Notion's open: first
 * its condition, offered by what the column holds (text, numbers, time,
 * true or false), then what the condition needs: values ticked (searched
 * among all the column's values), some text, a number or two, a range.
 * Done (or Enter) sets it; Cancel, Escape or a click elsewhere leaves it,
 * and a filter just added goes.
 */
function FilterPopover({
  space,
  table,
  was,
  anchor,
  onApply,
  onClose,
}: {
  space: string;
  table: AnalysisTable;
  was: ChartFilter;
  anchor: () => HTMLElement | null;
  /** The filter as set; nothing when it keeps everything. */
  onApply: (next: ChartFilter | undefined) => void;
  onClose: () => void;
}) {
  const client = useClient();
  const field = fieldOf(table, was.column);
  const hows: FilterHow[] = isNumber(field)
    ? [...NUMBER_OPS, "empty", "notEmpty"]
    : isTime(field)
      ? ["dates", "empty", "notEmpty"]
      : isBoolean(field)
        ? ["isTrue", "isFalse", "empty", "notEmpty"]
        : isText(field)
          ? ["is", "isNot", "contains", "notContains", "startsWith", "endsWith", "empty", "notEmpty"]
          : ["is", "isNot", "empty", "notEmpty"];
  const truth = was.values.length === 1 && !was.exclude && isBoolean(field) ? (was.values[0] === "true" ? "isTrue" : "isFalse") : undefined;
  const [how, setHow] = useState<FilterHow>(
    typeof was.empty === "boolean"
      ? was.empty
        ? "empty"
        : "notEmpty"
      : (truth ??
          (was.text
            ? was.text.match
            : was.dates
              ? "dates"
              : was.values.length > 0
                ? was.exclude
                  ? "isNot"
                  : "is"
                : (opOf(was) ?? hows[0]!))),
  );
  const listing = how === "is" || how === "isNot";
  const [values, setValues] = useState(was.values);
  const [offered, setOffered] = useState<string[]>();
  const [sought, setSought] = useState("");
  // One value, or the first of two (between); the second, up to which.
  const [value, setValue] = useState((opOf(was) === "lt" || opOf(was) === "le" ? was.max : was.min) ?? "");
  const [upTo, setUpTo] = useState(was.max ?? "");
  const [typed, setTyped] = useState(was.text?.value ?? "");
  const [draft, setDraft] = useState(() => draftOf(was.dates, "last30Days"));

  // The values to tick, asked of the node as the search changes (a moment
  // after the last key), among all of the column's values.
  const search = sought.trim();
  useEffect(() => {
    if (!listing) return;
    let stale = false;
    const ask = () =>
      client.analysisValues({ space, table: table.name, column: was.column, ...(search ? { search } : {}) }).then(
        (list) => !stale && setOffered(list),
        () => !stale && setOffered([]),
      );
    const wait = window.setTimeout(ask, search ? 250 : 0);
    return () => {
      stale = true;
      window.clearTimeout(wait);
    };
  }, [client, space, table.name, was.column, listing, search]);

  const numbers = NUMBER_OPS.includes(how as NumberOp) ? numberCheck(how as NumberOp, value, upTo) : undefined;
  const dates = how === "dates" ? spanOf(draft) : undefined;
  const problem = numbers?.problem ?? dates?.problem;
  const apply = () => {
    if (problem) return;
    const base = emptyFilter(was.column);
    switch (how) {
      case "is":
        return onApply(values.length > 0 ? { ...base, values } : undefined);
      case "isNot":
        return onApply(values.length > 0 ? { ...base, values, exclude: true } : undefined);
      case "isTrue":
        return onApply({ ...base, values: ["true"] });
      case "isFalse":
        return onApply({ ...base, values: ["false"] });
      case "empty":
        return onApply({ ...base, empty: true });
      case "notEmpty":
        return onApply({ ...base, empty: false });
      case "eq":
      case "ne":
      case "gt":
      case "ge":
      case "lt":
      case "le":
      case "between":
        return onApply(numbers?.bounds ? { ...base, ...numbers.bounds } : undefined);
      case "dates":
        return onApply(dates?.span ? { ...base, dates: dates.span } : undefined);
      default:
        return onApply(typed.trim() ? { ...base, text: { match: how, value: typed.trim() } } : undefined);
    }
  };
  const matches = (v: string) => v.toLocaleLowerCase().includes(search.toLocaleLowerCase());
  // Those ticked first (still there when the search leaves them out of what the node sends), then the rest.
  const found = [...new Set([...was.values.filter(matches), ...(offered ?? [])])];
  const toggle = (value: string, on: boolean) => setValues(on ? [...values, value] : values.filter((v) => v !== value));
  const ticked = found.filter((v) => values.includes(v)).length;
  const tickAll = (on: boolean) => setValues(on ? [...new Set([...values, ...found])] : values.filter((v) => !found.includes(v)));
  // The node sends the first values only: past them, a search finds the others.
  const capped = offered !== undefined && offered.length >= OFFERED;

  return (
    <Popover
      anchor={anchor}
      label={x.filterOn(was.column)}
      onSubmit={apply}
      onClose={onClose}
      footer={
        <>
          {listing && values.length > 0 && <Button onClick={() => setValues([])}>{x.clearValues}</Button>}
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" type="submit" disabled={Boolean(problem)}>
            {strings.common.done}
          </Button>
        </>
      }
    >
      <div className="screen-explorer__filter">
        <Select label={x.filterHow} value={how} onChange={(next) => setHow(next as FilterHow)} options={hows.map((h) => ({ value: h, label: SYMBOLS[h as NumberOp] ?? x.ops[h] ?? h }))} />
        {listing ? (
          <>
            {(search !== "" || (offered?.length ?? 0) > 8) && (
              <TextField label={x.searchValues} name="filter-search" value={sought} onChange={setSought} />
            )}
            <p className="screen-help">{values.length > 0 ? x.chosenCount(values.length) : x.anyValue}</p>
            {offered === undefined ? (
              <div className="screen-explorer__filter-loading oik-skel" aria-hidden="true" />
            ) : found.length === 0 ? (
              <p className="screen-help">{x.noValues}</p>
            ) : (
              <>
                {found.length > 1 && (
                  <div className="screen-explorer__all">
                    <Checkbox label={x.selectAll} checked={ticked === found.length} indeterminate={ticked > 0 && ticked < found.length} onChange={tickAll} />
                  </div>
                )}
                <ul className="screen-explorer__filter-values" aria-label={x.filterOn(was.column)}>
                  {found.map((value) => (
                    <li key={value}>
                      <Checkbox label={<span translate="no">{value}</span>} checked={values.includes(value)} onChange={(on) => toggle(value, on)} />
                    </li>
                  ))}
                </ul>
                {capped && <p className="screen-help">{x.valuesCapped(OFFERED)}</p>}
              </>
            )}
          </>
        ) : NUMBER_OPS.includes(how as NumberOp) ? (
          <NumberFields op={how as NumberOp} value={value} upTo={upTo} onValue={setValue} onUpTo={setUpTo} problem={problem} />
        ) : how === "dates" ? (
          <RangeFields draft={draft} onDraft={setDraft} all={false} timestamp={isTimestamp(field)} />
        ) : how === "empty" || how === "notEmpty" ? (
          isText(field) && <p className="screen-help">{x.emptyTextNote}</p>
        ) : how === "isTrue" || how === "isFalse" ? null : (
          <TextField label={x.textValue} name="filter-text" value={typed} onChange={setTyped} />
        )}
      </div>
    </Popover>
  );
}

/** A number's value, or two for between: typed as the reader writes numbers, and what is wrong with them. */
function NumberFields({
  op,
  value,
  upTo,
  onValue,
  onUpTo,
  problem,
}: {
  op: NumberOp;
  value: string;
  upTo: string;
  onValue: (value: string) => void;
  onUpTo: (value: string) => void;
  problem?: string;
}) {
  const fields: [string, string, (value: string) => void][] =
    op === "between"
      ? [
          [x.numberFrom, value, onValue],
          [x.numberTo, upTo, onUpTo],
        ]
      : [[x.numberValue, value, onValue]];
  return (
    <>
      <div className="screen-explorer__range">
        {fields.map(([label, typed, set]) => (
          <label key={label} className="oik-field">
            <span className="oik-field__label">{label}</span>
            <input
              className="oik-input"
              type="text"
              inputMode="decimal"
              value={typed}
              placeholder={op === "between" ? x.anyValue : undefined}
              aria-invalid={problem && typed.trim() !== "" ? true : undefined}
              onChange={(event) => set(event.target.value)}
            />
          </label>
        ))}
      </div>
      {problem && <p className="screen-explorer__wrong" role="alert">{problem}</p>}
    </>
  );
}

/** Keep the groups whose total of a metric meets a condition (= ≠ > ≥ < ≤, between): after grouping, as SQL's HAVING. */
function MetricFilterPopover({
  name,
  was,
  anchor,
  onApply,
  onClose,
}: {
  name: string;
  was: ChartMetricFilter;
  anchor: () => HTMLElement | null;
  onApply: (next: ChartMetricFilter | undefined) => void;
  onClose: () => void;
}) {
  const [op, setOp] = useState<NumberOp>(opOf(was) ?? "ge");
  const [value, setValue] = useState((opOf(was) === "lt" || opOf(was) === "le" ? was.max : was.min) ?? "");
  const [upTo, setUpTo] = useState(was.max ?? "");
  const { bounds, problem } = numberCheck(op, value, upTo);
  const apply = () => {
    if (!problem) onApply(bounds ? { metric: was.metric, ...bounds } : undefined);
  };
  return (
    <Popover
      anchor={anchor}
      label={x.filterOn(name)}
      onSubmit={apply}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" type="submit" disabled={Boolean(problem)}>
            {strings.common.done}
          </Button>
        </>
      }
    >
      <div className="screen-explorer__filter">
        <p className="screen-help">{x.metricFilterNote}</p>
        <Select label={x.filterHow} value={op} onChange={(next) => setOp(next as NumberOp)} options={NUMBER_OPS.map((o) => ({ value: o, label: SYMBOLS[o] ?? x.ops[o] ?? o }))} />
        <NumberFields op={op} value={value} upTo={upTo} onValue={setValue} onUpTo={setUpTo} problem={problem} />
      </div>
    </Popover>
  );
}

/** The query a chart ran, for those who want to read it, with the value each placeholder is bound to. */
function QueryDialog({ query, onClose }: { query: ChartQuery; onClose: () => void }) {
  const toast = useToast();
  const copy = async () => {
    // Highest first, so that ?1 is not read inside ?10.
    const runnable = query.params.reduceRight((sql, value, i) => sql.replaceAll(new RegExp(`\\?${i + 1}(?!\\d)`, "g"), value), query.sql);
    try {
      await navigator.clipboard.writeText(runnable);
      toast(x.sqlCopied);
    } catch {
      // No clipboard here: the text can still be selected.
    }
  };
  return (
    <Dialog
      title={x.sqlTitle}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={() => void copy()}>{x.copySql}</Button>
          <Button variant="primary" onClick={onClose}>
            {strings.common.done}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{x.sqlBody}</p>
      <pre className="screen-explorer__sql" translate="no">
        {query.sql}
      </pre>
      {query.params.length > 0 && (
        <>
          <h3 className="oik-label">{x.params}</h3>
          <ol className="screen-explorer__params" translate="no">
            {query.params.map((param, i) => (
              <li key={i}>
                <span>?{i + 1}</span>
                <code>{param}</code>
              </li>
            ))}
          </ol>
        </>
      )}
    </Dialog>
  );
}

/**
 * A chart's result as a table: its rows, the time and each dimension along,
 * then the metrics, under each pivoted value when there are any (a pivot
 * table's columns). A group opens what can be done with it.
 */
export function ResultTable({
  result,
  metrics,
  grain,
  onPick,
  canPick,
  maxRows,
  label,
}: {
  result: ChartResult;
  metrics: ChartMetric[];
  /** The time's grain, which names a change from the period before. */
  grain?: DateGrain;
  onPick?: (group: number, at: { x: number; y: number }) => void;
  /** Whether a group has anything to do (a row whose period is blank and nothing to go by has not). */
  canPick?: (group: number) => boolean;
  /** A read-only card shows only the rows that fit; the rest are counted below it. */
  maxRows?: number;
  label?: string;
}) {
  if (result.rows) {
    return (
      <div className="screen-explorer__table" role={maxRows === undefined ? undefined : "region"} aria-label={label} tabIndex={maxRows === undefined ? undefined : 0}>
        <table>
          <thead>
            <tr>
              {result.rows.columns.map((name) => (
                <th key={name} translate="no">
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {result.rows.rows.slice(0, maxRows ?? result.rows.rows.length).map((row, i) => (
              <tr key={i}>
                {row.map((cell, j) => (
                  <td key={j} translate="no">
                    {cell ?? ""}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    );
  }
  const columns = result.columns;
  const pivoted = result.series.some((s) => s.pivot.length > 0);
  const many = metrics.length > 1;
  const pivotName = (values: (string | null)[]) => values.map((v) => v ?? x.blank).join(" / ");
  // Pivoted values: one metric over them all, or each value over its metrics.
  const values = [...new Map(result.series.map((s) => [JSON.stringify(s.pivot), s.pivot])).values()];
  const pads = Math.max(columns.length, 1);
  return (
    <div className="screen-explorer__table" role={maxRows === undefined ? undefined : "region"} aria-label={label} tabIndex={maxRows === undefined ? undefined : 0}>
      <table>
        <thead>
          {pivoted && (
            <tr className="screen-explorer__over">
              {Array.from({ length: pads }, (_, i) => (
                <th key={i} aria-hidden="true" />
              ))}
              {many ? (
                values.map((v) => (
                  <th key={JSON.stringify(v)} colSpan={metrics.length} className="screen-explorer__num" translate="no">
                    {pivotName(v)}
                  </th>
                ))
              ) : (
                <th colSpan={result.series.length} className="screen-explorer__num" translate="no">
                  {shownName(metrics[0] ?? COUNT_ROWS, { chart: "table", grain })}
                </th>
              )}
            </tr>
          )}
          <tr>
            {columns.length === 0 && <th aria-hidden="true" />}
            {columns.map((c) => (
              <th key={c.column} translate={c.grain ? undefined : "no"}>
                {levelName(c)}
              </th>
            ))}
            {result.series.map((s, i) => (
              <th key={i} className="screen-explorer__num" translate="no">
                {pivoted && !many ? pivotName(s.pivot) : shownName(metrics[s.metric] ?? COUNT_ROWS, { chart: "table", grain })}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {result.groups.slice(0, maxRows ?? result.groups.length).map((group, i) => {
            const pick = onPick && columns.length > 0 && (canPick?.(i) ?? true) ? (at: { x: number; y: number }) => onPick(i, at) : undefined;
            return (
              <tr
                key={i}
                className={pick ? "screen-explorer__drillable" : undefined}
                tabIndex={pick ? 0 : undefined}
                onClick={pick ? (event) => pick({ x: event.clientX, y: event.clientY }) : undefined}
                onKeyDown={(event) => {
                  if (pick && (event.key === "Enter" || event.key === " ")) {
                    event.preventDefault();
                    const box = event.currentTarget.getBoundingClientRect();
                    pick({ x: box.left + 16, y: box.bottom });
                  }
                }}
              >
                {columns.length === 0 && <td>{x.total}</td>}
                {columns.map((c, j) => (
                  <td key={c.column} translate={c.grain ? undefined : "no"}>
                    {keyName(c, group.keys[j] ?? null)}
                    {pick && j === 0 && <Icon name="chevron" />}
                  </td>
                ))}
                {group.values.map((value, j) => (
                  <td key={j} className="screen-explorer__num">
                    {value === null ? "–" : formatOf(metrics[result.series[j]?.metric ?? 0])(value)}
                  </td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** A number of rows of one's own, any whole number from 1: applied when the box is left or on Enter; anything else is put back. */
function CountField({ value, onApply }: { value: number; onApply: (count: number) => void }) {
  const [typed, setTyped] = useState(String(value));
  const [wrong, setWrong] = useState(false);
  useEffect(() => setTyped(String(value)), [value]);
  const apply = () => {
    const count = /^\d{1,9}$/.test(typed.trim()) ? Number(typed) : Number.NaN;
    if (count >= 1) {
      setWrong(false);
      if (count !== value) onApply(count);
    } else {
      setWrong(true);
      setTyped(String(value));
    }
  };
  return (
    <div className="screen-explorer__count-own">
      <input
        className="oik-input"
        name="chart-count"
        aria-label={x.countOwn}
        aria-invalid={wrong || undefined}
        inputMode="numeric"
        autoComplete="off"
        maxLength={9}
        value={typed}
        onChange={(e) => setTyped(e.target.value)}
        onFocus={(e) => e.currentTarget.select()}
        onBlur={apply}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
      {wrong ? <ErrorText>{x.countAny}</ErrorText> : <span className="screen-explorer__note">{x.countAny}</span>}
    </div>
  );
}

/** The chart itself, drawn by ECharts once it has loaded. */
export function Drawn({ drawing, label }: { drawing: Drawing; label: string }) {
  const host = useRef<HTMLDivElement>(null);
  const chart = useRef<{ draw(d: Drawing): void; dispose(): void }>(undefined);
  const latest = useRef(drawing);
  latest.current = drawing;
  useEffect(() => {
    let gone = false;
    void import("../chartDraw").then(({ mount }) => {
      if (gone || !host.current) return;
      chart.current = mount(host.current);
      chart.current.draw(latest.current);
    });
    return () => {
      gone = true;
      chart.current?.dispose();
      chart.current = undefined;
    };
  }, []);
  useEffect(() => chart.current?.draw(drawing), [drawing]);
  return <div ref={host} className="screen-explorer__chart" role="img" aria-label={label} />;
}

/** What a chart lays along its axis: each item, the columns it stands for and its values of them. */
export interface Axis {
  labels: string[];
  columns: ChartLevel[];
  keys: (string | null)[][];
  series: Drawing["series"];
}

/** Longest a metric's own name is in a legend before it is cut. */
const LEGEND_NAME = 28;

/**
 * A chart's result as what is drawn: along its axis every group, the time
 * and the dimensions together (2025-01 / Groceries); a series, a colour, for
 * each pivoted value and metric.
 */
export function axisOf(result: ChartResult, metrics: ChartMetric[], where: Shown): Axis {
  const many = metrics.length > 1;
  const named = (parts: string[], metric: ChartMetric) =>
    parts.length === 0 ? shownName(metric, where) : many ? `${shownName(metric, where)}, ${parts.join(" / ")}` : parts.join(" / ");
  // In the legend, a long metric name is cut, and what tells its series
  // apart (月环比（具体数值）, the pivoted value) is kept.
  const legendOf = (parts: string[], metric: ChartMetric) => {
    const own = metricName(metric);
    if (own.length <= LEGEND_NAME || (parts.length > 0 && !many)) return undefined;
    const kept = `${own.slice(0, LEGEND_NAME - 1)}…${shownName(metric, where).slice(own.length)}`;
    return parts.length === 0 ? kept : `${kept}, ${parts.join(" / ")}`;
  };
  const shown = (values: (string | null)[]) => values.map((v) => v ?? x.blank);
  return {
    labels: result.groups.map((g) => (result.columns.length === 0 ? x.total : result.columns.map((c, j) => keyName(c, g.keys[j] ?? null)).join(" / "))),
    columns: result.columns,
    keys: result.groups.map((g) => g.keys),
    series: result.series.map((s, i) => {
      const metric = metrics[s.metric] ?? COUNT_ROWS;
      // An earlier period's value is drawn as the series it is the value of,
      // when that is on the chart too: the same total, as it is, pivoted alike.
      const compared = comparisonOf(metric.show)?.as === "value";
      const of = compared
        ? result.series.findIndex(
            (o) =>
              o.pivot.join("\u0000") === s.pivot.join("\u0000") &&
              metrics[o.metric]?.column === metric.column &&
              metrics[o.metric]?.aggregate === metric.aggregate &&
              !metrics[o.metric]?.show,
          )
        : -1;
      const format = formatOf(metric);
      return {
        name: named(shown(s.pivot), metric),
        values: result.groups.map((g) => g.values[i] ?? null),
        format,
        compared,
        of: of >= 0 ? of : undefined,
        percent: format === percent,
        legend: legendOf(shown(s.pivot), metric),
      };
    }),
  };
}

/**
 * What the chart says of the earlier periods it could not compare with: for
 * each comparison on it, how many groups had none (12 个月没有去年同月的数据，
 * 不画年同比。); or, when nothing on it can be drawn for that reason, that
 * alone, in the middle of the chart.
 */
export function missingOf(result: ChartResult, metrics: ChartMetric[], where: Shown): { notes: string[]; empty?: string } {
  const most = new Map<Against, number>();
  for (const s of result.series) {
    const compared = comparisonOf(metrics[s.metric]?.show);
    if (compared && s.missing) most.set(compared.against, Math.max(most.get(compared.against) ?? 0, s.missing));
  }
  const notes = [...most].map(([against, count]) => x.missingNote(count, where.grain ?? "day", earlierName(against, where), againstName(against, where)));
  // Every series a comparison, and none with a value: nothing to draw but why.
  const nothing =
    result.series.length > 0 &&
    result.series.every((s) => comparisonOf(metrics[s.metric]?.show)) &&
    result.groups.every((g) => g.values.every((v) => v === null)) &&
    most.size > 0;
  if (!nothing) return { notes };
  const [against] = [...most.keys()];
  return { notes: [], empty: x.missingAll(earlierName(against!, where), againstName(against!, where)) };
}

export function Explorer({
  space,
  table,
  chart,
  homeCard,
  onChange,
}: {
  space: string;
  table: AnalysisTable;
  chart: string | null;
  homeCard: string | null;
  onChange: (next: FileAnalysis) => void;
}) {
  const client = useClient();
  const toast = useToast();
  const saving = useAction();
  const removing = useAction();
  const publishing = useAction();
  // Home's cards: as loaded, then as the node answers each change made
  // here, so the Home button never shows a state in between.
  const loadedHome = useLoad(() => client.nodeInfo(), []);
  const [changedHome, setChangedHome] = useState<NodeInfo>();
  const home = changedHome ?? loadedHome.data;
  const refreshHome = async () => {
    const next = await client.nodeInfo().catch(() => undefined);
    if (next) setChangedHome(next);
  };
  const [picked, setPicked] = useState<string | undefined>(chart ?? undefined);
  // What the owner made of the chart shown, not saved yet; and the drills that led there.
  const [draft, setDraft] = useState<{ of: string; spec: ChartSpec }>();
  const [trail, setTrail] = useState<{ of: string; steps: { label: string; before: ChartSpec }[] }>();
  const [result, setResult] = useState<ChartResult>();
  const [failed, setFailed] = useState<string>();
  const [dialog, setDialog] = useState<"saveNew" | "saveAs" | "rename" | "remove" | "sql" | "metric">();
  const [publishOnSave, setPublishOnSave] = useState(false);
  const [fromHome, setFromHome] = useState(false);
  const [actionToast, setActionToast] = useState<string>();
  // The filter being set, in a popover by its pill: the time's range, a
  // column's, a total's; one just added goes if it is not set.
  const [editing, setEditing] = useState<{ time: true } | { column: string; fresh: boolean } | { metric: number; fresh: boolean }>();
  const bar = useRef<HTMLDivElement>(null);
  const countId = useId();
  /** A pill of the filter bar, found once it is drawn: what its popover opens by. */
  const anchorOf = (pill: string) => () => bar.current?.querySelector<HTMLElement>(`[data-pill="${CSS.escape(pill)}"] .oik-menu__chip`) ?? null;
  const [pointed, setPointed] = useState<{ at: { x: number; y: number }; items: MenuItem[]; label: string }>();
  // A chart being made with + New Chart, until it is saved under a name or discarded.
  const [making, setMaking] = useState(false);
  const openedHomeCard = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!homeCard || openedHomeCard.current === homeCard) return;
    const card = home?.homeCards?.find((candidate) => candidate.id === homeCard)?.chart;
    if (!card) return;
    openedHomeCard.current = homeCard;
    if (card.view) {
      setPicked(card.view);
      return;
    }
    try {
      const snapshot = chartOf(JSON.parse(card.config));
      if (!snapshot) return;
      setDraft({ of: UNTITLED, spec: snapshot });
      setMaking(true);
      setPicked(UNTITLED);
    } catch {
      // A snapshot this app cannot read stays on Home; it is not overwritten.
    }
  }, [home, homeCard]);
  useEffect(() => {
    if (!actionToast) return;
    const timer = window.setTimeout(() => setActionToast(undefined), 5000);
    return () => window.clearTimeout(timer);
  }, [actionToast]);
  // A number of groups of one's own is being typed.
  const [customCount, setCustomCount] = useState(false);
  // The chart and its panel on the whole screen, as a video player does: the
  // browser's full screen where it gives one, else the whole window, in the
  // page's top layer (as a popover is), above whatever holds it.
  const body = useRef<HTMLDivElement>(null);
  const [full, setFull] = useState(false);
  useEffect(() => {
    const changed = () => setFull(document.fullscreenElement !== null && document.fullscreenElement === body.current);
    document.addEventListener("fullscreenchange", changed);
    return () => document.removeEventListener("fullscreenchange", changed);
  }, []);
  const leaveFull = () => {
    if (document.fullscreenElement) return void document.exitFullscreen();
    const el = body.current;
    if (el?.hasAttribute("popover")) {
      el.hidePopover();
      el.removeAttribute("popover");
    }
    setFull(false);
  };
  const enterFull = async () => {
    const el = body.current;
    if (!el) return;
    if (document.fullscreenEnabled) {
      try {
        return await el.requestFullscreen();
      } catch {
        // Refused (an iPhone, a frame): the whole window instead.
      }
    }
    el.setAttribute("popover", "manual");
    el.showPopover();
    setFull(true);
  };
  useEffect(() => {
    if (!full || document.fullscreenElement) return;
    const leave = (e: KeyboardEvent) => e.key === "Escape" && leaveFull();
    window.addEventListener("keydown", leave);
    return () => window.removeEventListener("keydown", leave);
    // `leaveFull` only reads the element and sets state.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [full]);

  // The tabs: the charts kept (a table starts with one, an ordinary chart),
  // and the one being made. There may be none.
  const started = useMemo(() => newChart(table), [table]);
  const kept = useMemo(() => viewsOf(table), [table]);
  const tabs: View[] = [...kept, ...(making ? [{ id: UNTITLED, name: x.untitled, kept: "", spec: started }] : [])];
  const found = tabs.find((v) => v.id === picked) ?? tabs[0];
  const none = found === undefined;
  const view: View = found ?? { id: "", name: "", kept: "", spec: started };
  const fresh = view.id === UNTITLED;
  const spec = fitted(draft?.of === view.id ? draft.spec : view.spec, table);
  const edited = JSON.stringify(spec) !== JSON.stringify(view.spec);
  const steps = trail?.of === view.id ? trail.steps : [];
  const show = (next: ChartSpec) => setDraft(JSON.stringify(next) === JSON.stringify(view.spec) ? undefined : { of: view.id, spec: next });
  // An edit in the panel keeps the drill path: a step still goes back to the
  // chart as it was there. Removing a filter (a drill's own) ends it.
  const change = (next: Partial<ChartSpec>) => {
    show(settle({ ...spec, ...next }));
  };
  const open = (id: string) => {
    setPicked(id);
    setTrail(undefined);
  };

  // What the chart shows, asked of the node whenever its description or the
  // table changes; an answer that arrives late is dropped.
  const asked = none ? "" : JSON.stringify(spec);
  useEffect(() => {
    if (asked === "") return;
    let stale = false;
    client.analysisChart({ space, table: table.name, spec: JSON.parse(asked) as ChartSpec }).then(
      (answer) => {
        if (stale) return;
        setResult(answer);
        setFailed(undefined);
      },
      (error: unknown) => {
        if (!stale) setFailed(error instanceof Error ? error.message : String(error));
      },
    );
    return () => {
      stale = true;
    };
  }, [client, space, table.name, table.builtAtMs, asked]);

  const homeCardOf = (id: string) =>
    home?.homeCards?.find((card) => card.chart?.space === space && card.chart.table === table.name && card.chart.view === id);
  const cardOnHome = homeCardOf(view.id);
  // On Home, and the chart has changed since: saved changes, or ones not saved yet.
  const changedOnHome = Boolean(cardOnHome && (edited || (view.savedAtMs !== undefined && cardOnHome.chart!.savedAtMs !== view.savedAtMs)));
  const notifyPublished = (existing: boolean) => {
    setActionToast(existing ? x.republishedToHome : x.publishedToHome);
  };
  // Once a chart is saved, its draft is done with: that chart's only. By
  // then the owner may be changing another, whose draft stays.
  const forget = (id: string) => {
    setDraft((was) => (was?.of === id ? undefined : was));
  };
  /** Save, and read Home again when it was published too: both shown at once. */
  const saveChart = (request: Parameters<typeof client.saveAnalysisView>[0]) =>
    saving.run(async () => {
      const next = await client.saveAnalysisView(request);
      const info = request.publish || request.homeCard ? await client.nodeInfo().catch(() => undefined) : undefined;
      return { next, info };
    });
  /** Save a kept chart where it is: nothing to name, nothing to choose. */
  const saveHere = async (publish = false) => {
    const of = view.id;
    const existing = Boolean(cardOnHome);
    const saved = await saveChart({ space, table: table.name, id: view.id, name: view.kept, config: JSON.stringify(spec), publish });
    if (!saved) return;
    if (saved.info) setChangedHome(saved.info);
    onChange(saved.next);
    forget(of);
    if (publish) notifyPublished(existing);
    else toast(x.savedNow);
  };
  /** Keep what is shown as a chart of its own, under a name: a new chart's first save, or another. */
  const saveAs = async (name: string) => {
    const of = view.id;
    const restore = homeCard && home?.homeCards?.find((card) => card.id === homeCard)?.chart?.view === null ? homeCard : undefined;
    const saved = await saveChart({
      space,
      table: table.name,
      name,
      config: JSON.stringify(spec),
      publish: publishOnSave,
      ...(restore ? { homeCard: restore } : {}),
    });
    if (!saved) return;
    const { next } = saved;
    setDialog(undefined);
    if (saved.info) setChangedHome(saved.info);
    onChange(next);
    forget(of);
    if (of === UNTITLED) setMaking(false);
    setPicked(next.tables.find((t) => t.name === table.name)?.views.find((v) => v.name === name)?.id);
    if (publishOnSave) notifyPublished(Boolean(restore));
    else toast(x.saved(name));
    setPublishOnSave(false);
  };
  /** Start a chart of one's own: a tab of its own, named when it is saved. */
  const startNew = () => {
    if (!making) forget(UNTITLED);
    setMaking(true);
    open(UNTITLED);
  };
  /** Changes left; a chart being made, given up. */
  const discard = () => {
    forget(view.id);
    setTrail(undefined);
    setEditing(undefined);
    if (fresh) {
      setMaking(false);
      setPicked(undefined);
    }
  };
  const rename = async (name: string) => {
    const next = await saving.run(() => client.saveAnalysisView({ space, table: table.name, id: view.id, name, config: JSON.stringify(view.spec), publish: false }));
    if (!next) return;
    setDialog(undefined);
    onChange(next);
  };
  /**
   * The Home button: a new chart is named and saved first; changes not
   * saved are saved, then published; a saved chart is published as saved.
   */
  const publishNow = async () => {
    if (fresh) {
      saving.clear();
      setPublishOnSave(true);
      setDialog("saveNew");
      return;
    }
    if (edited) {
      await saveHere(true);
      return;
    }
    const existing = Boolean(cardOnHome);
    const next = await publishing.run(() => client.publishHomeChart({ space, table: table.name, id: view.id }));
    if (!next) return;
    setChangedHome(next);
    notifyPublished(existing);
  };
  /** Off Home at once, as Remove is in a menu: the chart stays, and can be published again. */
  const removeFromHome = async () => {
    const cards = home?.homeCards;
    if (!cards || !cardOnHome) return;
    const next = await publishing.run(() => client.setHomeCards({ cards: cards.filter((card) => card.id !== cardOnHome.id) }));
    if (!next) return;
    setChangedHome(next);
    toast(x.removedFromHome(view.name));
  };
  const when = (ms: number) => new Intl.DateTimeFormat(locale(), { dateStyle: "medium" }).format(new Date(ms));

  // ---- What the panel offers ----
  const fields = shownFields(table);
  const grouped = spec.time !== null || spec.dimensions.length > 0;
  const metrics: ChartMetric[] = spec.metrics.length > 0 || (!grouped && spec.pivots.length === 0) ? spec.metrics : [COUNT_ROWS];
  // Any column is a dimension once, along or across. Along, a column of
  // time becomes the time, by month, when there is none yet.
  const used = [...(spec.time ? [spec.time.column] : []), ...spec.dimensions.map((d) => d.column), ...spec.pivots.map((d) => d.column)];
  const places = placesOf(spec.chart);
  const offered = (list: "dimensions" | "pivots") =>
    fields
      .filter((f) => !used.includes(f.name))
      .map(
        (f): MenuItem => ({
          label: f.name,
          icon: iconOf(f),
          onSelect: () =>
            list === "dimensions" && !spec.time && isTime(f)
              ? setTime({ column: f.name, grain: "month", range: "all" })
              : change({ [list]: [...spec[list], { column: f.name }] }),
        }),
      );
  // Any column but the time (its range is the first filter), and, once the
  // rows are grouped, each metric's total: each marked by its kind, in two
  // groups, searched by name when there are many, as Metabase's are.
  const filterItems: MenuItem[] = [
    ...fields
      .filter((f) => f.name !== spec.time?.column && !spec.filters.some((filter) => filter.column === f.name))
      .map((f) => ({
        label: f.name,
        icon: iconOf(f),
        section: x.fieldColumns,
        onSelect: () => {
          change({ filters: [...spec.filters, emptyFilter(f.name)] });
          setEditing({ column: f.name, fresh: true });
        },
      })),
    // A filter is on a metric's total, however it is shown: one for each total.
    ...(grouped ? spec.metrics : []).flatMap((m, at): MenuItem[] =>
      spec.metricFilters.some((f) => f.metric === at) || spec.metrics.findIndex((o) => o.column === m.column && o.aggregate === m.aggregate) !== at
        ? []
        : [
            {
              label: metricName(m),
              icon: "sum",
              section: x.fieldTotals,
              onSelect: () => {
                change({ metricFilters: [...spec.metricFilters, { metric: at, min: null, max: null }] });
                setEditing({ metric: at, fresh: true });
              },
            },
          ],
    ),
  ];
  // A metric's menu: how its column is totalled, then how the total is shown
  // (Excel's and Power BI's Show Value As), each a choice that is not
  // another metric already.
  const shows = showsFor(spec);
  const metricItems = (m: ChartMetric, at: number): MenuItem[] | undefined => {
    const put = (next: ChartMetric) => change({ metrics: spec.metrics.map((o, i) => (i === at ? next : o)) });
    const free = (next: ChartMetric) => !spec.metrics.some((o, i) => i !== at && sameMetric(o, next));
    const totals: MenuItem[] = m.column
      ? (isNumber(fieldOf(table, m.column)) ? NUMBER_AGGREGATES : OTHER_AGGREGATES)
          .filter((a) => a === m.aggregate || free({ ...m, aggregate: a }))
          .map((a) => ({ label: functionName(a), checked: a === m.aggregate, section: x.summarizeBy, onSelect: () => put({ ...m, aggregate: a }) }))
      : [];
    // None first, chosen when nothing is calculated, as Excel's No
    // Calculation is; the calculations below it, set apart by a line.
    const asIs: ChartMetric = { column: m.column, aggregate: m.aggregate };
    const none = shows.length > 0 && free(asIs);
    const where = shownOf(spec);
    const ways: MenuItem[] = [
      ...(none ? [{ label: x.noShow, checked: !m.show, section: x.showAs, onSelect: () => put(asIs) }] : []),
      ...shows
        .filter((show) => !comparisonOf(show) && (show === m.show || free({ ...asIs, show })))
        .map((show, i) => ({
          label: showName(show, where),
          checked: show === m.show,
          apart: none && i === 0,
          section: x.showAs,
          onSelect: () => put({ ...asIs, show }),
        })),
    ];
    // Comparisons as Quick BI has them: first what with, each saying what
    // it is (vs. the month before); then, once one is chosen, what is shown
    // of it, the difference as a share of it unless chosen otherwise.
    const compared = comparisonOf(m.show);
    const as = compared?.as ?? "percentDifference";
    const comparisons: MenuItem[] = comparisonsFor(spec)
      .filter((against) => against === compared?.against || free({ ...asIs, show: COMPARED[against][as] }))
      .map((against) => ({
        label: againstName(against, where),
        hint: x.againstHint(earlierName(against, where)),
        checked: against === compared?.against,
        section: x.comparison,
        onSelect: () => put({ ...asIs, show: COMPARED[against][as] }),
      }));
    const settings: MenuItem[] = compared
      ? COMPARED_AS.filter((c) => c === compared.as || free({ ...asIs, show: COMPARED[compared.against][c] })).map((c) => ({
          label: x.compared[c] ?? c,
          hint: x.comparedHints[c],
          checked: c === compared.as,
          section: x.dataSettings,
          onSelect: () => put({ ...asIs, show: COMPARED[compared.against][c] }),
        }))
      : [];
    const items = [...totals, ...ways, ...comparisons, ...settings, ...moveItems("metrics", at, spec.metrics.length)];
    return items.length > 0 ? items : undefined;
  };
  // A dimension: up, down, or to the other place (along or across), as
  // Power BI's field wells move a field; or dragged.
  const dimensionChips = (list: "dimensions" | "pivots") =>
    spec[list].map((d: ChartDimension, at) => {
      const other = list === "dimensions" ? "pivots" : "dimensions";
      const otherPlace = list === "dimensions" ? places.across : places.along;
      const items: MenuItem[] = [
        ...moveItems(list, at, spec[list].length),
        ...(otherPlace ? [{ label: x.moveTo(otherPlace), apart: spec[list].length === 1, onSelect: () => move({ list, at }, { list: other, at: spec[other].length }) }] : []),
      ];
      return (
        <Chip
          key={d.column}
          text={d.column}
          label={x.dimensionActions(d.column)}
          items={items.length > 0 ? items : undefined}
          removeLabel={x.removeItem(d.column)}
          onRemove={() => change(list === "dimensions" ? { dimensions: spec.dimensions.filter((_, i) => i !== at) } : { pivots: spec.pivots.filter((_, i) => i !== at) })}
          movable={movable(list, at, spec[list].length)}
        />
      );
    });
  const adding = (label: string, items: MenuItem[]) =>
    items.length > 0 ? (
      <Menu label={label} trigger={{ icon: "plus", text: label }} items={items} search={x.searchFields} />
    ) : (
      <p className="screen-explorer__none">{x.allUsed}</p>
    );
  // A column chosen as the time leaves the dimensions: it is grouped once,
  // at its grain. A range it was filtered by becomes the time's range.
  const setTime = (next: ChartTime | null) => {
    const own = next && next.column !== spec.time?.column ? spec.filters.find((f) => f.column === next.column && f.dates) : undefined;
    change({
      time: next && own?.dates ? { column: next.column, grain: next.grain, ...own.dates } : next,
      filters: own ? spec.filters.filter((f) => f !== own) : spec.filters,
      dimensions: spec.dimensions.filter((d) => d.column !== next?.column),
      pivots: spec.pivots.filter((d) => d.column !== next?.column),
    });
  };
  // The time taken off the chart: a range it kept stays, as a filter on its column.
  const dropTime = () => {
    if (!spec.time) return;
    const { column, grain: _grain, ...span } = spec.time;
    const kept = span.range !== "all" && !spec.filters.some((f) => f.column === column);
    change({ time: null, filters: kept ? [...spec.filters, { ...emptyFilter(column), dates: span }] : spec.filters });
  };
  /** A range set on the chart's time. */
  const setRange = (span: Span) => {
    if (spec.time) change({ time: { column: spec.time.column, grain: spec.time.grain, ...span } });
  };

  // How many filters keep only some rows: the time's range, the columns', the totals'.
  const inEffect =
    (spec.time && spec.time.range !== "all" ? 1 : 0) +
    spec.filters.filter(asks).length +
    spec.metricFilters.filter((f) => f.min !== null || f.max !== null).length;

  // What an order can go by: the time, a dimension along, a metric.
  const orderFields = [
    ...(spec.time ? [{ value: `c:${spec.time.column}`, label: levelName({ column: spec.time.column, grain: spec.time.grain }) }] : []),
    ...spec.dimensions.map((d) => ({ value: `c:${d.column}`, label: d.column })),
    ...metrics.map((m, i) => ({ value: `m:${i}`, label: shownName(m, shownOf(spec)) })),
  ];

  // ---- Moving a field: dragged onto another (before it), or to a list's end; or Alt+↑/↓ ----
  const [dragged, setDragged] = useState<{ list: FieldList; at: number }>();
  const [dropAt, setDropAt] = useState<{ list: FieldList; at: number }>();
  /** Move the field at `from` to before the one at `to` (or to the end, at the list's length). */
  const move = (from: { list: FieldList; at: number }, to: { list: FieldList; at: number }) => {
    if (from.list === to.list && (to.at === from.at || to.at === from.at + 1)) return;
    const moved = <T,>(items: T[]): T[] => {
      const next = [...items];
      const [item] = next.splice(from.at, 1);
      next.splice(to.at > from.at ? to.at - 1 : to.at, 0, item!);
      return next;
    };
    switch (from.list) {
      case "dimensions":
      case "pivots": {
        if (to.list === from.list) return change(from.list === "dimensions" ? { dimensions: moved(spec.dimensions) } : { pivots: moved(spec.pivots) });
        // From along to across, or back: it leaves one place and goes into the other.
        const item = spec[from.list][from.at]!;
        const left = spec[from.list].filter((_, i) => i !== from.at);
        const into = [...spec[to.list as "dimensions" | "pivots"]];
        into.splice(to.at, 0, item);
        return change(from.list === "dimensions" ? { dimensions: left, pivots: into } : { pivots: left, dimensions: into });
      }
      case "metrics": {
        // What refers to a metric by its place follows it: its filter, an order by it.
        const order = moved(spec.metrics.map((_, i) => i));
        const place = (was: number) => order.indexOf(was);
        return change({
          metrics: order.map((i) => spec.metrics[i]!),
          metricFilters: spec.metricFilters.map((f) => ({ ...f, metric: place(f.metric) })),
          sort: spec.sort.map((rule) => (rule.metric === undefined ? rule : { ...rule, metric: place(rule.metric) })),
        });
      }
      case "filters":
        return change({ filters: moved(spec.filters) });
      case "metricFilters":
        return change({ metricFilters: moved(spec.metricFilters) });
      case "sort":
        return change({ sort: moved(spec.sort) });
    }
  };
  const dropped = () => {
    setDragged(undefined);
    setDropAt(undefined);
  };
  /** A field that moves: dragged, and Alt+↑/↓ within its list; the line before it (or after the last) where a field would go. */
  const movable = (list: FieldList, at: number, count: number): Movable => ({
    // Alone in its list, a field has nowhere to go but the other place of the dimensions.
    draggable: count > 1 || list === "dimensions" || list === "pivots",
    onDragStart: (event) => {
      event.stopPropagation();
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", "");
      setDragged({ list, at });
    },
    onDragEnd: dropped,
    onKeyDown: (event) => {
      if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
      const to = at + (event.key === "ArrowUp" ? -1 : 1);
      if (to < 0 || to >= count) return;
      event.preventDefault();
      move({ list, at }, { list, at: to > at ? to + 1 : to });
    },
    "data-move": list,
    "data-drop": dropAt?.list === list ? (dropAt.at === at ? "before" : dropAt.at === count && at === count - 1 ? "after" : undefined) : undefined,
    "data-dragged": dragged?.list === list && dragged.at === at ? "true" : undefined,
  });
  /**
   * A place fields are dropped into, as Power BI's field wells and Notion's
   * lists take them: wherever the pointer is in it, the field goes between
   * the two it is nearest, by their middles (into an empty place too), and
   * a line shows where; nothing shows where it would not move.
   */
  const dropZone = (...lists: [FieldList, number][]) => {
    const target = (event: ReactDragEvent): { list: FieldList; at: number } | undefined => {
      const into = dragged ? lists.find(([l]) => together(dragged.list, l)) : undefined;
      if (!into) return undefined;
      const [list] = into;
      const items = [...event.currentTarget.querySelectorAll<HTMLElement>(`[data-move="${list}"]`)];
      const at = items.findIndex((el) => {
        const box = el.getBoundingClientRect();
        return event.clientY < box.top + box.height / 2;
      });
      return { list, at: at < 0 ? items.length : at };
    };
    const still = (to: { list: FieldList; at: number }) => dragged?.list === to.list && (to.at === dragged.at || to.at === dragged.at + 1);
    return {
      onDragOver: (event: ReactDragEvent) => {
        const to = target(event);
        if (!to) return;
        event.preventDefault();
        event.stopPropagation();
        event.dataTransfer.dropEffect = "move";
        const next = still(to) ? undefined : to;
        if (next?.list !== dropAt?.list || next?.at !== dropAt?.at) setDropAt(next);
      },
      onDragLeave: (event: ReactDragEvent) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropAt(undefined);
      },
      onDrop: (event: ReactDragEvent) => {
        const to = target(event);
        if (!to || !dragged) return;
        event.preventDefault();
        event.stopPropagation();
        move(dragged, to);
        dropped();
      },
      // An empty place: its add button shows it takes the field.
      "data-drop": lists.some(([l, count]) => count === 0 && dropAt?.list === l) ? "end" : undefined,
    };
  };
  /** Up and down in a field's menu, for those not dragging. */
  const moveItems = (list: FieldList, at: number, count: number): MenuItem[] => [
    ...(at > 0 ? [{ label: x.moveUp, apart: true, onSelect: () => move({ list, at }, { list, at: at - 1 }) }] : []),
    ...(at < count - 1 ? [{ label: x.moveDown, apart: at === 0, onSelect: () => move({ list, at }, { list, at: at + 2 }) }] : []),
  ];

  // ---- What is drawn, and what a click on a group does ----
  const axis = useMemo(
    () => (result && !result.rows ? axisOf(result, metrics, { chart: spec.chart, grain: spec.time?.grain }) : undefined),
    [result, metrics, spec.chart, spec.time?.grain],
  );
  /** Step down into a group: an edit, the chart it came from kept to step back to. */
  const drill = (label: string, step: Step) => {
    show(settle(drilled(spec, step)));
    setTrail({ of: view.id, steps: [...steps, { label, before: spec }] });
  };
  const back = (to: number) => {
    show(steps[to]!.before);
    setTrail(to === 0 ? undefined : { of: view.id, steps: steps.slice(0, to) });
  };
  /** What a group of the chart can be: a period zoomed into, or broken down by a column not in use. */
  // A timestamp drills down past its days, to hours, minutes and seconds.
  const timestamp = isTimestamp(fieldOf(table, spec.time?.column ?? null));
  // Drilling down goes by a column of kinds (text, dates, true or false), as BI tools do: a measure has no groups worth one.
  const drillBy = fields.filter((f) => !used.includes(f.name) && !isNumber(f));
  const actionsAt = (columns: ChartLevel[], keys: (string | null)[]): MenuItem[] => drillItems(columns, keys, { timestamp, by: drillBy, drill });
  const pointAt = (columns: ChartLevel[], keys: (string | null)[], at: { x: number; y: number }) => {
    const items = actionsAt(columns, keys);
    if (items.length > 0) setPointed({ at, items, label: columns.map((c, j) => keyName(c, keys[j] ?? null)).join(" / ") });
  };
  // The grain a click on a period zooms into, when the time is drawn and can go finer.
  const finer = axis?.columns.some((c) => c.grain) && spec.time ? finerOf(spec.time.grain, timestamp) : undefined;
  // A group is clicked only when something can be done with it: at the finest grain, with no column left to go by, nothing.
  const clickable = Boolean(axis && axis.columns.length > 0 && (finer || drillBy.length > 0));
  const named = axis ? JSON.stringify(axis) : "";
  // The earlier periods the chart could not compare with: said under it, or in it when nothing else is drawn.
  const missing = result && !result.rows ? missingOf(result, metrics, shownOf(spec)) : undefined;
  const drawing = useMemo((): Drawing | undefined => {
    if (!axis || spec.chart === "table") return undefined;
    return {
      kind: spec.chart,
      groups: axis.labels,
      series: axis.series,
      valueName: metrics.length === 1 ? shownName(metrics[0]!, shownOf(spec)) : undefined,
      emptyNote: missing?.empty,
      // In time's own order, the newest are seen first when not all fit.
      newest: Boolean(spec.time && spec.sort.length === 0),
      full,
      format: number,
      onPick: clickable
        ? (i, at) => {
            // A period put in its place with no rows has nothing to drill into.
            if (axis.series.some((s) => s.values[i] !== null)) pointAt(axis.columns, axis.keys[i] ?? [], at);
          }
        : undefined,
    };
    // `pointAt` stands for the chart shown, which `axis` follows.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [named, spec.chart, clickable, spec.time, spec.sort, full, missing?.empty]);
  const empty = result !== undefined && (result.rows ? result.rows.rows.length === 0 : result.groups.length === 0);
  const facts = result
    ? [
        result.matched === table.rows ? undefined : x.matched(result.matched, table.rows),
        result.rows && result.truncated ? x.firstRows(result.rows.rows.length) : undefined,
        // Too many periods in time's own order: the newest are shown.
        !result.rows && result.truncated
          ? spec.time && spec.sort.length === 0 && spec.limit === null
            ? x.latestGroups(result.groups.length)
            : x.firstGroups(result.groups.length)
          : undefined,
      ].filter((fact): fact is string => fact !== undefined)
    : [];
  // The filter a popover is open for, as the chart has it now.
  const editingFilter = editing && "column" in editing ? spec.filters.find((f) => f.column === editing.column) : undefined;
  const editingTotal = editing && "metric" in editing ? spec.metricFilters.find((f) => f.metric === editing.metric) : undefined;
  const shownCount = typeof spec.limit === "number" ? spec.limit : GROUPS;
  const countChoice = spec.limit === "all" ? "all" : customCount || !LIMITS.includes(shownCount) ? "custom" : String(shownCount);

  return (
    <>
      <Card className="screen-explorer">
        <div className="screen-explorer__head">
          <div className="screen-explorer__views" role="group" aria-label={x.views}>
            {tabs.map((v) => {
              if (v.id === view.id) {
                // The chart shown: its tab holds what can be done with it.
                return (
                  <span key={v.id} className={`screen-explorer__view ${v.id === UNTITLED ? "screen-explorer__view--untitled" : "screen-explorer__view--here"}`} translate={v.kept ? "no" : undefined}>
                    <Menu
                      label={x.chartActions(v.name)}
                      trigger={{ chip: true, text: v.name }}
                      items={[
                        ...(v.id === UNTITLED ? [] : [
                          { label: x.rename, onSelect: () => setDialog("rename") },
                          {
                            label: x.saveAs,
                            onSelect: () => {
                              saving.clear();
                              setPublishOnSave(false);
                              setDialog("saveAs");
                            },
                          },
                        ]),
                        ...(v.id === UNTITLED ? [] : [{ label: x.remove, onSelect: () => {
                          setFromHome(false);
                          setDialog("remove");
                        } }]),
                      ]}
                    />
                  </span>
                );
              }
              return (
                <button
                  key={v.id}
                  type="button"
                  className="screen-explorer__view"
                  title={v.by ? x.madeByShort(v.by) : undefined}
                  onClick={() => open(v.id)}
                >
                  {v.by && <Icon name="ai" />}
                  <span translate={v.kept ? "no" : undefined}>{v.name}</span>
                </button>
              );
            })}
            {/* Always at the end: another chart of one's own. */}
            <button type="button" className="screen-explorer__view screen-explorer__view--add" onClick={startNew}>
              <Icon name="plus" />
              <span>{x.newChart}</span>
            </button>
          </div>
          <div className="screen-explorer__actions">
            {(edited || fresh) && <Tag>{fresh ? x.unsaved : x.edited}</Tag>}
            {(edited || fresh) && <Button onClick={discard}>{x.discard}</Button>}
            {fresh ? (
              <Button
                variant="primary"
                onClick={() => {
                  saving.clear();
                  setPublishOnSave(false);
                  setDialog("saveNew");
                }}
              >
                {x.saveDots}
              </Button>
            ) : edited ? (
              <Button variant="primary" disabled={saving.busy} onClick={() => void saveHere()}>
                {saving.busy ? x.saving : strings.common.save}
              </Button>
            ) : null}
            {/* Always shown, always last: the chart and Home, as Quick BI's
                Publish and Republish are. Saving stays the primary action
                while there are changes not saved. */}
            {!none &&
              (cardOnHome && !changedOnHome ? (
                <span className="screen-explorer__published">
                  <Menu
                    label={x.publishedAt(dateTime(cardOnHome.chart!.publishedAtMs))}
                    trigger={{ icon: "chevron", text: x.published }}
                    items={[
                      {
                        label: x.viewHome,
                        section: x.publishedAt(dateTime(cardOnHome.chart!.publishedAtMs)),
                        onSelect: () => navigate(`/?chart=${encodeURIComponent(cardOnHome.id)}`),
                      },
                      {
                        label: x.removeFromHome,
                        section: x.publishedAt(dateTime(cardOnHome.chart!.publishedAtMs)),
                        onSelect: () => void removeFromHome(),
                      },
                    ]}
                  />
                </span>
              ) : (
                <>
                  {changedOnHome && <span className="screen-explorer__old-home">{x.homeShowsOld}</span>}
                  <Button variant={edited || fresh ? "secondary" : "primary"} disabled={saving.busy || publishing.busy} onClick={() => void publishNow()}>
                    {publishing.busy
                      ? x.publishing
                      : saving.busy
                        ? x.saving
                        : changedOnHome
                          ? x.republish
                          : edited || fresh
                            ? x.saveAndPublish
                            : x.publishToHome}
                  </Button>
                </>
              ))}
          </div>
        </div>
        {none && (
          <div className="screen-explorer__nothing">
            <p>{x.noCharts}</p>
            <Button variant="primary" icon="plus" onClick={startNew}>
              {x.newChart}
            </Button>
          </div>
        )}
        {!none && view.by && view.savedAtMs !== undefined && (
          <p className="screen-explorer__by">
            <Icon name="ai" />
            <span>{x.madeBy(view.by, when(view.savedAtMs))}</span>
          </p>
        )}
        {(saving.error || publishing.error) && dialog === undefined && (
          <div className="screen-explorer__failed">
            <ErrorText>{saving.error ?? publishing.error}</ErrorText>
          </div>
        )}
        {!none && <div ref={body} className="screen-explorer__body">
          {/* The filter bar, above the chart and its panel, as Metabase's,
              Notion's and Tableau's filters are: the time's range, then each
              filter, what it keeps written out; clicked to be set. */}
          <div ref={bar} className="screen-explorer__filterbar" role="group" aria-label={x.filterBar} aria-describedby={countId}>
            {/* Named, with how many are in effect, as Power BI's Filters pane and Metabase's Filter button are. */}
            <span className="screen-explorer__filterbar-title" aria-hidden="true">
              <Icon name="sliders" />
              {x.filterBar}
              {inEffect > 0 && <span className="screen-explorer__filterbar-count">{inEffect}</span>}
            </span>
            <span id={countId} className="oik-visually-hidden">
              {x.inEffectCount(inEffect)}
            </span>
            {spec.time && (
              <Chip
                wraps
                pill="time"
                on={spec.time.range !== "all"}
                text={pillText(spec.time.column, spanText(spec.time))}
                label={x.rangeFor(spec.time.column)}
                onOpen={() => setEditing({ time: true })}
                removeLabel={x.removeItem(x.rangeFor(spec.time.column))}
                onRemove={spec.time.range === "all" ? undefined : () => setRange({ range: "all" })}
              />
            )}
            {spec.filters.map((filter, at) => (
              <Chip
                key={filter.column}
                wraps
                pill={`f:${filter.column}`}
                on={asks(filter)}
                text={pillText(filter.column, filterText(filter))}
                label={x.filterOn(filter.column)}
                // A period kept by a zoom or a breakdown is removed, not edited.
                onOpen={filter.period ? undefined : () => setEditing({ column: filter.column, fresh: false })}
                removeLabel={x.removeItem(filter.column)}
                onRemove={() => {
                  change({ filters: spec.filters.filter((_, i) => i !== at) });
                  setTrail(undefined);
                }}
              />
            ))}
            {spec.metricFilters.map((f, at) => {
              const name = metricName(spec.metrics[f.metric] ?? COUNT_ROWS);
              return (
                <Chip
                  key={`metric:${f.metric}`}
                  wraps
                  pill={`m:${f.metric}`}
                  on={f.min !== null || f.max !== null}
                  text={pillText(name, boundsText(f) ?? x.anyValue)}
                  label={x.filterOn(name)}
                  onOpen={() => setEditing({ metric: f.metric, fresh: false })}
                  removeLabel={x.removeItem(name)}
                  onRemove={() => change({ metricFilters: spec.metricFilters.filter((_, i) => i !== at) })}
                />
              );
            })}
            {/* Always at its end, as Metabase's and Notion's are: another filter. */}
            {filterItems.length > 0 && <Menu label={x.addFilter} trigger={{ icon: "plus", text: x.addFilter }} items={filterItems} search={x.searchFields} />}
          </div>
          <div className="screen-explorer__stage" aria-busy={result === undefined && failed === undefined}>
            <div className="screen-explorer__where">
              <div className="screen-explorer__whereabouts">
                {steps.length > 0 && <DrillPath steps={steps} onBack={back} />}
                {facts.length > 0 && (
                  <span className="screen-explorer__facts">
                    {facts.map((fact) => (
                      <span key={fact}>{fact}</span>
                    ))}
                  </span>
                )}
              </div>
              <div className="screen-explorer__tools">
                {clickable && (
                  <span className="screen-explorer__hint">
                    <Icon name="info" />
                    <span>
                      {finer
                        ? drillBy.length > 0
                          ? x.drillHintZoom(x.grains[finer] ?? finer)
                          : x.drillHintZoomOnly(x.grains[finer] ?? finer)
                        : x.drillHint}
                    </span>
                  </span>
                )}
                <Button className="screen-explorer__sql-button" disabled={!result} onClick={() => setDialog("sql")}>
                  {x.showSql}
                </Button>
                <IconButton icon={full ? "shrink" : "expand"} label={full ? x.exitFullScreen : x.fullScreen} onClick={() => void (full ? leaveFull() : enterFull())} />
              </div>
            </div>
            {failed ? (
              <ErrorText>
                {x.failed} {failed}
              </ErrorText>
            ) : result === undefined ? (
              <div className="screen-explorer__loading oik-skel" role="status" aria-label={x.loading} />
            ) : empty ? (
              <p className="screen-explorer__empty">{x.noRows}</p>
            ) : drawing ? (
              <Drawn drawing={drawing} label={view.name} />
            ) : (
              <ResultTable
                result={result}
                metrics={metrics}
                grain={spec.time?.grain}
                onPick={clickable ? (i, at) => pointAt(result.columns, result.groups[i]?.keys ?? [], at) : undefined}
                // A period put in its place with no rows has nothing to drill into.
                canPick={(i) =>
                  Boolean(result.groups[i]?.values.some((v) => v !== null)) && actionsAt(result.columns, result.groups[i]?.keys ?? []).length > 0
                }
              />
            )}
            {/* The earlier periods there was nothing to compare with: one line under the chart. */}
            {!empty && !failed && missing && missing.notes.length > 0 && (
              <p className="screen-explorer__missing" title={missing.notes.join(" ")}>
                <Icon name="info" />
                <span>{missing.notes.join(" ")}</span>
              </p>
            )}
          </div>
          <div className="screen-explorer__panel" role="group" aria-label={x.settings}>
            <Select
              label={x.chartType}
              value={spec.chart}
              onChange={(chart) => change({ chart: chart as ChartKind })}
              options={CHARTS.map((chart) => ({ value: chart, label: x.charts[chart] ?? chart }))}
            />
            {/* The dimensions, each in its place: along (the time first, at its grain), and across. */}
            <div className="screen-explorer__part" role="group" aria-label={x.dimensions}>
              <span className="oik-field__label">{x.dimensions}</span>
              <div className="screen-explorer__slot" role="group" aria-label={places.along} {...dropZone(["dimensions", spec.dimensions.length])}>
                <span className="screen-explorer__slot-name">{places.along}</span>
                {spec.time && (
                  <Chip
                    text={levelName({ column: spec.time.column, grain: spec.time.grain })}
                    label={x.grainFor(spec.time.column)}
                    items={(timestamp ? [...GRAINS, ...TIMES_OF_DAY] : GRAINS).map((g) => ({
                      label: x.grains[g] ?? g,
                      checked: g === spec.time!.grain,
                      onSelect: () => setTime({ ...spec.time!, grain: g }),
                    }))}
                    removeLabel={x.removeItem(spec.time.column)}
                    onRemove={dropTime}
                  />
                )}
                {dimensionChips("dimensions")}
                {adding(x.addTo(places.along), offered("dimensions"))}
              </div>
              {places.across && (
                <div className="screen-explorer__slot" role="group" aria-label={places.across} {...dropZone(["pivots", spec.pivots.length])}>
                  <span className="screen-explorer__slot-name">
                    {places.across}
                    <span className="screen-explorer__note">{places.acrossNote}</span>
                  </span>
                  {dimensionChips("pivots")}
                  {adding(x.addTo(places.across), offered("pivots"))}
                </div>
              )}
            </div>
            <div className="screen-explorer__part" role="group" aria-label={x.metrics} {...dropZone(["metrics", spec.metrics.length])}>
              <span className="oik-field__label">{x.metrics}</span>
              {spec.metrics.map((m, at) => (
                <Chip
                  key={`${m.column ?? ""}:${m.aggregate}:${m.show ?? ""}`}
                  text={shownName(m, shownOf(spec))}
                  label={m.column ? x.aggregateOf(m.column) : x.rowCount}
                  items={metricItems(m, at)}
                  movable={movable("metrics", at, spec.metrics.length)}
                  removeLabel={x.removeItem(shownName(m, shownOf(spec)))}
                  onRemove={
                    spec.metrics.length === 1 && m.column === null && (grouped || spec.pivots.length > 0)
                      ? undefined
                      : () =>
                          change({
                            metrics: spec.metrics.filter((_, i) => i !== at),
                            // A filter on it goes with it; those on later metrics follow their place.
                            metricFilters: spec.metricFilters
                              .filter((f) => f.metric !== at)
                              .map((f) => (f.metric > at ? { ...f, metric: f.metric - 1 } : f)),
                            sort: spec.sort
                              .filter((rule) => rule.metric !== at)
                              .map((rule) => (rule.metric !== undefined && rule.metric > at ? { ...rule, metric: rule.metric - 1 } : rule)),
                          })
                  }
                />
              ))}
              <Button icon="plus" className="screen-explorer__add" onClick={() => setDialog("metric")}>
                {x.addMetric}
              </Button>
            </div>
            {/* The filters' fields, as Tableau's Filters shelf has them: added
                here, set in the filter bar above, moved and removed here too. */}
            <div className="screen-explorer__part" role="group" aria-label={x.filter} {...dropZone(["filters", spec.filters.length], ["metricFilters", spec.metricFilters.length])}>
              <span className="oik-field__label">{x.filter}</span>
              {spec.filters.map((filter, at) => (
                <Chip
                  key={filter.column}
                  text={filter.column}
                  label={x.filterOn(filter.column)}
                  // A period kept by a zoom or a breakdown is removed, not edited.
                  onOpen={filter.period ? undefined : () => setEditing({ column: filter.column, fresh: false })}
                  removeLabel={x.removeItem(filter.column)}
                  onRemove={() => {
                    change({ filters: spec.filters.filter((_, i) => i !== at) });
                    setTrail(undefined);
                  }}
                  movable={movable("filters", at, spec.filters.length)}
                />
              ))}
              {spec.metricFilters.map((f, at) => {
                const name = metricName(spec.metrics[f.metric] ?? COUNT_ROWS);
                return (
                  <Chip
                    key={`metric:${f.metric}`}
                    text={name}
                    label={x.filterOn(name)}
                    onOpen={() => setEditing({ metric: f.metric, fresh: false })}
                    removeLabel={x.removeItem(name)}
                    onRemove={() => change({ metricFilters: spec.metricFilters.filter((_, i) => i !== at) })}
                    movable={movable("metricFilters", at, spec.metricFilters.length)}
                  />
                );
              })}
              {adding(x.addFilter, filterItems)}
            </div>
            {/* The order, rule by rule, as Metabase and Notion keep it: what by
                (the time, a dimension, a metric), then which way; the first
                orders, the next ones order what is left equal. */}
            {grouped && (
              <div className="screen-explorer__part" role="group" aria-label={x.order} {...dropZone(["sort", spec.sort.length])}>
                <span className="oik-field__label">{x.order}</span>
                {spec.sort.length === 0 && <span className="screen-explorer__note">{spec.time ? x.orderTime : x.orderDefault}</span>}
                {spec.sort.map((rule, at) => (
                  <div key={ruleKey(rule)} className="screen-explorer__rule" {...movable("sort", at, spec.sort.length)}>
                    <Grip />
                    <Select
                      hideLabel
                      label={x.sortBy}
                      value={ruleKey(rule)}
                      onChange={(key) => change({ sort: spec.sort.map((r, i) => (i === at ? { ...ruleOf(key), descending: r.descending } : r)) })}
                      options={orderFields.filter((f) => f.value === ruleKey(rule) || !spec.sort.some((r) => ruleKey(r) === f.value))}
                    />
                    <Select
                      hideLabel
                      label={x.sortDirection}
                      value={rule.descending ? "desc" : "asc"}
                      onChange={(way) => change({ sort: spec.sort.map((r, i) => (i === at ? { ...r, descending: way === "desc" } : r)) })}
                      options={[
                        { value: "asc", label: x.ascending },
                        { value: "desc", label: x.descending },
                      ]}
                    />
                    <IconButton icon="close" label={x.removeItem(orderFields.find((f) => f.value === ruleKey(rule))?.label ?? "")} onClick={() => change({ sort: spec.sort.filter((_, i) => i !== at) })} />
                  </div>
                ))}
                {adding(
                  x.addSort,
                  orderFields
                    .filter((f) => !spec.sort.some((r) => ruleKey(r) === f.value))
                    // A metric largest first, a column in its own order, as BI tools start one.
                    .map((f) => ({ label: f.label, onSelect: () => change({ sort: [...spec.sort, { ...ruleOf(f.value), descending: f.value.startsWith("m:") }] }) })),
                )}
              </div>
            )}
            {/* How many rows (a table's rows, a chart's groups): 1000 unless chosen, shown as chosen; all of them; or a number of one's own. */}
            {grouped && (
              <div className="screen-explorer__count">
                <Select
                  label={x.show}
                  value={countChoice}
                  onChange={(value) => {
                    if (value === "custom") return setCustomCount(true);
                    setCustomCount(false);
                    change({ limit: value === "all" ? "all" : Number(value) === GROUPS ? null : Number(value) });
                  }}
                  options={[
                    ...LIMITS.map((n) => ({ value: String(n), label: String(n) })),
                    { value: "all", label: x.showAll },
                    { value: "custom", label: x.customCount },
                  ]}
                />
                {countChoice === "custom" && <CountField value={shownCount} onApply={(n) => change({ limit: n === GROUPS ? null : n })} />}
              </div>
            )}
          </div>
        </div>}
      </Card>
      {/* Outside the card: a dialog is laid out by the page, not by the card's own rules. */}
      {pointed && <PointMenu label={pointed.label} at={pointed.at} items={pointed.items} onClose={() => setPointed(undefined)} />}
      {dialog === "sql" && result && <QueryDialog query={result.query} onClose={() => setDialog(undefined)} />}
      {dialog === "metric" && (
        <AddMetric
          table={table}
          taken={spec.metrics}
          onClose={() => setDialog(undefined)}
          onAdd={(metric) => {
            setDialog(undefined);
            change({ metrics: [...spec.metrics, metric] });
          }}
        />
      )}
      {editing && "time" in editing && spec.time && (
        <TimePopover
          time={spec.time}
          timestamp={timestamp}
          anchor={anchorOf("time")}
          onClose={() => setEditing(undefined)}
          onApply={(span) => {
            setEditing(undefined);
            setRange(span);
          }}
        />
      )}
      {editingFilter && editing && "column" in editing && (
        <FilterPopover
          key={editingFilter.column}
          space={space}
          table={table}
          was={editingFilter}
          anchor={anchorOf(`f:${editingFilter.column}`)}
          onClose={() => {
            // Cancelled: a filter just added was not wanted.
            if (editing.fresh) change({ filters: spec.filters.filter((f) => f.column !== editing.column) });
            setEditing(undefined);
          }}
          onApply={(next) => {
            const kept = next ?? emptyFilter(editing.column);
            setEditing(undefined);
            change({ filters: spec.filters.map((f) => (f.column === editing.column ? kept : f)) });
          }}
        />
      )}
      {editingTotal && editing && "metric" in editing && (
        <MetricFilterPopover
          key={editingTotal.metric}
          name={metricName(spec.metrics[editingTotal.metric] ?? COUNT_ROWS)}
          was={editingTotal}
          anchor={anchorOf(`m:${editingTotal.metric}`)}
          onClose={() => {
            if (editing.fresh) change({ metricFilters: spec.metricFilters.filter((f) => f.metric !== editing.metric) });
            setEditing(undefined);
          }}
          onApply={(next) => {
            const kept = next ?? { metric: editing.metric, min: null, max: null };
            setEditing(undefined);
            change({ metricFilters: spec.metricFilters.map((f) => (f.metric === editing.metric ? kept : f)) });
          }}
        />
      )}
      {(dialog === "saveNew" || dialog === "saveAs") && (
        <NameView
          title={dialog === "saveNew" ? x.saveFirstTitle : x.saveTitle}
          start=""
          hint={x.saveHint}
          busy={saving.busy}
          error={saving.error}
          onSave={(name) => void saveAs(name)}
          onClose={() => setDialog(undefined)}
        />
      )}
      {dialog === "rename" && (
        <NameView title={x.renameTitle} start={view.name} busy={saving.busy} error={saving.error} onSave={(name) => void rename(name)} onClose={() => setDialog(undefined)} />
      )}
      {dialog === "remove" && (
        <ConfirmDialog
          title={x.removeTitle(view.name)}
          body={
            <>
              {x.removeBody}
              {cardOnHome && (
                <span className="screen-explorer__remove-home">
                  <Checkbox label={x.removeFromHomeToo} checked={fromHome} onChange={setFromHome} />
                </span>
              )}
            </>
          }
          confirmLabel={removing.busy ? x.removing : x.removeYes}
          cancelLabel={strings.common.cancel}
          busy={removing.busy}
          error={removing.error}
          onCancel={() => setDialog(undefined)}
          onConfirm={async () => {
            const next = await removing.run(() => client.removeAnalysisView({ space, table: table.name, id: view.id, fromHome }));
            if (!next) return;
            setDialog(undefined);
            setPicked(undefined);
            forget(view.id);
            onChange(next);
            void refreshHome();
            toast(x.removed(view.name));
          }}
        />
      )}
      {actionToast && (
        <div className="oik-toasts screen-explorer__toasts" role="status" aria-live="polite">
          <p className="oik-toast">
            <Icon name="check" />
            <span>{actionToast}</span>
            <button type="button" className="screen-explorer__toast-action" onClick={() => navigate("/")}>
              {x.view}
            </button>
          </p>
        </div>
      )}
    </>
  );
}
