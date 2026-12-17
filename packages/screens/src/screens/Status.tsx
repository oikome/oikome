// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Status: the small answer before the whole machine. A bell in the top bar
// opens the few things that need the owner now; the Status page has all of
// them, the six areas, and the choices to ignore an issue until it changes.

import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Button, Dialog, ErrorText, Icon, Menu, Status, useToast } from "@oikome/ui";
import { useAction, useClient } from "../data";
import type { Loaded } from "../data";
import { strings } from "../strings";
import type { StatusArea, StatusData, StatusIssue } from "../status";
import { ScreenHeader } from "../parts";
import { Link, navigate, useLocation } from "../router";

const s = strings.status;

function issueStatus(issue: StatusIssue): "bad" | "idle" {
  return issue.severity === "attention" ? "bad" : "idle";
}

function detailDialog(issue: StatusIssue, close: () => void, ignore: (issue: StatusIssue) => void, unignore: (issue: StatusIssue) => void): ReactNode {
  return (
    <Dialog
      title={issue.title}
      closeLabel={strings.common.close}
      onClose={close}
      footer={
        <>
          {issue.ignored ? (
            <Button variant="quiet" onClick={() => unignore(issue)}>{s.unignore}</Button>
          ) : (
            <Button variant="quiet" onClick={() => ignore(issue)}>{s.ignoreUntil}</Button>
          )}
          <Button onClick={close}>{strings.common.close}</Button>
          {!issue.ignored && (
            <Button variant="primary" onClick={() => { close(); navigate(issue.to); }}>{issue.action}</Button>
          )}
        </>
      }
    >
      <div className="screen-status-detail">
        <p className="screen-status-detail__eyebrow">{issue.eyebrow}</p>
        <p className="screen-status-detail__lede">{issue.detail}</p>
        <dl className="screen-status-detail__facts">
          <div><dt>{s.whatAffected}</dt><dd>{issue.affected}</dd></div>
          {issue.lastGood && <div><dt>{s.lastGoodBackup}</dt><dd>{issue.lastGood}</dd></div>}
        </dl>
        <div className="screen-status-detail__next">
          <h3>{s.whatToDo}</h3>
          <p>{issue.advice}</p>
        </div>
      </div>
    </Dialog>
  );
}

/** The rows of one severity group. Every title opens the same detail; ⋯ only hides this issue. */
function IssueGroup({
  title, count, tone, issues, ignore, unignore, onOpen,
}: {
  title: string;
  count: number;
  tone?: "attention";
  issues: StatusIssue[];
  ignore: (issue: StatusIssue) => void;
  unignore: (issue: StatusIssue) => void;
  onOpen: (issue: StatusIssue) => void;
}) {
  return (
    <section className={`oik-group screen-status-block${tone ? " screen-status-block--attention" : ""}`}>
      <header className="oik-group__head screen-status-block__head">
        <h2 className="oik-group__title">{title}</h2>
        <span className="screen-status-block__count">{count}</span>
      </header>
      <ul className="oik-group__body screen-status-issues">
        {issues.map((issue) => (
          <li key={issue.id} className="oik-group__item screen-status-issue">
            <span className="screen-status-issue__mark">
              <Status kind={issueStatus(issue)}><span className="oik-visually-hidden">{issue.severity === "attention" ? s.needsAttention : s.toWatch}</span></Status>
            </span>
            <div className="screen-status-issue__text">
              <div className="screen-status-issue__eyebrow">{issue.eyebrow}</div>
              <h3 className="screen-status-issue__title">
                <button type="button" onClick={() => onOpen(issue)}>{issue.title}</button>
              </h3>
              <p className="screen-status-issue__detail">{issue.detail}</p>
            </div>
            <div className="screen-status-issue__side">
              {issue.ignored ? (
                <button type="button" className="oik-link screen-status-issue__action" onClick={() => unignore(issue)}>{s.unignore}</button>
              ) : (
                <>
                  <Link to={issue.to} className="oik-link screen-status-issue__action">{issue.action}</Link>
                  <Menu label={s.moreFor(issue.title)} items={[{ label: s.ignoreUntil, hint: s.comesBack, onSelect: () => ignore(issue) }]} />
                </>
              )}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}

function AreaLink({ area }: { area: StatusArea }) {
  return (
    <li className="screen-status-area">
      <Link to={area.to} className="screen-status-area__link">
        <span className="screen-status-area__name">{area.label}</span>
        <span className="screen-status-area__value">{area.value}</span>
        <span className="screen-status-issue__eyebrow screen-status-area__note">
          {area.severity && <Status kind={area.severity === "attention" ? "bad" : "idle"}><span className="oik-visually-hidden">{area.severity === "attention" ? s.needsAttention : s.toWatch}</span></Status>}
          <span>{area.note}</span>
        </span>
      </Link>
    </li>
  );
}

function Areas({ areas }: { areas: StatusArea[] }) {
  return (
    <section className="oik-group screen-status-block">
      <header className="oik-group__head screen-status-block__head">
        <h2 className="oik-group__title">{s.byArea}</h2>
      </header>
      <ul className="screen-status-areas">
        {areas.map((area) => <AreaLink key={area.key} area={area} />)}
      </ul>
      <p className="oik-group__footnote">{s.footnote}</p>
    </section>
  );
}

/** The page at /status (and /status?ignored=1, its ignored list). */
export function StatusScreen({ loaded }: { loaded: Loaded<StatusData> }) {
  const toast = useToast();
  const client = useClient();
  const action = useAction();
  const { query } = useLocation();
  const ignoredView = query.get("ignored") === "1";
  const [openedId, setOpenedId] = useState<string>();
  const data = loaded.data;

  function ignore(issue: StatusIssue) {
    void action.run(async () => {
      await client.ignoreStatus({ id: issue.id, fingerprint: issue.fingerprint });
      setOpenedId(undefined);
      loaded.reload();
      toast(s.ignoredToast);
    });
  }
  function unignore(issue: StatusIssue) {
    void action.run(async () => {
      await client.unignoreStatus({ id: issue.id });
      setOpenedId(undefined);
      loaded.reload();
      toast(s.unignoredToast);
    });
  }
  function open(issue: StatusIssue) {
    setOpenedId(issue.id);
  }

  if (!data) {
    if (loaded.error) {
      return (
        <>
          <ScreenHeader label={s.title} title={s.title} />
          <ErrorText>{loaded.error}</ErrorText>
          <Button onClick={loaded.reload}>{strings.common.retry}</Button>
        </>
      );
    }
    return <ScreenHeader label={s.title} title={strings.common.loading} />;
  }

  const active = data.issues.filter((issue) => !issue.ignored);
  const attention = active.filter((issue) => issue.severity === "attention");
  const watch = active.filter((issue) => issue.severity === "watch");
  const ignored = data.issues.filter((issue) => issue.ignored);
  const shown = ignoredView ? ignored : active;
  const opened = openedId ? data.issues.find((issue) => issue.id === openedId) : undefined;
  const title = ignoredView ? s.ignoredTitle(ignored.length) : s.summary(attention.length);

  return (
    <>
      <ScreenHeader label={s.title} title={title}>
        {ignoredView ? (
          <Link to="/status" className="oik-link">{s.back}</Link>
        ) : ignored.length > 0 ? (
          <Link to="/status?ignored=1" className="oik-link">{s.ignoredLink(ignored.length)}</Link>
        ) : null}
      </ScreenHeader>
      {action.error && <ErrorText>{action.error}</ErrorText>}
      <div className="screen-status">
        {ignoredView ? (
          ignored.length > 0 && (
            <IssueGroup title={s.ignored} count={ignored.length} issues={ignored}
              ignore={ignore} unignore={unignore} onOpen={open} />
          )
        ) : (
          <>
            {attention.length > 0 && (
              <IssueGroup title={s.needsAttention} count={attention.length} tone="attention" issues={attention}
                ignore={ignore} unignore={unignore} onOpen={open} />
            )}
            {watch.length > 0 && (
              <IssueGroup title={s.toWatch} count={watch.length} issues={watch}
                ignore={ignore} unignore={unignore} onOpen={open} />
            )}
          </>
        )}
        <Areas areas={data.areas} />
      </div>
      {opened && detailDialog(
        opened,
        () => setOpenedId(undefined),
        ignore,
        unignore,
      )}
      {ignoredView && shown.length === 0 && <p className="screen-status__empty">{s.noIgnored}</p>}
    </>
  );
}

/** The top-bar bell: a small question about what needs the owner now, answered by a short list. */
export function StatusBell({ loaded }: { loaded: Loaded<StatusData> }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const { path } = useLocation();
  useEffect(() => setOpen(false), [path]);
  useEffect(() => {
    if (!open) return;
    const away = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("pointerdown", away);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("pointerdown", away);
      window.removeEventListener("keydown", key);
    };
  }, [open]);

  const active = (loaded.data?.issues ?? []).filter((issue) => !issue.ignored);
  const attention = active.filter((issue) => issue.severity === "attention");
  const watch = active.filter((issue) => issue.severity === "watch");
  const count = attention.length;
  const label = count > 0 ? s.bellWithCount(count) : s.bell;
  return (
    <div className="screen-status-bell screen-top__status" ref={root}>
      <button
        type="button"
        className="oik-icon-button"
        aria-label={label}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={label}
        onClick={() => setOpen((value) => !value)}
      >
        <Icon name="bell" />
        {count > 0 && (
          <span className="screen-status-bell__badge" aria-hidden="true">{count > 99 ? "99+" : count}</span>
        )}
      </button>
      {open && (
        <div className="screen-status-panel" role="dialog" aria-label={s.title} onClickCapture={() => setOpen(false)}>
          <div className="screen-status-panel__head">
            <strong>{s.needsAttention}</strong>
            {count > 0 && <span>{s.panelCount(count)}</span>}
          </div>
          {attention.length > 0 ? (
            <ul className="screen-status-panel__list">
              {attention.slice(0, 2).map((issue) => (
                <li key={issue.id} className="screen-status-panel__item">
                  <span className="screen-status-panel__mark"><Status kind="bad"><span className="oik-visually-hidden">{s.needsAttention}</span></Status></span>
                  <div className="screen-status-panel__text">
                    <div className="screen-status-issue__eyebrow">{issue.eyebrow}</div>
                    <h3>{issue.title}</h3>
                    <p>{issue.detail}</p>
                    <Link to={issue.to} className="oik-link">{issue.action}</Link>
                  </div>
                </li>
              ))}
            </ul>
          ) : (
            <p className="screen-status-panel__none">{s.noneInPanel}</p>
          )}
          <div className="screen-status-panel__foot">
            <span>{watch.length > 0 ? s.alsoWatch(watch.length) : ""}</span>
            <Link to="/status" className="oik-link">{s.open}</Link>
          </div>
        </div>
      )}
    </div>
  );
}
