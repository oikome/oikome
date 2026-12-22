// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Agents › Skills: the owner's skills (folders with SKILL.md in
// Oikome/Skills), each turned on or off for their agents and shown to the
// contacts the owner chooses; and the skills contacts show the owner, to
// get a copy of. Oikome never runs a skill's scripts.

import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import {
  Avatar,
  Banner,
  Button,
  ChoiceList,
  ConfirmDialog,
  Dialog,
  ErrorText,
  Group,
  GroupPanel,
  Icon,
  Menu,
  Row,
  Segmented,
  Status,
  Switch,
  Tag,
  TextField,
  TextArea,
  Tile,
  useToast,
} from "@oikome/ui";
import type {
  ContactSkill,
  ContactSkillGroup,
  OwnSkill,
  OwnSkillDetail,
  SkillAudience,
  SkillFileEntry,
  SkillPreview,
  SkillSourcePreview,
} from "@oikome/client";
import { asSentence, useAction, useClient, useLoad } from "../data";
import { bytes, calendarDate, homeRelative } from "../format";
import { ScreenHeader } from "../parts";
import { Link, navigate } from "../router";
import { FolderBrowser } from "../storage";
import { strings } from "../strings";

const SourceView = lazy(() => import("../SourceView"));
const MarkdownView = lazy(() => import("../MarkdownView"));

const s = strings.skills;
export const SKILLS_PATH = "/agents/skills";

export function skillPath(name: string): string {
  return `${SKILLS_PATH}/${encodeURIComponent(name)}`;
}

/** The host of a download address, as it is shown. */
function domainOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/** A skill's SKILL.md without its front matter, which the page shows as facts. */
function bodyOf(text: string): string {
  const match = /^\uFEFF?---\r?\n[\s\S]*?\r?\n---\r?\n?/.exec(text);
  return match ? text.slice(match[0].length) : text;
}

/** Who can see a skill, in a few words. */
function audienceLabel(audience: SkillAudience, names: { contact: (did: string) => string; group: (id: string) => string }): string {
  if (audience.kind === "only_you") return s.onlyYou;
  if (audience.kind === "all_contacts") return s.allContacts;
  return [...audience.groups.map(names.group), ...audience.contacts.map(names.contact)].join(", ");
}

/** Contacts' and groups' names by DID and id, for what a skill is shared with. */
function useNames() {
  const client = useClient();
  const contacts = useLoad(() => client.listContacts(), []);
  const groups = useLoad(() => client.listGroups(), []);
  return useMemo(
    () => ({
      contacts: contacts.data ?? [],
      groups: groups.data ?? [],
      contact: (did: string) => contacts.data?.find((c) => c.did === did)?.name ?? did,
      group: (id: string) => groups.data?.find((g) => g.id === id)?.name ?? id,
    }),
    [contacts.data, groups.data],
  );
}

/** Opens the skill's ZIP: a one-time link the node gives, followed as a download. */
async function downloadZip(client: ReturnType<typeof useClient>, name: string) {
  const ticket = await client.skillDownloadLink({ name });
  const a = document.createElement("a");
  a.href = client.skillZipUrl(ticket);
  a.download = `${name}.zip`;
  document.body.append(a);
  a.click();
  a.remove();
}

export function Skills({ tab, startAdding = false }: { tab: "yours" | "contacts"; startAdding?: boolean }) {
  const client = useClient();
  const toast = useToast();
  const [adding, setAdding] = useState(startAdding);
  const reveal = useAction();
  const host = useLoad(() => client.nodeInfo(), []);
  return (
    <>
      <ScreenHeader title={s.title} lede={s.lede}>
        <Button icon="folder" disabled={reveal.busy} onClick={() => void reveal.run(() => client.showSkillsFolder({}))}>
          {strings.collections.showInFinder(host.data?.platform ?? "")}
        </Button>
        <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>
          {s.add}
        </Button>
      </ScreenHeader>
      {reveal.error && <ErrorText>{reveal.error}</ErrorText>}
      <div className="screen-plugins-bar">
        <Segmented
          label={s.tabs}
          value={tab}
          onChange={(value) => navigate(value === "contacts" ? `${SKILLS_PATH}?tab=contacts` : SKILLS_PATH)}
          options={[
            { value: "yours", label: s.tabYours },
            { value: "contacts", label: s.tabContacts },
          ]}
        />
      </div>
      {tab === "yours" ? <Yours /> : <FromContacts />}
      {adding && (
        <AddSkillDialog
          onClose={() => {
            setAdding(false);
            if (startAdding) navigate(SKILLS_PATH, { replace: true });
          }}
          onAdded={(skill) => {
            setAdding(false);
            toast(s.added(skill.name));
            navigate(skillPath(skill.name));
          }}
        />
      )}
    </>
  );
}

/** The owner's own skills, and those got from contacts. */
function Yours() {
  const client = useClient();
  const skills = useLoad(() => client.listOwnSkills(), []);
  const names = useNames();
  const toggle = useAction();
  const list = skills.data ?? [];
  const setEnabled = async (skill: OwnSkill, enabled: boolean) => {
    const done = await toggle.run(() => client.setSkillEnabled({ name: skill.name, enabled }), asSentence);
    if (done) skills.reload();
  };
  return (
    <>
      {(skills.error ?? toggle.error) && <ErrorText>{skills.error ?? toggle.error}</ErrorText>}
      <Group
        title={s.yours}
        action={skills.data ? <span className="screen-group-count">{list.length}</span> : undefined}
        footnote={list.length > 0 ? s.footnote : s.footnoteEmpty}
      >
        {skills.data && list.length === 0 && <Row title={s.none} muted />}
        {list.map((skill) => (
          <Row
            key={skill.name}
            leading={<Tile icon="ai" tone={skill.problem ? "stone" : "lavender"} />}
            title={
              <Link to={skillPath(skill.name)} className="oik-link screen-skill-name">
                <span translate="no">{skill.name}</span>
              </Link>
            }
            meta={
              skill.problem ? (
                <span className="screen-skill-problem">{s.problemNote(s.problem(skill.problem))}</span>
              ) : (
                <span>
                  {[
                    skill.description,
                    s.files(skill.files),
                    skill.origin ? s.fromContact(skill.origin.from.name) : s.changed(calendarDate(skill.changedAtMs)),
                  ].join(" · ")}
                  <span className="screen-skill-audience screen-skill-audience--meta">
                    <Icon name="person-plus" />
                    <span>{audienceLabel(skill.audience, names)}</span>
                  </span>
                </span>
              )
            }
            trailing={
              <span className="screen-skill-trailing">
                <span className="screen-skill-audience">
                  <Icon name="person-plus" />
                  <span>{audienceLabel(skill.audience, names)}</span>
                </span>
                <Switch
                  label={s.agentsUse(skill.name)}
                  checked={skill.enabled && !skill.problem}
                  disabled={toggle.busy || skill.problem != null}
                  onChange={(next) => void setEnabled(skill, next)}
                />
              </span>
            }
          />
        ))}
      </Group>
    </>
  );
}

/** Skills contacts show the owner: what was said last, then asked again. */
function FromContacts() {
  const client = useClient();
  const [refresh, setRefresh] = useState(false);
  const listed = useLoad(() => client.contactSkills({ refresh }), [refresh]);
  const [getting, setGetting] = useState<{ group: ContactSkillGroup; skill: ContactSkill }>();
  const toggle = useAction();
  useEffect(() => {
    // What contacts said last shows at once; then each is asked.
    if (!listed.loading && !refresh) setRefresh(true);
  }, [listed.loading, refresh]);
  const contacts = listed.data?.contacts ?? [];
  const setEnabled = async (name: string, enabled: boolean) => {
    const done = await toggle.run(() => client.setSkillEnabled({ name, enabled }), asSentence);
    if (done) listed.reload();
  };
  return (
    <>
      {(listed.error ?? toggle.error) && <ErrorText>{listed.error ?? toggle.error}</ErrorText>}
      {refresh && listed.loading && <p className="screen-help">{s.asking}</p>}
      {listed.data && contacts.length === 0 && !listed.loading && (
        <Group footnote={s.contactsFootnote}>
          <Row title={s.contactsNone} muted />
        </Group>
      )}
      {contacts.map((group) => (
        <Group
          key={group.did}
          title={group.name}
          action={
            group.online == null ? undefined : (
              <Status kind={group.online ? "ok" : "idle"}>{group.online ? s.online : s.offline}</Status>
            )
          }
        >
          {group.skills.map((skill) => (
            <Row
              key={skill.name}
              leading={<Avatar name={group.name} small />}
              title={<span translate="no">{skill.name}</span>}
              meta={
                <span>
                  {[
                    skill.description,
                    s.files(skill.files),
                    skill.downloadUrl ? s.fromAddress(domainOf(skill.downloadUrl)) : s.fromComputer(group.name),
                    skill.gotAtMs != null ? s.gotDate(calendarDate(skill.gotAtMs)) : undefined,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              }
              trailing={
                <span className="screen-skill-trailing">
                  {skill.state === "available" &&
                    (skill.taken ? (
                      <span className="screen-skill-note">{s.nameTaken}</span>
                    ) : (
                      <Button variant="quiet" onClick={() => setGetting({ group, skill })}>
                        {s.get}
                      </Button>
                    ))}
                  {skill.state === "unavailable" && <span className="screen-skill-note">{s.computerOff(group.name)}</span>}
                  {skill.state === "update" && (
                    <>
                      <Tag>{s.newVersion}</Tag>
                      <Button variant="quiet" onClick={() => setGetting({ group, skill })}>
                        {s.update}
                      </Button>
                    </>
                  )}
                  {skill.state === "got" && <span className="screen-skill-note">{s.got}</span>}
                  {(skill.state === "got" || skill.state === "update") && skill.enabled != null && (
                    <Switch
                      label={s.agentsUse(skill.name)}
                      checked={skill.enabled}
                      disabled={toggle.busy}
                      onChange={(next) => void setEnabled(skill.name, next)}
                    />
                  )}
                </span>
              }
            />
          ))}
        </Group>
      ))}
      {contacts.length > 0 && <p className="screen-help">{s.contactsFootnote}</p>}
      {getting && (
        <GetDialog
          contact={getting.group}
          skill={getting.skill}
          onClose={() => setGetting(undefined)}
          onGot={() => {
            setGetting(undefined);
            listed.reload();
          }}
        />
      )}
    </>
  );
}

/** Getting or updating a contact's skill: downloaded and checked first. */
function GetDialog({
  contact,
  skill,
  onClose,
  onGot,
}: {
  contact: ContactSkillGroup;
  skill: ContactSkill;
  onClose: () => void;
  onGot: () => void;
}) {
  const client = useClient();
  const toast = useToast();
  const preview = useLoad(() => client.previewContactSkill({ did: contact.did, name: skill.name }), [], asSentence);
  const get = useAction();
  const p: SkillPreview | undefined = preview.data;
  const differs = p?.check === "differs";
  const keep = async () => {
    const got = await get.run(
      () => client.getContactSkill({ did: contact.did, name: skill.name, anyway: differs }),
      asSentence,
    );
    if (got) {
      toast(s.added(got.name));
      onGot();
    }
  };
  const updating = skill.state === "update";
  return (
    <Dialog
      title={updating ? s.updateTitle(skill.name) : s.getTitle(skill.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        differs ? (
          <>
            <Button disabled={get.busy} onClick={() => void keep()}>
              {s.getAnyway}
            </Button>
            <Button variant="primary" autoFocus onClick={onClose}>
              {strings.common.cancel}
            </Button>
          </>
        ) : (
          <>
            <Button onClick={onClose}>{strings.common.cancel}</Button>
            <Button variant="primary" disabled={!p || get.busy} onClick={() => void keep()}>
              {updating ? s.update : s.getSkill}
            </Button>
          </>
        )
      }
    >
      {preview.loading && <p className="screen-help">{s.checking}</p>}
      {preview.error && <ErrorText>{preview.error}</ErrorText>}
      {p && (
        <>
          {differs && (
            <Banner
              title={s.mismatchTitle(contact.name)}
              body={s.mismatchBody(domainOf(p.downloadUrl ?? ""), contact.name)}
            />
          )}
          <dl className="screen-skill-facts">
            <div>
              <dt className="oik-label">{s.from}</dt>
              <dd>
                <Avatar name={contact.name} small /> {contact.name}
              </dd>
            </div>
            <div>
              <dt className="oik-label">{s.downloadedFrom}</dt>
              <dd translate="no">{p.via === "address" ? p.downloadUrl : s.fromComputer(contact.name)}</dd>
            </div>
            <div>
              <dt className="oik-label">{s.check}</dt>
              <dd>
                <Status kind={differs ? "bad" : "ok"}>{differs ? s.differs : s.matchesShared(contact.name)}</Status>
              </dd>
            </div>
          </dl>
          <FileList files={p.files} scriptLabel={s.scriptTag} />
          <p className="screen-help">{differs ? s.trustNote : s.getNote(contact.name)}</p>
        </>
      )}
      {get.error && <ErrorText>{get.error}</ErrorText>}
    </Dialog>
  );
}

function FileList({ files, scriptLabel }: { files: SkillFileEntry[]; scriptLabel: string }) {
  return (
    <Group title={s.filesTitle} action={<span className="screen-group-count">{s.filesSummary(s.files(files.length), bytes(files.reduce((n, f) => n + f.size, 0)))}</span>}>
      {files.map((file) => (
        <Row
          key={file.path}
          title={<span className="oik-mono" translate="no">{file.path}</span>}
          meta={bytes(file.size)}
          trailing={file.script ? <Tag>{scriptLabel}</Tag> : undefined}
        />
      ))}
    </Group>
  );
}

/** New Skill (SKILL.md written from a name and a description) or Upload. */
function AddSkillDialog({ onClose, onAdded }: { onClose: () => void; onAdded: (skill: OwnSkill) => void }) {
  const client = useClient();
  const [how, setHow] = useState<"new" | "upload">("new");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [url, setUrl] = useState("");
  const [path, setPath] = useState<string>();
  const [browsing, setBrowsing] = useState(false);
  const [seen, setSeen] = useState<SkillSourcePreview>();
  const add = useAction();
  const inspect = useAction();
  const choose = async (chosen: string) => {
    setBrowsing(false);
    setPath(chosen);
    setSeen(undefined);
    const found = await inspect.run(() => client.inspectSkillSource({ path: chosen, downloadUrl: undefined }), asSentence);
    if (found) setSeen(found);
  };
  const downloadUrl = url.trim() || undefined;
  const submit = async () => {
    const added =
      how === "new"
        ? await add.run(() => client.createSkill({ name: name.trim(), description: description.trim(), downloadUrl }), asSentence)
        : path
          ? await add.run(() => client.addSkillFrom({ path, downloadUrl }), asSentence)
          : undefined;
    if (added) onAdded(added);
  };
  const ready =
    how === "new" ? name.trim() !== "" && description.trim() !== "" : seen !== undefined && !seen.problem && !seen.taken;
  return (
    <>
      <Dialog
        title={s.addTitle}
        closeLabel={strings.common.close}
        onClose={onClose}
        footer={
          <>
            <Button onClick={onClose}>{strings.common.cancel}</Button>
            <Button variant="primary" disabled={!ready || add.busy} onClick={() => void submit()}>
              {how === "new" ? s.create : s.addIt}
            </Button>
          </>
        }
      >
        <ChoiceList
          label={s.how}
          name="skill-how"
          value={how}
          onChange={(value) => setHow(value === "upload" ? "upload" : "new")}
          choices={[
            { value: "new", title: s.newSkill, meta: s.newSkillMeta },
            { value: "upload", title: s.upload, meta: s.uploadMeta },
          ]}
        />
        {how === "new" ? (
          <>
            <TextField label={s.name} name="skill-name" hint={s.nameHint} value={name} onChange={setName} mono />
            <TextArea label={s.description} name="skill-description" hint={s.descriptionHint} value={description} onChange={setDescription} />
          </>
        ) : (
          <div className="oik-field">
            <span className="oik-field__label">{s.source}</span>
            <span className="screen-skill-source">
              <span className="screen-path" translate="no">{path ? homeRelative(path) : "—"}</span>
              <Button onClick={() => setBrowsing(true)}>{s.choose}</Button>
            </span>
            {inspect.busy && <span className="oik-field__hint">{s.checking}</span>}
            {inspect.error && <ErrorText>{inspect.error}</ErrorText>}
            {seen &&
              (seen.problem ? (
                <ErrorText>{s.problem(seen.problem)}</ErrorText>
              ) : seen.taken ? (
                <ErrorText>{s.taken(seen.name ?? "")}</ErrorText>
              ) : (
                <span className="oik-field__hint">
                  <Status kind="ok">{s.found(seen.name ?? "", s.files(seen.files), bytes(seen.bytes))}</Status>
                </span>
              ))}
          </div>
        )}
        <TextField
          label={s.downloadAddress}
          name="skill-download"
          type="url"
          placeholder="https://"
          hint={s.downloadHint}
          value={url}
          onChange={setUrl}
          mono
        />
        {add.error && <ErrorText>{add.error}</ErrorText>}
      </Dialog>
      {browsing && (
        <FolderBrowser
          title={s.chooseTitle}
          extensions={["zip"]}
          orFolder
          hint={() => s.chooseHint}
          onClose={() => setBrowsing(false)}
          onChoose={(chosen) => void choose(chosen)}
        />
      )}
    </>
  );
}

/** One of the owner's skills: its SKILL.md, its facts and its files. */
export function SkillDetail({ name }: { name: string }) {
  const client = useClient();
  const toast = useToast();
  const detail = useLoad(() => client.ownSkillDetail({ name }), [name], asSentence);
  const host = useLoad(() => client.nodeInfo(), []);
  const names = useNames();
  const act = useAction();
  const [editing, setEditing] = useState(false);
  const [sharing, setSharing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const remove = useAction();
  const d: OwnSkillDetail | undefined = detail.data;
  const skill = d?.skill;
  const run = async <T,>(action: () => Promise<T>) => {
    const done = await act.run(action, asSentence);
    if (done !== undefined) detail.reload();
    return done;
  };
  if (detail.error && !d) return <ErrorText>{detail.error}</ErrorText>;
  if (!d || !skill) return null;
  const mine = skill.origin == null;
  const check = skill.downloadCheck;
  return (
    <>
      <ScreenHeader title={<span translate="no">{skill.name}</span>} lede={skill.description || undefined}>
        <Button icon="person-plus" onClick={() => setSharing(true)}>
          {s.share}
        </Button>
        {mine && (
          <Button disabled={d.skillMd == null} onClick={() => setEditing(true)}>
            {s.edit}
          </Button>
        )}
        <Menu
          label={s.more}
          items={[
            {
              label: strings.collections.showInFinder(host.data?.platform ?? ""),
              icon: "folder",
              onSelect: () => void act.run(() => client.showSkillsFolder({ name: skill.name })),
            },
            { label: s.download, icon: "download", onSelect: () => void act.run(() => downloadZip(client, skill.name)) },
            { label: s.delete, destructive: true, apart: true, onSelect: () => setDeleting(true) },
          ]}
        />
      </ScreenHeader>
      {act.error && <ErrorText>{act.error}</ErrorText>}
      {skill.problem && <ErrorText>{s.problemNote(s.problem(skill.problem))}</ErrorText>}
      <div className="screen-dash screen-dash--split">
        <Group
          title={s.skillMd}
          action={
            <span className="screen-group-count">
              {bytes(d.files.find((f) => f.path === "SKILL.md")?.size ?? 0)}
            </span>
          }
        >
          <GroupPanel>
            <div className="screen-skill-md">
              {d.skillMd != null ? (
                <Suspense fallback={null}>
                  <MarkdownView
                    text={bodyOf(d.skillMd)}
                    currentPath="SKILL.md"
                    imageSrc={() => ""}
                    onOpen={() => undefined}
                    onAnchor={() => undefined}
                    onUnavailable={() => undefined}
                  />
                </Suspense>
              ) : (
                <p className="screen-help">{s.noSkillMd}</p>
              )}
            </div>
          </GroupPanel>
        </Group>
        <div>
          <Group title={s.details} footnote={mine ? undefined : s.notYours}>
            <Row
              title={s.agentsCanUse}
              trailing={
                <Switch
                  label={s.agentsUse(skill.name)}
                  checked={skill.enabled && !skill.problem}
                  disabled={act.busy || skill.problem != null}
                  onChange={(enabled) => void run(() => client.setSkillEnabled({ name: skill.name, enabled }))}
                />
              }
            />
            <Row
              overline={s.sharedWith}
              title={audienceLabel(skill.audience, names)}
              trailing={
                <Button variant="quiet" onClick={() => setSharing(true)}>
                  {s.change}
                </Button>
              }
            />
            <Row
              title={skill.downloadUrl ? s.downloadFrom(domainOf(skill.downloadUrl)) : s.fromThisComputer}
              trailing={
                skill.downloadUrl ? (
                  <span className="screen-skill-trailing">
                    {check && (
                      <Status kind={check.state === "matches" ? "ok" : check.state === "differs" ? "bad" : "idle"}>
                        {check.state === "matches" ? s.matches : check.state === "differs" ? s.differs : s.checkFailed}
                      </Status>
                    )}
                    {mine && (
                      <Button
                        variant="quiet"
                        disabled={act.busy}
                        onClick={() => void run(() => client.checkSkillDownload({ name: skill.name }))}
                      >
                        {s.checkAgain}
                      </Button>
                    )}
                  </span>
                ) : undefined
              }
            />
            {skill.origin && (
              <>
                <Row overline={s.origin} title={skill.origin.from.name} meta={s.gotDate(calendarDate(skill.origin.gotAtMs))} />
                {skill.origin.author && skill.origin.author.did !== skill.origin.from.did && (
                  <Row overline={s.author} title={skill.origin.author.name} />
                )}
              </>
            )}
            <Row overline={s.gotBy} title={skill.gotBy > 0 ? s.gotByCount(skill.gotBy, skill.gotByOlder) : s.noneYet} />
            <Row overline={s.fetchedBy} title={skill.fetchedBy.length > 0 ? skill.fetchedBy.join(", ") : s.noneYet} />
            <Row overline={s.changedLabel} title={calendarDate(skill.changedAtMs)} />
            <Row overline={s.keptIn} title={<span className="oik-mono" translate="no">{homeRelative(d.folder)}</span>} />
          </Group>
        </div>
      </div>
      <FileList files={d.files} scriptLabel={s.script} />

      {editing && d.skillMd != null && (
        <EditDialog
          name={skill.name}
          text={d.skillMd}
          base={skill.sha256}
          onClose={() => setEditing(false)}
          onSaved={() => {
            setEditing(false);
            toast(s.saved);
            detail.reload();
          }}
        />
      )}
      {sharing && (
        <ShareDialog
          skill={skill}
          names={names}
          onClose={() => setSharing(false)}
          onSaved={() => {
            setSharing(false);
            toast(s.sharedToast(skill.name));
            detail.reload();
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={s.deleteTitle(skill.name)}
          body={s.deleteBody}
          confirmLabel={s.delete}
          cancelLabel={strings.common.cancel}
          busy={remove.busy}
          error={remove.error}
          onConfirm={async () => {
            const done = await remove.run(() => client.deleteSkill({ name: skill.name }), asSentence);
            if (done) {
              toast(s.deleted(skill.name));
              navigate(SKILLS_PATH, { replace: true });
            }
          }}
          onCancel={() => {
            setDeleting(false);
            remove.clear();
          }}
        />
      )}
    </>
  );
}

function EditDialog({
  name,
  text,
  base,
  onClose,
  onSaved,
}: {
  name: string;
  text: string;
  base: string;
  onClose: () => void;
  onSaved: () => void;
}) {
  const client = useClient();
  const [draft, setDraft] = useState(text);
  const save = useAction();
  return (
    <Dialog
      title={s.editTitle(name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      placement="top"
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={save.busy || draft === text}
            onClick={async () => {
              const saved = await save.run(() => client.saveSkillMd({ name, text: draft, base }), asSentence);
              if (saved) onSaved();
            }}
          >
            {s.save}
          </Button>
        </>
      }
    >
      <div className="screen-skill-editor">
        <Suspense fallback={null}>
          <SourceView text={draft} name="SKILL.md" onChange={setDraft} />
        </Suspense>
      </div>
      {save.error && <ErrorText>{save.error}</ErrorText>}
    </Dialog>
  );
}

function ShareDialog({
  skill,
  names,
  onClose,
  onSaved,
}: {
  skill: OwnSkill;
  names: ReturnType<typeof useNames>;
  onClose: () => void;
  onSaved: () => void;
}) {
  const client = useClient();
  const [kind, setKind] = useState<SkillAudience["kind"]>(skill.audience.kind);
  const [contacts, setContacts] = useState<string[]>(skill.audience.kind === "chosen" ? skill.audience.contacts : []);
  const [groups, setGroups] = useState<string[]>(skill.audience.kind === "chosen" ? skill.audience.groups : []);
  const save = useAction();
  const audience: SkillAudience =
    kind === "chosen" ? { kind: "chosen", contacts, groups } : kind === "all_contacts" ? { kind: "all_contacts" } : { kind: "only_you" };
  const addable = [
    ...names.groups
      .filter((g) => !groups.includes(g.id))
      .map((g) => ({
        label: `${g.name} · ${s.groupOf(g.members.length)}`,
        section: strings.sharing.groupsLabel,
        onSelect: () => setGroups((current) => [...current, g.id]),
      })),
    ...names.contacts
      .filter((c) => !contacts.includes(c.did))
      .map((c) => ({
        label: c.name,
        section: strings.sharing.contacts,
        onSelect: () => setContacts((current) => [...current, c.did]),
      })),
  ];
  const chosenEmpty = kind === "chosen" && contacts.length === 0 && groups.length === 0;
  return (
    <Dialog
      title={s.shareTitle(skill.name)}
      closeLabel={strings.common.close}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{strings.common.cancel}</Button>
          <Button
            variant="primary"
            disabled={save.busy || chosenEmpty}
            onClick={async () => {
              const saved = await save.run(() => client.shareSkill({ name: skill.name, audience }), asSentence);
              if (saved) onSaved();
            }}
          >
            {s.save}
          </Button>
        </>
      }
    >
      <ChoiceList
        label={s.whoCanSee}
        name="skill-audience"
        value={kind}
        onChange={(value) => setKind(value as SkillAudience["kind"])}
        choices={[
          { value: "only_you", title: s.onlyYou, meta: s.onlyYouMeta },
          {
            value: "chosen",
            title: s.chosen,
            meta: s.chosenMeta,
            more: (
              <div className="screen-skill-chips">
                {groups.map((id) => {
                  const group = names.groups.find((g) => g.id === id);
                  return (
                    <span key={id} className="screen-skill-chip">
                      {names.group(id)}
                      {group ? ` · ${s.groupOf(group.members.length)}` : ""}
                      <button type="button" aria-label={s.removeChip(names.group(id))} onClick={() => setGroups((current) => current.filter((g) => g !== id))}>
                        <Icon name="close" />
                      </button>
                    </span>
                  );
                })}
                {contacts.map((did) => (
                  <span key={did} className="screen-skill-chip">
                    {names.contact(did)}
                    <button type="button" aria-label={s.removeChip(names.contact(did))} onClick={() => setContacts((current) => current.filter((c) => c !== did))}>
                      <Icon name="close" />
                    </button>
                  </span>
                ))}
                {addable.length > 0 ? (
                  <Menu label={s.addPeople} trigger={{ icon: "plus", text: s.addPeople }} search={s.addPeople} items={addable} />
                ) : (
                  names.contacts.length === 0 && <span className="screen-help">{s.noContacts}</span>
                )}
              </div>
            ),
          },
          { value: "all_contacts", title: s.allContacts, meta: s.allContactsMeta },
        ]}
      />
      <p className="screen-help">{s.shareNote}</p>
      {save.error && <ErrorText>{save.error}</ErrorText>}
    </Dialog>
  );
}
