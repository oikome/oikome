// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// A chart published to Home: its saved description, computed again from the
// table as it is now. The analysis explorer owns the drawing and drill code;
// a card's drills live only here, never in the published chart or its state.

import { useEffect, useMemo, useState } from "react";
import { Button, ConfirmDialog, ErrorText, Icon, Menu, PointMenu } from "@oikome/ui";
import type { MenuItem } from "@oikome/ui";
import { OikomeError } from "@oikome/client";
import type { ChartLevel, ChartResult, ChartSpec, FileAnalysis, HomeCard, HomeChart } from "@oikome/client";
import type { Drawing } from "../chartDraw";
import { asSentence, errorMessage, useAction, useCapabilities, useClient } from "../data";
import { strings } from "../strings";
import { Link, navigate } from "../router";
import {
  axisOf,
  chartOf,
  COUNT_ROWS,
  drilled,
  drillItems,
  DrillPath,
  Drawn,
  finerOf,
  fitted,
  isNumber,
  isTimestamp,
  keyName,
  missingOf,
  number,
  ResultTable,
  settle,
  shownFields,
  shownName,
  shownOf,
} from "./Explorer";
import type { Step } from "./Explorer";

const s = strings.home;
const x = strings.explorer;
const TABLE_ROWS = 6;
const SEEN = 120;

export interface HomeChartAnalysis {
  data?: FileAnalysis;
  error?: unknown;
}

export function homeChartWidth(chart: HomeChart): number {
  try {
    const spec = chartOf(JSON.parse(chart.config));
    return spec?.chart === "pie" || spec?.chart === "treemap" || spec?.chart === "funnel" ? 4 : 6;
  } catch {
    return 6;
  }
}

const missingTable = (error: unknown) => error instanceof OikomeError && error.code === "not_found";

export function HomeChartCard({
  card,
  analysis,
  revision,
  onRetry,
  onRemove,
  onDeleted,
}: {
  card: HomeCard & { chart: HomeChart };
  analysis?: HomeChartAnalysis;
  revision: number;
  onRetry: () => void;
  onRemove?: () => void;
  onDeleted?: () => void;
}) {
  const client = useClient();
  const capabilities = useCapabilities();
  const removing = useAction();
  const [result, setResult] = useState<ChartResult>();
  const [failure, setFailure] = useState<unknown>();
  const [retry, setRetry] = useState(0);
  const [draft, setDraft] = useState<ChartSpec>();
  const [steps, setSteps] = useState<{ label: string; before: ChartSpec }[]>([]);
  const [pointed, setPointed] = useState<{ at: { x: number; y: number }; items: MenuItem[]; label: string }>();
  const [deleting, setDeleting] = useState(false);
  const chart = card.chart;
  const name = chart.name || x.defaultChart;
  const table = analysis?.data?.tables.find((candidate) => candidate.name === chart.table);
  const snapshot = useMemo(() => {
    try {
      return chartOf(JSON.parse(chart.config));
    } catch {
      return undefined;
    }
  }, [chart.config]);
  useEffect(() => {
    setDraft(undefined);
    setSteps([]);
  }, [chart.config]);
  const baseSpec = snapshot && table ? fitted(snapshot, table) : undefined;
  const spec = table && (draft ?? snapshot) ? fitted(draft ?? snapshot!, table) : undefined;
  const asked = spec ? JSON.stringify(spec) : "";

  useEffect(() => {
    if (!spec || !table) return;
    let stale = false;
    setResult(undefined);
    setFailure(undefined);
    client.analysisChart({ space: chart.space, table: chart.table, spec }).then(
      (answer) => {
        if (!stale) setResult(answer);
      },
      (error: unknown) => {
        if (!stale) setFailure(error);
      },
    );
    return () => {
      stale = true;
    };
  }, [client, chart.space, chart.table, table?.builtAtMs, asked, revision, retry]);

  const error = analysis?.error ?? failure;
  const gone = missingTable(error) || (analysis?.data !== undefined && table === undefined);
  const grouped = spec ? spec.time !== null || spec.dimensions.length > 0 : false;
  const metrics = spec && (spec.metrics.length > 0 || (!grouped && spec.pivots.length === 0)) ? spec.metrics : [COUNT_ROWS];
  // What is drawn, and what a click on a group does, as in the analysis
  // explorer: a table of groups drills from its rows as a chart does from its marks.
  const axis = useMemo(
    () => (result && spec && !result.rows ? axisOf(result, metrics, shownOf(spec)) : undefined),
    // `metrics` and `spec` follow `asked`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [result, asked],
  );
  const missing = result && spec && !result.rows ? missingOf(result, metrics, shownOf(spec)) : undefined;
  const fields = table ? shownFields(table) : [];
  const used = spec ? [...(spec.time ? [spec.time.column] : []), ...spec.dimensions.map((d) => d.column), ...spec.pivots.map((d) => d.column)] : [];
  const drillBy = fields.filter((field) => !used.includes(field.name) && !isNumber(field));
  const timestamp = table && spec?.time ? isTimestamp(table.fields.find((field) => field.name === spec.time?.column)) : false;
  const finer = axis?.columns.some((column) => column.grain) && spec?.time ? finerOf(spec.time.grain, timestamp) : undefined;
  const clickable = Boolean(axis && axis.columns.length > 0 && (finer || drillBy.length > 0));
  // A drill changes only what this card shows, until Home is left or reloaded.
  const drill = (label: string, step: Step) => {
    if (!spec) return;
    setDraft(settle(drilled(spec, step)));
    setSteps((current) => [...current, { label, before: spec }]);
  };
  const back = (to: number) => {
    const step = steps[to];
    if (!step) return;
    setDraft(to === 0 ? undefined : step.before);
    setSteps((current) => current.slice(0, to));
  };
  const actionsAt = (columns: ChartLevel[], keys: (string | null)[]): MenuItem[] => drillItems(columns, keys, { timestamp, by: drillBy, drill });
  const pointAt = (columns: ChartLevel[], keys: (string | null)[], at: { x: number; y: number }) => {
    const items = actionsAt(columns, keys);
    if (items.length > 0) setPointed({ at, items, label: columns.map((column, j) => keyName(column, keys[j] ?? null)).join(" / ") });
  };
  const named = axis ? JSON.stringify(axis) : "";
  const drawing = useMemo((): Drawing | undefined => {
    if (!axis || !spec || spec.chart === "table") return undefined;
    return {
      kind: spec.chart,
      groups: axis.labels,
      series: axis.series,
      valueName: metrics.length === 1 ? shownName(metrics[0]!, shownOf(spec)) : undefined,
      emptyNote: missing?.empty,
      newest: Boolean(spec.time && spec.sort.length === 0),
      readOnly: true,
      format: number,
      onPick: clickable
        ? (i, at) => {
            // A period put in its place with no rows has nothing to drill into.
            if (axis.series.some((series) => series.values[i] !== null)) pointAt(axis.columns, axis.keys[i] ?? [], at);
          }
        : undefined,
    };
    // `pointAt` stands for the chart shown, which `axis` and `asked` follow.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [named, asked, clickable, missing?.empty]);
  const empty = result !== undefined && (result.rows ? result.rows.rows.length === 0 : result.groups.length === 0);
  const rowCount = result?.rows?.rows.length ?? result?.groups.length ?? 0;
  const moreRows = spec?.chart === "table" ? Math.max(0, rowCount - TABLE_ROWS) : 0;
  // Only the marks drawn are cut to what fits; a table says how many rows are left.
  const clipped = axis && drawing && !["line", "area", "pie", "treemap", "funnel"].includes(drawing.kind) && axis.labels.length > SEEN;
  const facts = result && table
    ? [
        result.matched === table.rows ? undefined : x.matched(result.matched, table.rows),
        result.rows && result.truncated ? x.firstRows(result.rows.rows.length) : undefined,
        !result.rows && result.truncated
          ? spec?.time && spec.sort.length === 0 && spec.limit === null
            ? x.latestGroups(result.groups.length)
            : x.firstGroups(result.groups.length)
          : undefined,
        clipped ? (spec?.time && spec.sort.length === 0 ? x.latestGroups(SEEN) : x.firstGroups(SEEN)) : undefined,
        moreRows > 0 ? s.moreRows(moreRows) : undefined,
        snapshot && baseSpec && JSON.stringify(snapshot) !== JSON.stringify(baseSpec) ? s.fieldsLeftOut : undefined,
      ].filter((fact): fact is string => fact !== undefined)
    : [];
  const params = new URLSearchParams({ view: "analysis", table: chart.table, home_card: card.id });
  if (chart.view) params.set("chart", chart.view);
  const analysisPath = `/collections/${encodeURIComponent(chart.space)}?${params}`;
  const retryCard = () => {
    if (analysis?.error || !table) onRetry();
    else setRetry((value) => value + 1);
  };
  // The card's own menu: the chart it shows is edited or deleted where it
  // is kept; one whose chart was deleted opens as a new chart there.
  const menuItems: MenuItem[] = capabilities.readOnly ? [] : gone
    ? [{ label: x.removeFromHome, onSelect: onRemove! }]
    : chart.view
      ? [
          { label: x.editChart, onSelect: () => navigate(analysisPath) },
          { label: x.removeFromHome, onSelect: onRemove! },
          { label: x.deleteChart, destructive: true, apart: true, onSelect: () => setDeleting(true) },
        ]
      : [
          { label: x.openAnalysis, onSelect: () => navigate(analysisPath) },
          { label: x.removeFromHome, onSelect: onRemove! },
        ];

  return (
    <>
      <section id={`home-card-${card.id}`} className="oik-card screen-panel screen-home-chart" aria-label={name}>
        <header className="screen-home-chart__head">
          <div className="screen-home-chart__head-text">
            <h2 className="screen-home-chart__heading">
              {capabilities.readOnly ? (
                <span className="screen-home-chart__title"><span>{name}</span></span>
              ) : (
                <Link to={analysisPath} className="screen-home-chart__title">
                  <span>{name}</span>
                  <Icon name="chevron" />
                </Link>
              )}
            </h2>
            <p className="screen-home-chart__meta">
              <code translate="no">{chart.space}.{chart.table}</code>
              {chart.by && <span>{x.madeByShort(chart.by)}</span>}
            </p>
          </div>
          {!capabilities.readOnly && (
            <span className="screen-home-chart__menu">
              <Menu label={x.chartActions(name)} items={menuItems} />
            </span>
          )}
        </header>
        <div className="screen-home-chart__body">
          {steps.length > 0 && !gone && <DrillPath steps={steps} onBack={back} />}
          {gone ? (
            <div className="screen-home-chart__problem">
              <p>{s.tableGone}</p>
              {!capabilities.readOnly && <Button onClick={onRemove}>{x.removeFromHome}</Button>}
            </div>
          ) : error || !snapshot ? (
            <div className="screen-home-chart__problem">
              <ErrorText>
                {x.failed} {error ? errorMessage(error, asSentence) : strings.errors.invalid}
              </ErrorText>
              <Button onClick={retryCard}>{strings.common.retry}</Button>
            </div>
          ) : !table || !result ? (
            <div className="screen-home-chart__loading oik-skel" role="status" aria-label={x.loading} />
          ) : empty ? (
            <p className="screen-panel__empty">{x.noRows}</p>
          ) : drawing ? (
            <Drawn drawing={drawing} label={name} />
          ) : (
            <ResultTable
              result={result}
              metrics={metrics}
              grain={spec?.time?.grain}
              maxRows={TABLE_ROWS}
              label={name}
              onPick={clickable ? (i, at) => pointAt(result.columns, result.groups[i]?.keys ?? [], at) : undefined}
              // A period put in its place with no rows has nothing to drill into.
              canPick={(i) => Boolean(result.groups[i]?.values.some((value) => value !== null)) && actionsAt(result.columns, result.groups[i]?.keys ?? []).length > 0}
            />
          )}
        </div>
        {(facts.length > 0 || (missing && missing.notes.length > 0)) && !error && (
          <footer className="screen-home-chart__facts">
            {facts.map((fact) => <span key={fact}>{fact}</span>)}
            {missing?.notes.map((note) => (
              <span key={note} className="screen-home-chart__note">
                <Icon name="info" />
                {note}
              </span>
            ))}
          </footer>
        )}
      </section>
      {pointed && <PointMenu label={pointed.label} at={pointed.at} items={pointed.items} onClose={() => setPointed(undefined)} />}
      {deleting && chart.view && (
        <ConfirmDialog
          title={x.deleteChartTitle(name)}
          body={x.deleteChartBody}
          confirmLabel={removing.busy ? x.deleting : x.deleteYes}
          cancelLabel={strings.common.cancel}
          busy={removing.busy}
          error={removing.error}
          onCancel={() => setDeleting(false)}
          onConfirm={async () => {
            const removed = await removing.run(() => client.removeAnalysisView({ space: chart.space, table: chart.table, id: chart.view!, fromHome: true }));
            if (!removed) return;
            setDeleting(false);
            onDeleted?.();
          }}
        />
      )}
    </>
  );
}
