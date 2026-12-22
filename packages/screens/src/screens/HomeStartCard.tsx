// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Get Started on Home: the three things that make Oikome the owner's own
// after the first run, each ticking itself as it is done. An agent counts as
// connected once it has its key, as its command may be run later; asking
// counts once it has searched or read. The next step has the one primary
// button; once all three are done the card says so and goes when the owner
// closes it.

import { useEffect, useRef, useState } from "react";
import { Button, ErrorText, Icon, useToast } from "@oikome/ui";
import type { Assistant, SpaceSummary } from "@oikome/client";
import { writeClipboard } from "../clipboard";
import { useAction, useClient, useLoad } from "../data";
import { AddFiles } from "../import";
import { navigate } from "../router";
import { strings } from "../strings";

const s = strings.home.start;
/** What an agent asks for when it reads what a collection holds. */
const ASKED = new Set(["assistant_search", "assistant_read"]);

/** The collection the question names: the owner's own the agent may read. */
function asked(mine: SpaceSummary[], agents: Assistant[]): string | undefined {
  const readable = new Set(agents.flatMap((agent) => agent.collections));
  const newest = [...mine].sort((a, b) => (b.changedAtMs ?? 0) - (a.changedAtMs ?? 0));
  return (
    newest.find((space) => !space.example && readable.has(space.name)) ??
    newest.find((space) => readable.has(space.name))
  )?.name;
}

export function HomeStartCard({
  mine,
  onAdded,
  onClose,
}: {
  /** The owner's collections, not those shared with them; undefined while they load. */
  mine: SpaceSummary[] | undefined;
  onAdded: () => void;
  onClose: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const copy = useAction();
  const [adding, setAdding] = useState(false);
  const [again, setAgain] = useState(0);
  const section = useRef<HTMLElement>(null);
  // A step's button goes once it is done; focus then moves to the next one.
  const refocus = useRef(false);
  const agents = useLoad(async () => {
    const all = await client.listAssistants();
    const connected = all.filter((agent) => agent.endedAtMs == null);
    // A new key makes an agent wait again; what it asked before still counts.
    const lines = await Promise.all(connected.map((agent) => client.listAccess({ did: agent.did, limit: 500 })));
    return {
      connected,
      asked: lines.some((each) => each.some((line) => ASKED.has(line.method) && line.outcome === "allowed")),
    };
  }, [again]);

  const ready = mine !== undefined && agents.data !== undefined;
  const done = [
    (mine ?? []).some((space) => !space.example),
    (agents.data?.connected.length ?? 0) > 0,
    agents.data?.asked ?? false,
  ];
  const count = done.filter(Boolean).length;
  const finished = count === done.length;
  const next = done.indexOf(false);

  useEffect(() => {
    if (!refocus.current || !ready) return;
    const lost = document.activeElement === null || document.activeElement === document.body;
    if (lost) section.current?.querySelector<HTMLButtonElement>(".oik-button--primary")?.focus({ preventScroll: true });
    refocus.current = false;
  }, [next, ready]);

  // The agent is used in another app: coming back here reads it again.
  useEffect(() => {
    if (finished) return;
    const back = () => {
      if (document.visibilityState === "visible") setAgain((n) => n + 1);
    };
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  }, [finished]);

  const named = asked(mine ?? [], agents.data?.connected ?? []);
  const question = named ? s.question(named) : s.questionAny;
  const copyQuestion = async () => {
    const copied = await copy.run(() => writeClipboard(question).then(() => true));
    if (copied) toast(s.copied);
  };
  useEffect(() => {
    if (copy.error) toast(copy.error);
  }, [copy.error, toast]);

  const steps = [
    {
      title: s.folderTitle,
      why: s.folderWhy,
      action: strings.collections.addFiles,
      run: () => {
        refocus.current = true;
        setAdding(true);
      },
    },
    {
      title: s.agentTitle,
      why: s.agentWhy,
      action: strings.assistants.connect,
      run: () => navigate("/agents/mcp?connect=1"),
    },
    {
      title: s.askTitle,
      why: s.askWhy(question),
      action: s.copyQuestion,
      run: () => {
        refocus.current = true;
        void copyQuestion();
      },
      waits: !done[1],
    },
  ];

  return (
    <section ref={section} className="oik-card screen-panel screen-start" aria-label={s.card}>
      <header className="screen-panel__head">
        <h2 className="oik-label">{ready ? s.progress(count, done.length) : s.card}</h2>
        {ready && (
          <span
            className="screen-start__bar"
            role="progressbar"
            aria-label={s.card}
            aria-valuemin={0}
            aria-valuemax={done.length}
            aria-valuenow={count}
            aria-valuetext={s.progress(count, done.length)}
          >
            <span style={{ width: `${(count / done.length) * 100}%` }} />
          </span>
        )}
        <Button variant={finished ? "primary" : "secondary"} onClick={onClose}>
          {finished ? strings.common.done : s.dismiss}
        </Button>
      </header>
      {!ready ? (
        agents.error ? (
          <div className="screen-panel__empty">
            <ErrorText>{agents.error}</ErrorText>
          </div>
        ) : (
          <div className="screen-panel__skeleton oik-skel" aria-hidden="true" />
        )
      ) : finished ? (
        <p className="screen-start__done">
          <strong>{s.doneTitle}</strong> {s.doneBody}
        </p>
      ) : (
        <ol className="screen-start__steps">
          {steps.map((step, i) => (
            <li
              key={step.title}
              className={`screen-start__step${done[i] ? " is-done" : ""}${i === next ? " is-next" : ""}`}
            >
              <span className="screen-start__mark" aria-hidden="true">
                {done[i] && <Icon name="check" />}
              </span>
              <span className="screen-start__text">
                <span className="screen-start__title">
                  {step.title}
                  {done[i] && <span className="oik-visually-hidden"> ({s.stepDone})</span>}
                </span>
                <span className="screen-start__why">{step.why}</span>
              </span>
              {!done[i] && (
                <Button
                  variant={i === next ? "primary" : "secondary"}
                  disabled={step.waits || (i === 2 && copy.busy)}
                  onClick={step.run}
                >
                  {step.action}
                </Button>
              )}
            </li>
          ))}
        </ol>
      )}
      {adding && (
        <AddFiles
          onClose={() => setAdding(false)}
          onAdded={() => {
            setAdding(false);
            onAdded();
          }}
        />
      )}
    </section>
  );
}
