// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Drawing a chart's result with ECharts (Apache-2.0). Loaded on demand, when
// an Analysis view first shows a chart. Only the pieces used are bundled
// (bars, lines, pie, treemap, funnel; axes, legend, tooltip, zooming along the axis;
// the canvas renderer). It
// draws what the node computed and nothing else: no data is fetched or
// totalled here. ECharts needs no script from strings, no WebAssembly and no
// workers, so it runs under the app's own policy.

import * as echarts from "echarts/core";
import { BarChart, FunnelChart, LineChart, PieChart, TreemapChart } from "echarts/charts";
import { DataZoomComponent, GraphicComponent, GridComponent, LegendComponent, TooltipComponent } from "echarts/components";
import { CanvasRenderer } from "echarts/renderers";
import { strings } from "./strings";

echarts.use([BarChart, FunnelChart, LineChart, PieChart, TreemapChart, DataZoomComponent, GraphicComponent, GridComponent, LegendComponent, TooltipComponent, CanvasRenderer]);

/** More groups than this along the axis, and a slider under it shows which part is seen (always on the whole screen). */
const ZOOMED = 40;
/** Columns and bars seen at first when there are more: enough to tell apart. */
const SEEN = 120;

/** What to draw: the groups along the axis, and a value of each for every series. */
export interface Drawing {
  kind: "column" | "bar" | "line" | "area" | "pie" | "treemap" | "funnel";
  groups: string[];
  /** Each series' values, and how they are written when not as `format` writes them (a share as a percentage). */
  series: {
    name: string;
    values: (number | null)[];
    format?: (value: number) => string;
    /** An earlier period's value (具体数值): drawn in its own series' colour, lighter, or as a dashed line. */
    compared?: boolean;
    /** The series it is the earlier value of, when that is drawn too: its colour. */
    of?: number;
    /** A percentage (a share, a difference as a share): on its own axis, on the right, beside values. */
    percent?: boolean;
    /** Its name in the legend when the whole is too long: the metric's name cut, what tells it apart kept. */
    legend?: string;
  }[];
  /** Whether the groups are in time's order: then the newest are seen first when not all fit. */
  newest?: boolean;
  /** Whether the chart fills the screen: then the wheel zooms, and both axes have a slider. */
  full?: boolean;
  /** Tooltips stay available, but drilling, panning, zooming and sliders do not. */
  readOnly?: boolean;
  /** What the values are, for the value axis, when there is no legend. */
  valueName?: string;
  /** Said in the middle of the chart when nothing in it can be drawn: no earlier period to compare with. */
  emptyNote?: string;
  /** A number in the reader's words. */
  format: (value: number) => string;
  /** A group clicked (its place in `groups`), and where, in the window's coordinates. */
  onPick?: (group: number, at: { x: number; y: number }) => void;
}

/** Ink: every series is ink, told apart by its strength. Bold: the five tones, then ink. */
const PALETTES: Record<string, string[]> = {
  ink: ["#141310", "#8b8a86", "#c9c8c4", "#4a4944", "#e2e1dd", "#6f6e6a", "#a7a6a2", "#2f2e2a"],
  bold: ["#ff3d81", "#3ddc97", "#ffd23f", "#c8a2ff", "#ff6b5e", "#111111"],
};

/** A colour's relative luminance (WCAG), from `#rrggbb`. */
function luminance(hex: string): number {
  const channel = (i: number) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** `dark` or white, whichever contrasts more with `fill` (WCAG ratio). */
function labelOn(fill: string, dark: string): string {
  const l = luminance(fill);
  const ratio = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  return ratio(l, luminance(dark)) >= ratio(l, 1) ? dark : "#ffffff";
}

/** The words a funnel's tooltip says. */
const words = strings.explorer;

/** Text made safe to put in a tooltip's HTML. */
function escaped(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** A round step for about `parts` intervals over `span`: 1, 2, 2.5 or 5 times a power of ten. */
function niceStep(span: number, parts: number, whole: boolean): number {
  const raw = span > 0 ? span / parts : 1;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 2.5, 5, 10].find((f) => f * power >= raw) ?? 10) * power;
  return whole ? Math.max(1, Math.round(step)) : step;
}

/**
 * Two value axes whose zeros are at one height, as Looker Studio's "Align
 * both axes to 0": each with round steps, as many below zero and above it
 * as the other, so a growth below zero on the right reads against the
 * values' zero on the left.
 */
function levelled(axes: { values: number[]; whole: boolean }[]): { min: number; max: number; interval: number }[] {
  const ranges = axes.map(({ values, whole }) => {
    const lo = Math.min(0, ...values);
    const hi = Math.max(0, ...values);
    const step = niceStep(hi - lo || 1, 5, whole);
    return { step, below: Math.ceil(-lo / step - 1e-9), above: Math.max(1, Math.ceil(hi / step - 1e-9)) };
  });
  const below = Math.max(...ranges.map((r) => r.below));
  const above = Math.max(...ranges.map((r) => r.above));
  return ranges.map((r) => ({ min: -below * r.step, max: above * r.step, interval: r.step }));
}

function option(drawing: Drawing, host: HTMLElement): echarts.EChartsCoreOption {
  const style = getComputedStyle(host);
  const token = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  const theme = document.documentElement.dataset.theme === "bold" ? "bold" : "ink";
  const ink = token("--ink", "#141310");
  const soft = theme === "bold" ? "#5c5c5c" : "#6f6e6a";
  const rule = theme === "bold" ? "#111111" : "#dcdbd8";
  const faint = theme === "bold" ? "#e9e2d2" : "#eeedea";
  const many = drawing.series.length > 1;
  const text = { fontFamily: style.fontFamily, color: soft, fontSize: 12 };
  const common = {
    color: PALETTES[theme],
    textStyle: text,
    animationDuration: 240,
    legend: {
      show: many,
      type: "scroll",
      top: 0,
      left: 0,
      icon: "rect",
      itemWidth: 10,
      itemHeight: 10,
      textStyle: { ...text, color: ink },
      formatter: (name: string) => drawing.series.find((series) => series.name === name)?.legend ?? name,
      tooltip: { show: drawing.series.some((series) => series.legend), confine: true },
    },
  };
  // Each series' values as it writes them; the value axis's as all its series do, when they agree.
  const formatOf = (series: Drawing["series"][number] | undefined) => series?.format ?? drawing.format;
  const written = (format: (value: number) => string) => (value: unknown) => (typeof value === "number" ? format(value) : "–");
  const axisFormat = new Set(drawing.series.map(formatOf)).size === 1 ? formatOf(drawing.series[0]) : drawing.format;
  const tooltip = {
    confine: true,
    backgroundColor: token("--raised", "#ffffff"),
    borderColor: rule,
    textStyle: { ...text, color: ink },
    valueFormatter: written(drawing.format),
  };
  // A pie: each group a slice of the first series, its share told.
  if (drawing.kind === "pie") {
    const first = drawing.series[0];
    return {
      ...common,
      legend: { show: drawing.groups.length > 1, type: "scroll", orient: "vertical", right: 0, top: "middle", icon: "rect", itemWidth: 10, itemHeight: 10, textStyle: { ...text, color: ink } },
      tooltip: { ...tooltip, trigger: "item" },
      series: [
        {
          type: "pie",
          name: first?.name,
          tooltip: { valueFormatter: written(formatOf(first)) },
          radius: ["0%", "72%"],
          center: ["42%", "52%"],
          cursor: drawing.onPick ? "pointer" : "default",
          itemStyle: { borderColor: token("--raised", "#ffffff"), borderWidth: theme === "bold" ? 2 : 1 },
          label: { fontFamily: style.fontFamily, fontSize: 12, color: ink, formatter: (p: { name: string; percent: number }) => `${p.name}\n${p.percent.toFixed(1)}%` },
          data: drawing.groups
            .map((name, i) => ({ name, value: first?.values[i] ?? 0, group: i }))
            .filter((item) => item.value > 0),
        },
      ],
    };
  }
  if (drawing.kind === "treemap") {
    const first = drawing.series[0];
    return {
      ...common,
      legend: { show: false },
      tooltip: { ...tooltip, trigger: "item" },
      series: [
        {
          type: "treemap",
          left: 0,
          top: 0,
          right: 0,
          bottom: 0,
          roam: false,
          nodeClick: false,
          breadcrumb: { show: false },
          itemStyle: { borderColor: token("--raised", "#ffffff"), borderWidth: 2, gapWidth: 2 },
          tooltip: { valueFormatter: written(formatOf(first)) },
          label: { fontFamily: style.fontFamily, fontSize: 12, formatter: (p: { name: string; value: number }) => `${p.name}\n${formatOf(first)(p.value)}` },
          // Each tile its palette colour, and its label the one that reads on it.
          data: drawing.groups
            .map((name, i) => ({ name, value: Math.max(first?.values[i] ?? 0, 0), group: i }))
            .filter((item) => item.value > 0)
            .map((item, k) => {
              const fill = PALETTES[theme]![k % PALETTES[theme]!.length]!;
              return { ...item, itemStyle: { color: fill }, label: { color: labelOn(fill, /^#[0-9a-f]{6}$/i.test(ink) ? ink : "#141310") } };
            }),
        },
      ],
    };
  }
  // A funnel, as Quick BI draws one: with a dimension, each of its values a
  // stage of the first series, the largest first; with none, each metric a
  // stage, in the order they were chosen. Each stage says its share of the
  // first; its tooltip, also its share of the stage before.
  if (drawing.kind === "funnel") {
    const byMetric = drawing.groups.length <= 1 && drawing.series.length > 1;
    const stages = (
      byMetric
        ? drawing.series.map((series) => ({ name: series.name, value: series.values[0] ?? 0, format: formatOf(series), group: undefined }))
        : drawing.groups
            .map((name, i) => ({ name, value: drawing.series[0]?.values[i] ?? 0, format: formatOf(drawing.series[0]), group: i as number | undefined }))
            .sort((a, b) => b.value - a.value)
    ).filter((stage) => stage.value > 0);
    const largest = Math.max(0, ...stages.map((stage) => stage.value));
    const share = (part: number, whole: number | undefined) => (whole ? `${((part / whole) * 100).toFixed(1)}%` : undefined);
    const ofFirst = (i: number) => share(stages[i]!.value, stages[0]?.value) ?? "–";
    return {
      ...common,
      legend: { show: false },
      tooltip: {
        ...tooltip,
        trigger: "item",
        formatter: (p: { dataIndex: number; marker: string }) => {
          const stage = stages[p.dataIndex];
          if (!stage) return "";
          const before = p.dataIndex > 0 ? share(stage.value, stages[p.dataIndex - 1]?.value) : undefined;
          const lines = [stage.format(stage.value), words.ofFirstStage(ofFirst(p.dataIndex)), ...(before ? [words.ofStageBefore(before)] : [])];
          return `${p.marker}${escaped(stage.name)}<br/>${lines.map(escaped).join("<br/>")}`;
        },
      },
      series: [
        {
          type: "funnel",
          name: byMetric ? undefined : drawing.series[0]?.name,
          left: "2%",
          top: 8,
          bottom: 8,
          width: "58%",
          min: 0,
          max: largest || 1,
          // A stage far smaller than the first still shows.
          minSize: "12%",
          maxSize: "100%",
          sort: "none",
          gap: 2,
          cursor: !byMetric && drawing.onPick ? "pointer" : "default",
          itemStyle: { borderColor: token("--raised", "#ffffff"), borderWidth: theme === "bold" ? 2 : 1 },
          label: {
            position: "right",
            fontFamily: style.fontFamily,
            fontSize: 12,
            color: ink,
            formatter: (p: { dataIndex: number }) => {
              const stage = stages[p.dataIndex];
              return stage ? `${stage.name}\n${stage.format(stage.value)} · ${ofFirst(p.dataIndex)}` : "";
            },
          },
          labelLine: { length: 12, lineStyle: { color: rule } },
          labelLayout: { hideOverlap: true },
          data: stages.map((stage) => ({ name: stage.name, value: stage.value, ...(stage.group === undefined ? {} : { group: stage.group }) })),
        },
      ],
    };
  }
  const across = drawing.kind === "bar";
  const groups = {
    type: "category",
    data: drawing.groups,
    inverse: across,
    axisTick: { show: false },
    axisLine: { lineStyle: { color: rule } },
    axisLabel: { ...text, hideOverlap: true },
  };
  // Values and percentages on one chart: the percentages on an axis of
  // their own, on the right (above a bar chart), as Power BI's line and
  // clustered column chart and Quick BI's 双Y轴 draw them, both zeros level.
  const dual = drawing.series.some((series) => series.percent) && drawing.series.some((series) => !series.percent);
  const sides = dual ? [drawing.series.filter((series) => !series.percent), drawing.series.filter((series) => series.percent)] : [drawing.series];
  // Counts are whole: no ticks between them.
  const wholeOf = (list: Drawing["series"]) => list.every((series) => series.values.every((v) => v === null || Number.isInteger(v)));
  const numbersOf = (list: Drawing["series"]) => list.flatMap((series) => series.values.filter((v): v is number => v !== null));
  const level = dual ? levelled(sides.map((list) => ({ values: numbersOf(list), whole: wholeOf(list) }))) : [];
  const valueAxes = sides.map((list, side) => {
    const format = new Set(list.map(formatOf)).size === 1 ? formatOf(list[0]) : axisFormat;
    // An axis whose values are never below zero says nothing below it, even
    // when it goes there to keep the zeros level.
    const floor = Math.min(0, ...numbersOf(list));
    return {
      type: "value",
      minInterval: wholeOf(list) ? 1 : undefined,
      name: side === 0 ? drawing.valueName : undefined,
      nameLocation: "end",
      nameTextStyle: { ...text, align: across ? "right" : "left", padding: across ? [0, 0, 0, 0] : [0, 0, 4, 0] },
      axisLabel: { ...text, formatter: (value: number) => (value < floor - 1e-9 ? "" : format(value)) },
      splitLine: side === 0 ? { lineStyle: { color: faint } } : { show: false },
      ...(dual ? { ...level[side], position: across ? (side === 0 ? "bottom" : "top") : side === 0 ? "left" : "right" } : {}),
    };
  });
  const values = dual ? valueAxes : valueAxes[0];
  const lines = drawing.kind === "line" || drawing.kind === "area";
  // Each series a colour of the palette in turn; an earlier period's value
  // takes the colour of the series it is the earlier value of.
  const palette = PALETTES[theme]!;
  let next = 0;
  const colors = drawing.series.map((series) => (series.compared && series.of !== undefined ? undefined : palette[next++ % palette.length]!));
  drawing.series.forEach((series, i) => {
    if (colors[i] === undefined) colors[i] = colors[series.of!] ?? palette[next++ % palette.length]!;
  });
  // Any chart along an axis zooms: by dragging it pans, and with Ctrl and
  // the wheel (a trackpad's pinch) it zooms, so the page still scrolls with
  // the wheel alone; on the whole screen the wheel zooms by itself. A slider
  // under the axis (beside it for bars) shows the part seen when there are
  // many groups, and always on the whole screen, with one for the values too.
  const full = Boolean(drawing.full);
  const zoomed = !drawing.readOnly && (drawing.groups.length > ZOOMED || full);
  // Columns and bars too many to tell apart open on a part of them: the
  // newest in time's order, else the first; lines show all.
  const count = drawing.groups.length;
  const part = !lines && count > SEEN ? (drawing.newest ? { startValue: count - SEEN, endValue: count - 1 } : { startValue: 0, endValue: SEEN - 1 }) : {};
  const axis = { ...(across ? { yAxisIndex: 0 } : { xAxisIndex: 0 }), ...part };
  const slider = {
    type: "slider",
    borderColor: rule,
    backgroundColor: "transparent",
    fillerColor: theme === "bold" ? "rgba(17,17,17,0.08)" : "rgba(20,19,16,0.06)",
    dataBackground: { lineStyle: { color: rule }, areaStyle: { color: faint } },
    handleStyle: { color: token("--raised", "#ffffff"), borderColor: soft },
    moveHandleSize: 4,
    showDetail: false,
    brushSelect: false,
  };
  const dataZoom = drawing.readOnly
    ? Object.keys(part).length > 0
      ? [{ type: "inside", ...axis, zoomOnMouseWheel: false, moveOnMouseWheel: false, moveOnMouseMove: false }]
      : undefined
    : drawing.groups.length > 1
      ? [
          { type: "inside", ...axis, zoomOnMouseWheel: full ? true : "ctrl", moveOnMouseWheel: false, moveOnMouseMove: true },
          ...(zoomed ? [{ ...slider, ...axis, ...(across ? { orient: "vertical", right: 4, width: 16 } : { bottom: 4, height: 16 }) }] : []),
          // The values' scale, on the whole screen: only the axis changes, every group stays.
          ...(full
            ? [{ ...slider, ...(across ? { xAxisIndex: 0, bottom: 4, height: 16 } : { yAxisIndex: 0, orient: "vertical", left: 4, width: 16 }), filterMode: "none" }]
            : []),
        ]
      : undefined;
  return {
    ...common,
    tooltip: { ...tooltip, trigger: "axis", axisPointer: { type: lines ? "line" : "shadow" } },
    // The legend on top, and under it the name of the value axis: each a line of its own.
    grid: {
      left: full && !across ? 32 : 4,
      top: many && drawing.valueName && !across ? 60 : many || (drawing.valueName && !across) ? 36 : 12,
      bottom: (across && drawing.valueName ? 24 : 4) + ((zoomed && !across) || (full && across) ? 28 : 0),
      right: zoomed && across ? 40 : 16,
      containLabel: true,
    },
    dataZoom,
    xAxis: across ? values : groups,
    yAxis: across ? groups : values,
    series: drawing.series.map((series, i) => {
      const color = colors[i];
      // A percentage beside values is a line on its own axis; above a bar chart, bars.
      const line = lines || (dual && series.percent && !across);
      const onAxis = dual && series.percent ? (across ? { xAxisIndex: 1 } : { yAxisIndex: 1 }) : {};
      const lighter = series.compared ? (theme === "bold" ? 0.45 : 0.3) : 1;
      return {
        name: series.name,
        type: line ? "line" : "bar",
        data: series.values,
        ...onAxis,
        tooltip: { valueFormatter: written(formatOf(series)) },
        ...(line
          ? {
              showSymbol: drawing.groups.length <= 31,
              symbolSize: 5,
              itemStyle: { color, opacity: series.compared ? 0.6 : 1 },
              // An earlier period's value: the same colour, dashed, as Superset draws a time shift.
              lineStyle: { width: 2, color, ...(series.compared ? { type: "dashed", opacity: 0.6 } : {}) },
              ...(drawing.kind === "area" && !series.compared && !series.percent ? { areaStyle: { color, opacity: 0.14 } } : {}),
            }
          : {
              barMaxWidth: 44,
              // An earlier period's value: a column beside its own, the same colour, lighter.
              itemStyle: { color, opacity: lighter, ...(theme === "bold" ? { borderColor: "#111111", borderWidth: 1.5 } : {}) },
            }),
      };
    }),
    // Nothing to draw: said where the chart would be.
    ...(drawing.emptyNote
      ? {
          graphic: [
            {
              type: "text",
              left: "center",
              top: "middle",
              style: { text: drawing.emptyNote, fill: soft, font: `13px ${style.fontFamily}`, backgroundColor: token("--raised", "#ffffff"), padding: [6, 10] },
            },
          ],
        }
      : {}),
  };
}

/** A chart in `host`, redrawn with each drawing and when the host changes size. */
export function mount(host: HTMLElement): { draw(drawing: Drawing): void; dispose(): void } {
  const chart = echarts.init(host);
  const sized = new ResizeObserver(() => chart.resize());
  sized.observe(host);
  let shown: Drawing | undefined;
  // A click on a slice or a tile: the group it is. On columns, bars and
  // lines, anywhere in a group's band (where its tooltip shows), not only on
  // the bar itself.
  const point = (event: unknown) => {
    const e = event as { clientX?: number; clientY?: number } | undefined;
    return { x: e?.clientX ?? 0, y: e?.clientY ?? 0 };
  };
  chart.on("click", (params) => {
    const data = params.data as { group?: number } | undefined;
    if (typeof data?.group === "number") shown?.onPick?.(data.group, point(params.event?.event));
  });
  chart.getZr().on("click", (event) => {
    const kind = shown?.kind;
    if (!shown?.onPick || kind === "pie" || kind === "treemap" || kind === "funnel") return;
    const at = [event.offsetX, event.offsetY];
    if (!chart.containPixel({ gridIndex: 0 }, at)) return;
    const [x, y] = chart.convertFromPixel({ gridIndex: 0 }, at) as number[];
    const group = Math.round(kind === "bar" ? (y ?? -1) : (x ?? -1));
    if (group >= 0 && group < shown.groups.length) shown.onPick(group, point(event.event));
  });
  // A hand over what drills in.
  chart.getZr().on("mousemove", (event) => {
    if (shown?.kind === "pie" || shown?.kind === "treemap" || shown?.kind === "funnel") return;
    const over = Boolean(shown?.onPick) && chart.containPixel({ gridIndex: 0 }, [event.offsetX, event.offsetY]);
    chart.getZr().setCursorStyle(over ? "pointer" : "default");
  });
  return {
    draw: (drawing) => {
      shown = drawing;
      chart.setOption(option(drawing, host), true);
      host.style.cursor = "";
    },
    dispose: () => {
      sized.disconnect();
      chart.dispose();
    },
  };
}
