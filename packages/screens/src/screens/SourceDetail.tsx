// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// A source, opened: what it brings into which collection, how it is doing,
// its recent syncs, and its settings (how often it is read, pausing it, and
// removing it), as the prototype's source page. A CSV source can become its
// file in a file collection.

import { useEffect, useState } from "react";
import {
  Banner,
  Button,
  Card,
  ConfirmDialog,
  Dialog,
  EmptyState,
  ErrorText,
  Segmented,
  Select,
  Status,
  Switch,
  useToast,
} from "@oikome/ui";
import type { SourceRun, SourceSummary, SpaceSummary } from "@oikome/client";
import { forgetPreviews } from "../content";
import { useAction, useClient, useLoad } from "../data";
import { dayAndTime, homeRelative, listNames, sameDayTime } from "../format";
import { ScreenHeader } from "../parts";
import { Link, navigate } from "../router";
import { strings } from "../strings";
import { AllowNotionNetwork, EditNotionPages, UpdateNotionToken } from "./NotionSource";
import { Holds, SyncProgress, lastText, nextText, notionRootsText, placeName, statusOf } from "./Sources";

const s = strings.sources;
const c = strings.collections;

/** Where a value set apart goes in a sentence. */
const PLACE = "\u0000";

/** How often a source can be read, in seconds; `ask` only when asked. */
const EVERY = (): { value: string; label: string }[] => [
  { value: "60", label: s.every.minute },
  { value: "300", label: s.every.five },
  { value: "1800", label: s.every.thirty },
  { value: "3600", label: s.every.hourly },
  { value: "86400", label: s.every.daily },
  { value: "ask", label: s.every.ask },
];

/** What a sync did, in words. */
function runText(run: SourceRun, kind: SourceSummary["kind"]): string {
  const since = run.count > 1 ? ` ${s.runSince(sameDayTime(run.firstMs))}` : "";
  if (run.failure) return `${run.failure}${since}`;
  const parts = [
    kind === "notion" && run.added != null && run.added > 0 ? s.runAdded(run.added) : null,
    kind === "notion" && run.updated != null && run.updated > 0 ? s.runUpdated(run.updated) : null,
    kind !== "notion" && run.upserted > 0 ? s.runChanged(run.upserted) : null,
    run.deleted > 0 ? s.runRemoved(run.deleted) : null,
  ].filter(Boolean);
  return parts.length > 0 ? listNames(parts as string[]) : `${s.runNothing}${since}`;
}

/** A CSV source's file into a file collection that exists (a file does
 * not become a collection); the collection the source wrote stays. */
function ConvertToFile({
  source,
  spaces,
  onClose,
}: {
  source: SourceSummary;
  spaces: SpaceSummary[];
  onClose: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const converting = useAction();
  const file = source.place.split(/[\\/]/).pop() ?? source.place;
  const collections = spaces.filter((space) => space.kind !== "remote" && space.inPlace);
  // None chosen at first: where a file goes is the owner's choice.
  const [into, setInto] = useState("");

  const convert = async () => {
    const done = await converting.run(() => client.convertSourceToFile({ source: source.name, space: into }));
    if (!done) return;
    forgetPreviews();
    toast(s.converted(file, done.space.name));
    onClose();
    navigate(`/collections/${encodeURIComponent(done.space.name)}`);
  };

  return (
    <Dialog
      title={s.convertTitle}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button variant="primary" disabled={into === "" || converting.busy} onClick={() => void convert()}>
            {converting.busy ? s.converting : s.convertYes}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{s.convertBody(file)}</p>
      {collections.length > 0 ? (
        <Select
          label={c.addTo}
          value={into}
          onChange={(value) => {
            setInto(value);
            converting.clear();
          }}
          options={[
            { value: "", label: c.chooseCollection },
            ...collections.map((space) => ({ value: space.name, label: space.name })),
          ]}
        />
      ) : (
        <p className="screen-help">{s.convertNeedsCollection}</p>
      )}
      <p className="screen-help">{s.convertKeeps(source.space)}</p>
      {converting.busy && (
        <span className="screen-progress" role="progressbar" aria-label={s.converting}>
          <i />
        </span>
      )}
      {converting.error && <ErrorText>{converting.error}</ErrorText>}
    </Dialog>
  );
}

export function SourceDetail({ name }: { name: string }) {
  const client = useClient();
  const toast = useToast();
  const sources = useLoad(() => client.listSources(), []);
  const spaces = useLoad(() => client.listSpaces(), []);
  const runs = useLoad(() => client.listSourceRuns({ source: name }), [name]);
  const sync = useAction();
  const change = useAction();
  const remove = useAction();
  const [removing, setRemoving] = useState(false);
  const [converting, setConverting] = useState(false);
  const [editingPages, setEditingPages] = useState(false);
  const [updatingToken, setUpdatingToken] = useState(false);
  const running = Boolean(sources.data?.find((item) => item.name === name)?.notion?.progress);
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => {
      sources.reload();
      runs.reload();
    }, 1500);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running]);

  if (sources.error) return <ErrorText>{sources.error}</ErrorText>;
  if (!sources.data) return <div className="screen-page-skeleton oik-skel" aria-hidden="true" />;
  const source = sources.data.find((x) => x.name === name);
  if (!source) {
    return (
      <Card>
        <EmptyState title={s.goneTitle} body={s.goneBody} action={<Link to="/sources">{strings.nav.sources}</Link>} />
      </Card>
    );
  }
  const space = spaces.data?.find((x) => x.name === source.space);
  const status = statusOf(source);
  const title = placeName(source.place);
  const into = (
    <Link to={`/collections/${encodeURIComponent(source.space)}`} className="oik-link screen-link-mono">
      {source.space}{source.table ? ` / ${source.table}` : ""}
    </Link>
  );
  // The collection's link goes where the language puts it in the sentence.
  const [before, after = ""] = s.brings(s.what[source.kind] ?? s.what.csv, PLACE).split(PLACE);
  const reload = () => {
    sources.reload();
    runs.reload();
  };
  const set = async (next: () => Promise<SourceSummary>, said?: (done: SourceSummary) => string) => {
    const done = await change.run(next);
    if (done) {
      if (said) toast(said(done));
      reload();
    }
  };

  return (
    <>
      <ScreenHeader label={s.label} title={title} lede={<>{before}{into}{after}</>}>
        <Button
          variant="primary"
          icon="sync"
          disabled={sync.busy || running || source.networkRequired || source.pluginOff}
          spinning={sync.busy}
          onClick={async () => {
            const done = await sync.run(() => client.pullSource({ source: source.name }));
            if (source.kind !== "notion") forgetPreviews(source.space);
            reload();
            if (done) toast(source.kind === "notion" ? s.syncStarted : s.synced(title));
          }}
        >
          {s.syncNow}
        </Button>
        {source.kind === "csv" && <Button onClick={() => setConverting(true)}>{s.convert}</Button>}
      </ScreenHeader>
      {sync.error && <ErrorText>{sync.error}</ErrorText>}

      {source.pluginOff && (
        <Banner
          title={s.pluginOffTitle}
          body={s.pluginOffBody}
          action={<Button onClick={() => navigate("/plugins")}>{s.openPlugins}</Button>}
        />
      )}

      {source.networkRequired && !source.pluginOff && (
        <Banner
          title={strings.plugins.network.sourceRequired("Notion")}
          body={strings.plugins.network.sourceRequiredBody}
          action={<AllowNotionNetwork source={source.name} onAllowed={reload} />}
        />
      )}

      {status.kind === "bad" && source.failure && (
        <Banner
          title={source.failure}
          body={s.badBody(source.space)}
          action={source.failureReason === "notion_token_rejected" ? (
            <Button onClick={() => setUpdatingToken(true)}>{s.notion.updateToken}</Button>
          ) : undefined}
        />
      )}

      <dl className="oik-card screen-facts">
        <div>
          <dt className="oik-label">{s.colStatus}</dt>
          <dd>
            <Status kind={status.kind}>{status.label}</Status>
            {source.notion?.progress && <SyncProgress progress={source.notion.progress} />}
          </dd>
        </div>
        <div>
          <dt className="oik-label">{s.colWhen}</dt>
          <dd>
            {lastText(source)} · {nextText(source)}
          </dd>
        </div>
        <div>
          <dt className="oik-label">{s.colHolds}</dt>
          <dd>
            <Holds space={space} source={source} />
          </dd>
        </div>
        <div>
          <dt className="oik-label">{s.reads}</dt>
          <dd translate="no" title={source.place}>
            {source.kind === "notion"
              ? notionRootsText(source)
              : source.kind === "photos" || source.kind === "notes"
                ? s.readsFolder(homeRelative(source.place))
                : s.readsFile(homeRelative(source.place))}
            {source.plugin && source.kind !== "notion" && <span className="screen-facts__note"> · {source.plugin} / {source.capability}</span>}
          </dd>
        </div>
      </dl>

      <div className="screen-dash screen-dash--split screen-source-page">
        <section className="oik-card screen-panel" aria-label={s.recent}>
          <header className="screen-panel__head">
            <h2 className="oik-label">{s.recent}</h2>
            <span className="screen-panel__aside">{s.kept30}</span>
          </header>
          {runs.error ? (
            <p className="screen-panel__empty">{runs.error}</p>
          ) : !runs.data ? (
            <span className="oik-skel screen-panel__skeleton" aria-hidden="true" />
          ) : runs.data.length === 0 ? (
            <p className="screen-panel__empty">{s.noRuns}</p>
          ) : (
            <ol className="screen-runs">
              {runs.data.map((run) => (
                <li key={`${run.firstMs}-${run.atMs}`} className="screen-runs__row">
                  <span className="screen-runs__when">{dayAndTime(run.atMs)}</span>
                  <span className="screen-runs__what">{runText(run, source.kind)}</span>
                  <Status kind={run.failure ? "bad" : "ok"}>{run.failure ? s.failed : s.done}</Status>
                </li>
              ))}
            </ol>
          )}
        </section>

        <section className="oik-card screen-panel" aria-label={strings.nav.settings}>
          <header className="screen-panel__head">
            <h2 className="oik-label">{strings.nav.settings}</h2>
          </header>
          <div className="screen-source-settings">
            <div className="screen-source-settings__field">
              <span className="oik-label">{s.checkNew}</span>
              <Segmented
                label={s.checkNew}
                value={source.everySecs == null ? "ask" : String(source.everySecs)}
                onChange={(value) =>
                  void set(() =>
                    client.setSourceEvery({ source: source.name, everySecs: value === "ask" ? null : Number(value) }),
                  )
                }
                options={EVERY()}
              />
            </div>
            <div className="screen-source-settings__row">
              <span>{s.pauseThis}</span>
              <Switch
                label={s.pauseThis}
                checked={source.paused}
                disabled={change.busy}
                onChange={(paused) =>
                  void set(
                    () => client.pauseSource({ source: source.name, paused }),
                    (done) => (done.paused ? s.pausedToast(title) : s.resumed(title)),
                  )
                }
              />
            </div>
            <div className="screen-source-settings__row">
              <span>{s.goesInto}</span>
              {into}
            </div>
            {source.kind === "notion" && (
              <>
                <div className="screen-source-settings__field">
                  <span className="oik-label">{s.notion.pages}</span>
                  <span>{(source.notion?.roots ?? []).map((root) => root.title || s.notion.untitled).join(s.notion.rootSeparator)}</span>
                  <Button disabled={running} onClick={() => setEditingPages(true)}>{s.notion.changePages}</Button>
                </div>
                <div className="screen-source-settings__row">
                  <span>{s.notion.secret}</span>
                  <Button disabled={running} onClick={() => setUpdatingToken(true)}>{s.notion.updateToken}</Button>
                </div>
              </>
            )}
            {change.error && <ErrorText>{change.error}</ErrorText>}
          </div>
          <footer className="screen-panel__foot">
            <Button variant="quiet" onClick={() => setRemoving(true)}>
              {s.removeShort}
            </Button>
          </footer>
        </section>
      </div>

      {converting && (
        <ConvertToFile source={source} spaces={spaces.data ?? []} onClose={() => setConverting(false)} />
      )}
      {editingPages && (
        <EditNotionPages source={source} onClose={() => setEditingPages(false)} onSaved={reload} />
      )}
      {updatingToken && (
        <UpdateNotionToken source={source} onClose={() => setUpdatingToken(false)} onSaved={reload} />
      )}
      {removing && (
        <ConfirmDialog
          title={s.removeTitle(title)}
          body={s.removeBody(source.space, title)}
          confirmLabel={s.removeYes}
          cancelLabel={strings.common.cancel}
          busy={remove.busy}
          error={remove.error}
          onConfirm={async () => {
            const done = await remove.run(() => client.removeSource({ source: source.name }));
            if (done) {
              toast(s.removed(title));
              navigate("/sources", { replace: true });
            }
          }}
          onCancel={() => {
            setRemoving(false);
            remove.clear();
          }}
        />
      )}
    </>
  );
}
