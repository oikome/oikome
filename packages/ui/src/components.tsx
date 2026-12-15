// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// Components of the Oikome apps (styles in ui.css).

import { createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { ButtonHTMLAttributes, KeyboardEvent, MouseEvent, ReactNode } from "react";
import { Icon } from "./icons";
import type { IconName } from "./icons";

function cx(...names: (string | false | undefined)[]): string {
  return names.filter(Boolean).join(" ");
}

export type ButtonVariant = "primary" | "secondary" | "text" | "quiet" | "destructive";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** `primary` is the one crimson action of a view. */
  variant?: ButtonVariant;
  large?: boolean;
  icon?: IconName;
  /** Turns its icon while the work it started runs, such as a sync. */
  spinning?: boolean;
}

export function Button({
  variant = "secondary",
  large,
  icon,
  spinning,
  className,
  children,
  type = "button",
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cx(
        "oik-button",
        `oik-button--${variant}`,
        large && "oik-button--lg",
        spinning && "oik-is-spinning",
        className,
      )}
      aria-busy={spinning || undefined}
      {...rest}
    >
      {icon && <Icon name={icon} />}
      {children}
    </button>
  );
}

export function IconButton({
  icon,
  label,
  filled,
  spinning,
  className,
  ...rest
}: {
  icon: IconName;
  label: string;
  filled?: boolean;
  /** Turns its glyph while the work it started runs, such as a sync. */
  spinning?: boolean;
} & ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      className={cx("oik-icon-button", filled && "oik-icon-button--filled", spinning && "oik-is-spinning", className)}
      aria-busy={spinning || undefined}
      aria-label={label}
      title={label}
      {...rest}
    >
      <Icon name={icon} />
    </button>
  );
}

export function Card({ children, className }: { children: ReactNode; className?: string }) {
  return <section className={cx("oik-card", className)}>{children}</section>;
}

export function InsetWell({ children }: { children: ReactNode }) {
  return <div className="oik-inset-well">{children}</div>;
}

/**
 * A grouped inset list: a title, rows on a surface, a footnote. `list` is
 * for choosing one item (padded, rounded rows, no rules between them).
 */
export function Group({
  title,
  action,
  footnote,
  variant,
  children,
}: {
  title?: string;
  /** Beside the title in the card's head, such as an Add button. */
  action?: ReactNode;
  footnote?: ReactNode;
  variant?: "list";
  children: ReactNode;
}) {
  // Named by its title, so a screen reader lists it among the page's parts.
  const titleId = useId();
  return (
    <section
      className={cx("oik-group", variant && `oik-group--${variant}`)}
      aria-labelledby={title ? titleId : undefined}
    >
      {(title || action) && (
        <header className="oik-group__head">
          {title && (
            <h2 id={titleId} className="oik-group__title">
              {title}
            </h2>
          )}
          {action}
        </header>
      )}
      <ul className="oik-group__body">{children}</ul>
      {footnote && <p className="oik-group__footnote">{footnote}</p>}
    </section>
  );
}

export type StatusKind = "ok" | "run" | "idle" | "off" | "bad";

/**
 * A state in a word and a glyph: a filled dot (fine), a turning half ring
 * (working), an empty ring (waiting), a dashed ring (ended), crimson
 * (needs the owner). Bold draws them as colored pills.
 */
export function Status({ kind, children }: { kind: StatusKind; children: ReactNode }) {
  return (
    <span className={`oik-status oik-status--${kind}`}>
      <i aria-hidden="true" />
      {children}
    </span>
  );
}

/** A few options side by side, one of them on. */
export function Segmented({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  /** With an icon, the option shows only the icon; its label is what it is called. */
  options: { value: string; label: string; icon?: IconName }[];
}) {
  return (
    <span className="oik-seg" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          aria-label={option.icon ? option.label : undefined}
          title={option.icon ? option.label : undefined}
          className={cx("oik-seg__option", option.icon && "oik-seg__option--icon")}
          onClick={() => onChange(option.value)}
        >
          {option.icon ? <Icon name={option.icon} /> : option.label}
        </button>
      ))}
    </span>
  );
}

/**
 * An on/off switch for something that takes effect at once (lending this
 * computer); its knob slides as it changes.
 */
export function Switch({
  label,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      disabled={disabled}
      className={cx("oik-switch", checked && "oik-switch--on")}
      onClick={() => onChange(!checked)}
    />
  );
}

/** A short tag beside a name: "Example", "Default". */
export function Tag({ children }: { children: ReactNode }) {
  return <span className="oik-tag">{children}</span>;
}

/** Free content inside a group: a form, a key, a value to copy. */
export function GroupPanel({ children }: { children: ReactNode }) {
  return (
    <li className="oik-group__item">
      <div className="oik-group__panel">{children}</div>
    </li>
  );
}

export interface RowProps {
  leading?: ReactNode;
  /** A small label above the title: "Name" over the name. */
  overline?: ReactNode;
  title: ReactNode;
  meta?: ReactNode;
  trailing?: ReactNode;
  /** Makes the whole row a button, or with `href` a link that `onClick` follows. */
  onClick?: () => void;
  /** Makes the whole row a link to another page. */
  href?: string;
  selected?: boolean;
  chevron?: boolean;
  add?: boolean;
  /** A message in place of items ("Nothing shared yet"), or an item that ended. */
  muted?: boolean;
  /** Top-aligns the leading tile, for rows with a long description. */
  alignStart?: boolean;
  label?: string;
}

export function Row({
  leading,
  overline,
  title,
  meta,
  trailing,
  onClick,
  href,
  selected,
  chevron,
  add,
  muted,
  alignStart,
  label,
}: RowProps) {
  const body = (
    <>
      {leading}
      <span className="oik-row__text">
        {overline && <span className="oik-row__overline">{overline}</span>}
        <span className={cx("oik-row__title", muted && "oik-row__title--muted")}>{title}</span>
        {meta && <span className="oik-row__meta">{meta}</span>}
      </span>
      {(trailing || chevron) && (
        <span className="oik-row__trailing">
          {trailing}
          {chevron && (
            <span className="oik-row__chevron">
              <Icon name="chevron" />
            </span>
          )}
        </span>
      )}
    </>
  );
  const className = cx(
    "oik-row",
    !leading && "oik-row--plain",
    add && "oik-row--add",
    selected && "oik-row--selected",
    alignStart && "oik-row--start",
  );
  if (href) {
    // A plain click goes through `onClick` (the app's router); modified
    // clicks open the page in a new tab as links do.
    const follow = (e: MouseEvent<HTMLAnchorElement>) => {
      if (!onClick || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
      e.preventDefault();
      onClick();
    };
    return (
      <li className="oik-group__item">
        <a
          href={href}
          className={cx(className, "oik-row--button", "oik-row--link")}
          onClick={follow}
          aria-current={selected ? "page" : undefined}
          aria-label={label}
        >
          {body}
        </a>
      </li>
    );
  }
  return (
    <li className="oik-group__item">
      {onClick ? (
        <button
          type="button"
          className={cx(className, "oik-row--button")}
          onClick={onClick}
          aria-current={selected ? "true" : undefined}
          aria-label={label}
        >
          {body}
        </button>
      ) : (
        <div className={className}>{body}</div>
      )}
    </li>
  );
}

export type TileTone =
  | "honey"
  | "rose"
  | "sage"
  | "periwinkle"
  | "mist"
  | "oat"
  | "lavender"
  | "stone"
  | "apricot";

/**
 * Tones a collection can take. Stone means "ended", apricot belongs to the
 * recovery key, and orchid ("rose") sits too close to the crimson of a
 * selection, so none of them names a collection.
 */
const COLLECTION_TONES: TileTone[] = ["honey", "sage", "periwinkle", "oat", "lavender", "mist"];

function hash(name: string): number {
  let h = 0;
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return h;
}

/**
 * A tone for each collection, so neighbours never share one while there are
 * tones left: each name starts at its hash and moves to the next free tone.
 * Screens build it from the same list, so a collection keeps its color.
 */
export function collectionTones(names: string[]): (name: string) => TileTone {
  const tones = new Map<string, TileTone>();
  const used = new Set<TileTone>();
  for (const name of [...names].sort()) {
    let i = hash(name) % COLLECTION_TONES.length;
    for (let tries = 0; tries < COLLECTION_TONES.length && used.has(COLLECTION_TONES[i]!); tries++) {
      i = (i + 1) % COLLECTION_TONES.length;
    }
    const tone = COLLECTION_TONES[i]!;
    tones.set(name, tone);
    used.add(tone);
    if (used.size === COLLECTION_TONES.length) used.clear();
  }
  return (name) => tones.get(name) ?? COLLECTION_TONES[hash(name) % COLLECTION_TONES.length]!;
}

export function Tile({
  icon,
  tone,
  large,
  small,
}: {
  icon: IconName;
  tone: TileTone;
  large?: boolean;
  small?: boolean;
}) {
  return (
    <span
      className={cx("oik-tile", `oik-tile--${tone}`, large && "oik-tile--lg", small && "oik-tile--sm")}
      aria-hidden="true"
    >
      <Icon name={icon} />
    </span>
  );
}

/** A person's initial: "you" in the neutral disc, contacts in orchid or periwinkle. */
export function Avatar({ name, small, you }: { name: string; small?: boolean; you?: boolean }) {
  const tone = you ? "you" : hash(name) % 2 === 0 ? "orchid" : "periwinkle";
  return (
    <span className={cx("oik-avatar", `oik-avatar--${tone}`, small && "oik-avatar--sm")} aria-hidden="true">
      {(name.trim()[0] ?? "?").toUpperCase()}
    </span>
  );
}

/**
 * Who can see something, as a row of small avatars: you first, in the
 * neutral disc, then each contact. The product's signature detail, written
 * the same way wherever it appears.
 */
export function AvatarStack({ names, label, you }: { names: string[]; label: string; you: string }) {
  return (
    <span className="oik-avatar-stack" role="img" aria-label={label}>
      <Avatar name={you} you small />
      {names.slice(0, 3).map((name) => (
        <Avatar key={name} name={name} small />
      ))}
      {names.length > 3 && <span className="oik-avatar-stack__more">+{names.length - 3}</span>}
    </span>
  );
}

/** A row-shaped placeholder while a list loads: a tile and two lines. */
export function SkeletonRows({ count = 3 }: { count?: number }) {
  return (
    <>
      {Array.from({ length: count }, (_, i) => (
        <li key={i} className="oik-group__item" aria-hidden="true">
          <div className="oik-row oik-row--skeleton">
            <span className="oik-skel oik-skel--tile" />
            <span className="oik-row__text">
              <span className="oik-skel oik-skel--line" />
              <span className="oik-skel oik-skel--short" />
            </span>
          </div>
        </li>
      ))}
    </>
  );
}

/* ----- Toasts: one short line after an action, or news that arrived ----- */

/** News rather than a confirmation: its own icon, and a button that goes to it. */
export type ToastOptions = {
  icon?: IconName;
  action?: { label: string; onClick: () => void };
};

type Toast = { id: number; message: string } & ToastOptions;

const ToastContext = createContext<(message: string, options?: ToastOptions) => void>(() => {});

interface ToastShelf {
  toasts: Toast[];
  dismiss: (id: number) => void;
  /** The outlets in open modal dialogs, the newest last; the lines show in it. */
  outlets: string[];
  open: (outlet: string) => () => void;
}

const ToastShelfContext = createContext<ToastShelf | null>(null);

/** Says, briefly, that an action went through ("Removed notes."), or that
 * something arrived, with a button to it. It passes on its own and never
 * waits for an answer. */
export function useToast(): (message: string, options?: ToastOptions) => void {
  return useContext(ToastContext);
}

function ToastLines({ toasts, dismiss }: Pick<ToastShelf, "toasts" | "dismiss">) {
  return (
    <div className="oik-toasts" role="status" aria-live="polite">
      {toasts.map((t) => (
        <p key={t.id} className={`oik-toast${t.action ? " oik-toast--action" : ""}`}>
          <Icon name={t.icon ?? "check"} />
          {t.message}
          {t.action && (
            <button
              type="button"
              className="oik-toast__action"
              onClick={() => {
                dismiss(t.id);
                t.action!.onClick();
              }}
            >
              {t.action.label}
            </button>
          )}
        </p>
      ))}
    </div>
  );
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [outlets, setOutlets] = useState<string[]>([]);
  const next = useRef(0);
  const dismiss = useCallback((id: number) => setToasts((list) => list.filter((t) => t.id !== id)), []);
  const show = useCallback((message: string, options?: ToastOptions) => {
    const id = next.current++;
    setToasts((list) => [...list.slice(-2), { id, message, ...options }]);
    // One with a button stays long enough to reach it.
    window.setTimeout(() => dismiss(id), options?.action ? 6000 : 3200);
  }, [dismiss]);
  const open = useCallback((outlet: string) => {
    setOutlets((list) => [...list, outlet]);
    return () => setOutlets((list) => list.filter((x) => x !== outlet));
  }, []);
  return (
    <ToastContext.Provider value={show}>
      <ToastShelfContext.Provider value={{ toasts, dismiss, outlets, open }}>
        {children}
        {outlets.length === 0 && <ToastLines toasts={toasts} dismiss={dismiss} />}
      </ToastShelfContext.Provider>
    </ToastContext.Provider>
  );
}

/**
 * Where the lines show while a modal dialog is open: the page under it can
 * be neither seen nor reached, so a dialog puts this inside itself.
 */
export function ToastOutlet() {
  const shelf = useContext(ToastShelfContext);
  const id = useId();
  const open = shelf?.open;
  useLayoutEffect(() => open?.(id), [open, id]);
  if (!shelf || shelf.outlets[shelf.outlets.length - 1] !== id) return null;
  return <ToastLines toasts={shelf.toasts} dismiss={shelf.dismiss} />;
}

interface FieldProps {
  label: string;
  hint?: ReactNode;
  error?: string;
}

export function TextField({
  label,
  name,
  hint,
  error,
  value,
  onChange,
  placeholder,
  mono,
  autoFocus,
  selectOnFocus,
  readOnly,
  type = "text",
}: FieldProps & {
  /** The field's name; fields here are never credentials, so autofill is off. */
  name: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  mono?: boolean;
  autoFocus?: boolean;
  /** Select a suggested value on focus, so typing replaces it. */
  selectOnFocus?: boolean;
  /** Shows the value without letting it be changed here. */
  readOnly?: boolean;
  /** `password` hides what is typed (and lets password managers fill it). */
  type?: "text" | "password" | "url";
}) {
  const id = useId();
  return (
    <div className="oik-field">
      <label className="oik-field__label" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        name={name}
        type={type}
        autoComplete={type === "password" ? "current-password" : "off"}
        className={cx("oik-input", mono && "oik-input--mono")}
        value={value}
        readOnly={readOnly}
        placeholder={placeholder}
        autoFocus={autoFocus}
        onFocus={selectOnFocus ? (e) => e.currentTarget.select() : undefined}
        spellCheck={mono ? false : undefined}
        aria-invalid={error ? true : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
      {hint && <span className="oik-field__hint">{hint}</span>}
      {error && <ErrorText>{error}</ErrorText>}
    </div>
  );
}

export function TextArea({
  label,
  name = "text",
  hint,
  error,
  value,
  onChange,
  mono,
  autoFocus,
}: FieldProps & {
  name?: string;
  value: string;
  onChange: (value: string) => void;
  /** Codes and other text read by machines: monospace, no spellcheck. */
  mono?: boolean;
  autoFocus?: boolean;
}) {
  const id = useId();
  return (
    <div className="oik-field">
      <label className="oik-field__label" htmlFor={id}>
        {label}
      </label>
      <textarea
        id={id}
        name={name}
        autoComplete="off"
        className={cx("oik-textarea", mono && "oik-input--mono")}
        value={value}
        spellCheck={false}
        autoFocus={autoFocus}
        aria-invalid={error ? true : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
      {hint && <span className="oik-field__hint">{hint}</span>}
      {error && <ErrorText>{error}</ErrorText>}
    </div>
  );
}

export function Select({
  label,
  value,
  onChange,
  options,
  leading,
  inline,
  hideLabel,
}: FieldProps & {
  value: string;
  onChange: (value: string) => void;
  /** `group`: options of one group named together (an optgroup), as they come. */
  options: { value: string; label: string; disabled?: boolean; group?: string }[];
  /** A tile or avatar for the chosen option, shown inside the control. */
  leading?: ReactNode;
  /** The label beside the control, for a filter in a header. */
  inline?: boolean;
  /** The label for screen readers only, where the control says what it is (a globe beside a language). */
  hideLabel?: boolean;
}) {
  const id = useId();
  return (
    <div className={cx("oik-field", inline && "oik-field--inline")}>
      <label className={cx("oik-field__label", hideLabel && "oik-visually-hidden")} htmlFor={id}>
        {label}
      </label>
      <span className={cx("oik-select-wrap", leading !== undefined && "oik-select-wrap--leading")}>
        {leading !== undefined && <span className="oik-select-wrap__leading">{leading}</span>}
        <select id={id} className="oik-select" value={value} onChange={(e) => onChange(e.target.value)}>
          {options
            .reduce<{ group?: string; options: typeof options }[]>((runs, o) => {
              const last = runs[runs.length - 1];
              if (last && last.group === o.group) last.options.push(o);
              else runs.push({ group: o.group, options: [o] });
              return runs;
            }, [])
            .map((run, i) => {
              const each = run.options.map((o) => (
                <option key={o.value} value={o.value} disabled={o.disabled}>
                  {o.label}
                </option>
              ));
              return run.group === undefined ? each : <optgroup key={`${run.group}:${i}`} label={run.group}>{each}</optgroup>;
            })}
        </select>
        <span className="oik-select-wrap__chevron" aria-hidden="true">
          <Icon name="updown" />
        </span>
      </span>
    </div>
  );
}

export function Checkbox({
  label,
  checked,
  onChange,
  disabled,
  indeterminate = false,
}: {
  label: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  /** Some of what it stands for is chosen, not all (a dash); choosing it chooses all. */
  indeterminate?: boolean;
}) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (box.current) box.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <label className="oik-checkbox">
      <input
        ref={box}
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
      />
      <span>{label}</span>
    </label>
  );
}

export interface Choice {
  value: string;
  title: ReactNode;
  meta?: ReactNode;
  leading?: ReactNode;
  /** Beside the choice, such as a Change… button. */
  aside?: ReactNode;
  /** Shown under the choice while it is chosen: the fields it needs; for a
   * disabled choice, shown always: why it cannot be chosen. */
  more?: ReactNode;
  /** Shown, but not to be chosen here. */
  disabled?: boolean;
}

/** One of a few choices, as cards with a radio each; the chosen one in crimson. */
export function ChoiceList({
  label,
  name,
  value,
  onChange,
  choices,
}: {
  label: string;
  name: string;
  value: string;
  onChange: (value: string) => void;
  choices: Choice[];
}) {
  return (
    <fieldset className="oik-choices">
      <legend className="oik-field__label">{label}</legend>
      {choices.map((choice) => {
        const on = choice.value === value;
        return (
          <div key={choice.value} className={cx("oik-choice", on && "oik-choice--on", choice.disabled && "oik-choice--off")}>
            <label className="oik-choice__row">
              <input
                type="radio"
                name={name}
                value={choice.value}
                checked={on}
                disabled={choice.disabled}
                onChange={() => onChange(choice.value)}
              />
              {choice.leading && <span className="oik-tile oik-choice__tile">{choice.leading}</span>}
              <span className="oik-choice__text">
                <span className="oik-choice__title">{choice.title}</span>
                {choice.meta && <span className="oik-choice__meta">{choice.meta}</span>}
              </span>
            </label>
            {choice.aside && <span className="oik-choice__aside">{choice.aside}</span>}
            {(on || choice.disabled) && choice.more && <div className="oik-choice__more">{choice.more}</div>}
          </div>
        );
      })}
    </fieldset>
  );
}

/** A warning: amber, with a triangle. */
export function Banner({ title, body, action }: { title: string; body?: string; action?: ReactNode }) {
  return (
    <div className="oik-banner" role="status">
      <Icon name="warning" />
      <span className="oik-banner__text">
        <span className="oik-banner__title">{title}</span>
        {body && <span className="oik-banner__body">{body}</span>}
      </span>
      {action}
    </div>
  );
}

/** An error: text with an icon, saying what happened and what to do. */
export function ErrorText({ children }: { children: ReactNode }) {
  return (
    <p className="oik-error" role="alert">
      <Icon name="error" />
      <span>{children}</span>
    </p>
  );
}

export function EmptyState({
  title,
  body,
  action,
  icon,
}: {
  title: string;
  body?: ReactNode;
  action?: ReactNode;
  icon?: IconName;
}) {
  return (
    <div className="oik-empty">
      {icon && <Tile icon={icon} tone="stone" large />}
      <h3 className="oik-empty__title">{title}</h3>
      {body && <p className="oik-empty__body">{body}</p>}
      {action && <div className="oik-empty__actions">{action}</div>}
    </div>
  );
}

export function StepDots({ step, total, label }: { step: number; total: number; label: string }) {
  return (
    <p className="oik-steps">
      {Array.from({ length: total }, (_, i) => (
        <span
          key={i}
          className={cx("oik-steps__dot", i + 1 === step && "oik-steps__dot--current")}
          aria-hidden="true"
        />
      ))}
      <span className="oik-visually-hidden">{label}</span>
    </p>
  );
}

/** Copies a value; says so once it has. */
export function CopyButton({
  value,
  copyLabel,
  copiedLabel,
  iconOnly = false,
}: {
  value: string;
  copyLabel: string;
  copiedLabel: string;
  /** Just the icon, for a row whose overline already says what is copied. */
  iconOnly?: boolean;
}) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
    } catch {
      // The value stays on screen to copy by hand.
    }
  };
  if (copied) {
    return (
      <span className="oik-copy__done" role="status">
        <Icon name="check" />
        {iconOnly ? <span className="oik-visually-hidden">{copiedLabel}</span> : copiedLabel}
      </span>
    );
  }
  return iconOnly ? (
    <IconButton icon="copy" label={copyLabel} onClick={copy} />
  ) : (
    <Button icon="copy" onClick={copy}>
      {copyLabel}
    </Button>
  );
}

/** A value to copy (an ID, an invite code), with a Copy button. */
export function CopyField({
  value,
  copyLabel,
  copiedLabel,
}: {
  value: string;
  copyLabel: string;
  copiedLabel: string;
}) {
  return (
    <div className="oik-copy">
      <p className="oik-copy__value" translate="no">
        {value}
      </p>
      <CopyButton value={value} copyLabel={copyLabel} copiedLabel={copiedLabel} />
    </div>
  );
}

export interface MenuItem {
  label: string;
  onSelect: () => void;
  /** Removes or ends something: shown in the error color. */
  destructive?: boolean;
  /** One of a choice (a place, an order): the chosen one is ticked. */
  checked?: boolean;
  icon?: IconName;
  /** The group it is in, named above the group's first item (Summarize By, Show Value As). */
  section?: string;
  /** An action set apart from the choices above it by a line (Clear Calculation after the calculations). */
  apart?: boolean;
  /** A few words after the label, in a quieter color: what a choice means (vs. the month before). */
  hint?: string;
}

/**
 * A small panel by the element that opened it, as Metabase's and Notion's
 * filters open by their pills: a form, so Enter does what its primary
 * button does; Escape or a click outside it closes it without doing it.
 * `anchor` is the element, or how to find it once it is drawn.
 */
export function Popover({
  anchor,
  label,
  onSubmit,
  onClose,
  footer,
  children,
}: {
  anchor: HTMLElement | null | (() => HTMLElement | null);
  label: string;
  onSubmit: () => void;
  onClose: () => void;
  footer: ReactNode;
  children: ReactNode;
}) {
  const pop = useRef<HTMLFormElement>(null);
  // The latest anchor, however it is given, without placing it again on every draw.
  const anchorRef = useRef(anchor);
  anchorRef.current = anchor;
  // And what closing it does as it is now, not as it was when it opened.
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  const find = () => {
    const at = anchorRef.current;
    return typeof at === "function" ? at() : at;
  };
  useLayoutEffect(() => {
    const el = pop.current;
    if (!el) return;
    el.showPopover?.();
    const place = () => {
      const at = find()?.getBoundingClientRect();
      if (!at) return;
      el.style.maxHeight = "";
      const natural = el.scrollHeight;
      const roomBelow = window.innerHeight - 8 - (at.bottom + 6);
      const roomAbove = at.top - 6 - 8;
      const below = natural <= roomBelow || roomBelow >= roomAbove;
      const room = Math.max(200, below ? roomBelow : roomAbove);
      el.style.maxHeight = `${room}px`;
      const height = Math.min(natural, room);
      el.style.top = `${below ? at.bottom + 6 : at.top - 6 - height}px`;
      el.style.left = `${Math.max(8, Math.min(at.left, window.innerWidth - 8 - el.offsetWidth))}px`;
      el.dataset.side = below ? "below" : "above";
    };
    place();
    const watch = new ResizeObserver(place);
    watch.observe(el);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      watch.disconnect();
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
    // Placed once it opens, and again as it or the window changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    // Its first field takes the keyboard, as a dialog's does.
    pop.current?.querySelector<HTMLElement>("input, select, textarea, button")?.focus();
    const away = (e: PointerEvent) => {
      const target = e.target as Node;
      if (!pop.current?.contains(target) && !find()?.contains(target)) closeRef.current();
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
    // Once, when it opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // When it closes, the keyboard goes back to what opened it.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => () => find()?.focus({ preventScroll: true }), []);
  return (
    <form
      ref={pop}
      className="oik-popover"
      role="dialog"
      aria-label={label}
      popover="manual"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="oik-popover__body">{children}</div>
      <div className="oik-popover__foot">{footer}</div>
    </form>
  );
}

/** A menu's items in their groups, as they come: each run of one section together. */
function sectionsOf(items: MenuItem[]): { section?: string; items: MenuItem[] }[] {
  const runs: { section?: string; items: MenuItem[] }[] = [];
  for (const item of items) {
    const last = runs[runs.length - 1];
    if (last && last.section === item.section) last.items.push(item);
    else runs.push({ section: item.section, items: [item] });
  }
  return runs;
}

/**
 * A More (…) button and the actions behind it, or, with `trigger`, a
 * button that names what is chosen (Sort: Name) and the choices behind
 * it. Opens from the button, moves with the arrow keys, closes on Escape,
 * Tab or a click elsewhere. The list is a popover above the page, so a
 * table or card that scrolls never cuts it off; it opens upward when there
 * is no room below.
 */
export function Menu({
  label,
  items,
  trigger: shown,
  search,
}: {
  label: string;
  items: MenuItem[];
  /** With more than eight items, a box above them that narrows them by name, named this. */
  search?: string;
  /**
   * A named button instead of More. `chip`: a chosen item in a list (a
   * dimension, a metric), its text first and a chevron after, `label`
   * saying what choosing does; with `wrap`, its text wraps as long as it
   * is, never cut short.
   */
  trigger?: { icon: IconName; text: string } | { chip: true; text: string; wrap?: boolean };
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const listId = useId();
  const named = shown !== undefined;
  const [query, setQuery] = useState("");
  const searchable = search !== undefined && items.length > 8;
  const sought = query.trim().toLocaleLowerCase();
  const visible = searchable && sought ? items.filter((item) => item.label.toLocaleLowerCase().includes(sought)) : items;

  useLayoutEffect(() => {
    const ul = list.current;
    const button = trigger.current;
    if (!open || !ul || !button) return;
    ul.showPopover?.();
    const place = () => {
      const at = button.getBoundingClientRect();
      // Below unless there is more room above; never taller than the
      // room there is, the rest scrolled to.
      ul.style.maxHeight = "";
      const natural = ul.scrollHeight;
      const roomBelow = window.innerHeight - 8 - (at.bottom + 6);
      const roomAbove = at.top - 6 - 8;
      const below = natural <= roomBelow || roomBelow >= roomAbove;
      const room = Math.max(120, below ? roomBelow : roomAbove);
      ul.style.maxHeight = `${room}px`;
      const height = Math.min(natural, room);
      ul.style.top = `${below ? at.bottom + 6 : at.top - 6 - height}px`;
      // A More button sits at the end of a row: its list ends where it
      // does. A named button starts a toolbar: its list starts with it.
      const left = named ? Math.min(at.left, window.innerWidth - 8 - ul.offsetWidth) : at.right - ul.offsetWidth;
      ul.style.left = `${Math.max(8, left)}px`;
      ul.dataset.side = below ? "below" : "above";
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, named]);

  useEffect(() => {
    if (!open) return;
    // The search box, when there is one; else the chosen item, if it is a
    // choice; else the first.
    const at = root.current;
    (
      at?.querySelector<HTMLElement>(".oik-menu__search input") ??
      at?.querySelector<HTMLButtonElement>('[aria-checked="true"]') ??
      at?.querySelector<HTMLButtonElement>('[role^="menuitem"]')
    )?.focus();
    const away = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  const close = () => {
    setOpen(false);
    setQuery("");
    trigger.current?.focus();
  };
  const move = (e: KeyboardEvent<HTMLUListElement>) => {
    const all = Array.from(root.current?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]') ?? []);
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    const focus = (i: number) => all[(i + all.length) % all.length]?.focus();
    // In the search box, the keys write; down goes to what it found, Enter takes the first.
    if (e.target instanceof HTMLInputElement) {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        focus(0);
      } else if (e.key === "Enter" && visible[0]) {
        e.preventDefault();
        close();
        visible[0].onSelect();
      }
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      focus(at + 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      focus(at - 1);
    } else if (e.key === "Home") {
      e.preventDefault();
      focus(0);
    } else if (e.key === "End") {
      e.preventDefault();
      focus(all.length - 1);
    } else if (e.key === "Tab") {
      setOpen(false);
    }
  };

  return (
    <div className="oik-menu" ref={root}>
      <button
        ref={trigger}
        type="button"
        className={
          shown && "chip" in shown
            ? shown.wrap
              ? "oik-menu__chip oik-menu__chip--wrap"
              : "oik-menu__chip"
            : shown
              ? "oik-button oik-button--secondary"
              : "oik-icon-button oik-icon-button--filled"
        }
        aria-label={shown && !("chip" in shown) ? undefined : label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        onClick={() => setOpen((v) => !v)}
      >
        {shown && "chip" in shown ? (
          <>
            <span className="oik-menu__shown">{shown.text}</span>
            <Icon name="chevron" />
          </>
        ) : (
          <>
            <Icon name={shown?.icon ?? "more"} />
            {shown && <span className="oik-menu__shown">{shown.text}</span>}
          </>
        )}
      </button>
      {open && (
        <ul
          ref={list}
          id={listId}
          role="menu"
          aria-label={label}
          className="oik-menu__list"
          popover="manual"
          onKeyDown={move}
        >
          {searchable && (
            <li role="none" className="oik-menu__search">
              <input
                type="search"
                className="oik-input"
                aria-label={search}
                placeholder={search}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </li>
          )}
          {sectionsOf(visible).map(({ section, items: run }) => {
            const entries = run.flatMap((item) => [
              ...(item.apart ? [<li key={`apart:${item.label}`} role="separator" className="oik-menu__separator" />] : []),
              <li key={item.label} role="none">
                <button
                  type="button"
                  role={item.checked === undefined ? "menuitem" : "menuitemradio"}
                  aria-checked={item.checked}
                  className={cx("oik-menu__item", item.destructive && "oik-menu__item--destructive")}
                  onClick={() => {
                    close();
                    item.onSelect();
                  }}
                >
                  {item.icon && <Icon name={item.icon} />}
                  <span className="oik-menu__label">{item.label}</span>
                  {item.hint && <span className="oik-menu__hint">{item.hint}</span>}
                  {item.checked && <Icon name="check" />}
                </button>
              </li>,
            ]);
            // A named group: its name above it, said once as the group's.
            return section === undefined ? (
              entries
            ) : (
              <li key={`section:${section}`} role="none" className="oik-menu__section">
                <span className="oik-menu__heading" aria-hidden="true">
                  {section}
                </span>
                <ul role="group" aria-label={section}>
                  {entries}
                </ul>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/**
 * A menu opened where something was clicked (a group of a chart, a row of
 * its table): what can be done with it. It looks and is used as a menu
 * opened from a button: arrow keys move, Enter chooses, Escape or a click
 * elsewhere closes it, and focus goes back where it was.
 */
export function PointMenu({
  label,
  at,
  items,
  onClose,
}: {
  label: string;
  /** Where it opens, in the window's coordinates. */
  at: { x: number; y: number };
  items: MenuItem[];
  onClose: () => void;
}) {
  const list = useRef<HTMLUListElement>(null);
  const back = useRef<Element | null>(null);
  useLayoutEffect(() => {
    const ul = list.current;
    if (!ul) return;
    back.current = document.activeElement;
    ul.showPopover?.();
    // Below and to the right of the click, inside the window.
    const below = at.y + 6 + ul.offsetHeight <= window.innerHeight - 8;
    ul.style.top = `${Math.max(8, below ? at.y + 6 : at.y - 6 - ul.offsetHeight)}px`;
    ul.style.left = `${Math.max(8, Math.min(at.x, window.innerWidth - 8 - ul.offsetWidth))}px`;
    ul.dataset.side = below ? "below" : "above";
    ul.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
  }, [at]);
  useEffect(() => {
    const away = (e: PointerEvent) => {
      if (!list.current?.contains(e.target as Node)) onClose();
    };
    const gone = () => onClose();
    document.addEventListener("pointerdown", away);
    window.addEventListener("resize", gone);
    window.addEventListener("scroll", gone, true);
    return () => {
      document.removeEventListener("pointerdown", away);
      window.removeEventListener("resize", gone);
      window.removeEventListener("scroll", gone, true);
    };
  }, [onClose]);
  const close = () => {
    onClose();
    (back.current as HTMLElement | null)?.focus?.();
  };
  const move = (e: KeyboardEvent<HTMLUListElement>) => {
    const all = Array.from(list.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
    const now = all.indexOf(document.activeElement as HTMLButtonElement);
    const focus = (i: number) => all[(i + all.length) % all.length]?.focus();
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      focus(now + 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      focus(now - 1);
    }
  };
  return (
    <ul ref={list} role="menu" aria-label={label} className="oik-menu__list oik-menu__list--point" popover="manual" onKeyDown={move}>
      {items.map((item) => (
        <li key={item.label} role="none">
          <button
            type="button"
            role="menuitem"
            className={cx("oik-menu__item", item.destructive && "oik-menu__item--destructive")}
            onClick={() => {
              close();
              item.onSelect();
            }}
          >
            {item.icon && <Icon name={item.icon} />}
            <span className="oik-menu__label">{item.label}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** A day as `2026-08-01`, and back. */
const isoDay = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const dayOf = (text: string | undefined) => (text && /^\d{4}-\d{2}-\d{2}$/.test(text) ? new Date(`${text}T00:00`) : undefined);
/** The first day of the week where the reader is: 1 Monday … 7 Sunday. */
function firstDay(locale: string): number {
  try {
    const info = (new Intl.Locale(locale) as Intl.Locale & { weekInfo?: { firstDay: number }; getWeekInfo?: () => { firstDay: number } });
    return info.getWeekInfo?.().firstDay ?? info.weekInfo?.firstDay ?? (/^en(-US)?$/.test(locale) ? 7 : 1);
  } catch {
    return 1;
  }
}

/**
 * A day, picked from a month's calendar: the app's own, looking as its
 * other fields do (the browser's calendar can't be). The field shows the
 * day in the reader's words; the calendar under it moves a month at a time,
 * and keeps a day within `min` and `max`. Arrow keys move a day or a week,
 * Page Up and Page Down a month, Enter picks, Escape closes.
 */
/** A day as typed: 2026-08-01, 2026/8/1, 2026.8.1 or 20260801; none if it is not a real day. */
function typedDay(text: string): string | undefined {
  const t = text.trim();
  const parts = /^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})$/.exec(t) ?? /^(\d{4})(\d{2})(\d{2})$/.exec(t);
  if (!parts) return undefined;
  const [y, m, d] = [Number(parts[1]), Number(parts[2]), Number(parts[3])];
  const day = new Date(y, m - 1, d);
  if (day.getFullYear() !== y || day.getMonth() !== m - 1 || day.getDate() !== d) return undefined;
  return isoDay(day);
}

export function DateField({
  label,
  value,
  onChange,
  min,
  max,
  near,
  locale,
  words,
}: {
  label: string;
  /** The day, `2026-08-01`, or none. */
  value?: string;
  onChange: (value: string | undefined) => void;
  min?: string;
  max?: string;
  /** The day it opens at when none is chosen: the latest day there is data for, say. */
  near?: string;
  locale: string;
  words: {
    none: string;
    previous: string;
    next: string;
    today: string;
    clear: string;
    /** The month and year chosen from, and a day typed. */
    month?: string;
    year?: string;
    typed?: string;
    invalid?: string;
  };
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  // A day typed (2026-08-01, 2026/8/1, 20260801), taken with Enter.
  const [typed, setTyped] = useState("");
  const [wrong, setWrong] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const chosen = dayOf(value);
  const [focused, setFocused] = useState<string>(value ?? isoDay(new Date()));
  const shown = dayOf(focused) ?? new Date();
  const month = new Date(shown.getFullYear(), shown.getMonth(), 1);
  const allowed = (day: string) => (!min || day >= min) && (!max || day <= max);

  useLayoutEffect(() => {
    const el = pop.current;
    const button = trigger.current;
    if (!open || !el || !button) return;
    el.showPopover?.();
    const place = () => {
      const at = button.getBoundingClientRect();
      const below = at.bottom + 6 + el.offsetHeight <= window.innerHeight - 8 || at.top - 6 - el.offsetHeight < 8;
      el.style.top = `${below ? at.bottom + 6 : at.top - 6 - el.offsetHeight}px`;
      el.style.left = `${Math.max(8, Math.min(at.left, window.innerWidth - 8 - el.offsetWidth))}px`;
      el.dataset.side = below ? "below" : "above";
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open]);
  // The focused day takes the keyboard's focus, wherever the arrows took it.
  useEffect(() => {
    if (open) pop.current?.querySelector<HTMLButtonElement>(`[data-day="${focused}"]`)?.focus();
  }, [open, focused]);
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!pop.current?.contains(e.target as Node) && !trigger.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  const pick = (day: string | undefined) => {
    onChange(day);
    close();
  };
  const shift = (days: number, months = 0) => {
    const next = new Date(shown);
    if (months) next.setMonth(next.getMonth() + months, Math.min(next.getDate(), 28));
    next.setDate(next.getDate() + days);
    setFocused(isoDay(next));
  };
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    // A field of its own (the month, the year, a day typed) keeps its keys;
    // Escape closes only the calendar, not what it is in.
    if (e.target instanceof HTMLSelectElement || e.target instanceof HTMLInputElement) {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        close();
      }
      return;
    }
    const moves: Record<string, () => void> = {
      ArrowLeft: () => shift(-1),
      ArrowRight: () => shift(1),
      ArrowUp: () => shift(-7),
      ArrowDown: () => shift(7),
      PageUp: () => shift(0, -1),
      PageDown: () => shift(0, 1),
      Escape: close,
    };
    const move = moves[e.key];
    if (move) {
      e.preventDefault();
      e.stopPropagation();
      move();
    }
  };
  const take = () => {
    const day = typedDay(typed);
    if (day && allowed(day)) {
      setWrong(false);
      setTyped("");
      pick(day);
    } else {
      setWrong(true);
    }
  };
  // The years offered: those the range allows, else a span around today, and the one shown.
  const thisYear = new Date().getFullYear();
  const firstYear = Math.min(min ? Number(min.slice(0, 4)) : thisYear - 30, month.getFullYear());
  const lastYear = Math.max(max ? Number(max.slice(0, 4)) : thisYear + 10, month.getFullYear());
  const years = Array.from({ length: lastYear - firstYear + 1 }, (_, i) => firstYear + i);
  const to = (year: number, monthIndex: number) => {
    const next = new Date(year, monthIndex, Math.min(shown.getDate(), 28));
    setFocused(isoDay(next));
  };

  // Six weeks from the week the month starts in.
  const first = firstDay(locale) % 7;
  const start = new Date(month);
  start.setDate(1 - ((month.getDay() - first + 7) % 7));
  const days = Array.from({ length: 42 }, (_, i) => {
    const d = new Date(start);
    d.setDate(start.getDate() + i);
    return d;
  });
  const weekdays = days.slice(0, 7).map((d) => new Intl.DateTimeFormat(locale, { weekday: "narrow" }).format(d));
  const today = isoDay(new Date());
  return (
    <div className="oik-field">
      <span className="oik-field__label" id={`${id}-label`}>
        {label}
      </span>
      <button
        ref={trigger}
        type="button"
        className="oik-date"
        aria-labelledby={`${id}-label ${id}-value`}
        aria-haspopup="dialog"
        aria-expanded={open}
        data-empty={chosen ? undefined : ""}
        onClick={() => {
          setFocused(value ?? near ?? (min && today < min ? min : max && today > max ? max : today));
          setWrong(false);
          setTyped("");
          setOpen((v) => !v);
        }}
      >
        <span id={`${id}-value`}>{chosen ? new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(chosen) : words.none}</span>
        <Icon name="chevron" />
      </button>
      {open && (
        <div ref={pop} className="oik-date__pop" role="dialog" aria-label={label} popover="manual" onKeyDown={keys}>
          <div className="oik-date__head">
            <button type="button" className="oik-date__nav oik-date__nav--back" aria-label={words.previous} onClick={() => shift(0, -1)}>
              <Icon name="chevron" />
            </button>
            {/* The month and the year, each chosen at once, rather than paged to one month at a time. */}
            <span className="oik-date__when" aria-live="polite">
              <select aria-label={words.month ?? "Month"} value={month.getMonth()} onChange={(e) => to(month.getFullYear(), Number(e.target.value))}>
                {Array.from({ length: 12 }, (_, m) => (
                  <option key={m} value={m}>
                    {new Intl.DateTimeFormat(locale, { month: "long" }).format(new Date(2000, m, 1))}
                  </option>
                ))}
              </select>
              <select aria-label={words.year ?? "Year"} value={month.getFullYear()} onChange={(e) => to(Number(e.target.value), month.getMonth())}>
                {years.map((y) => (
                  <option key={y} value={y}>
                    {y}
                  </option>
                ))}
              </select>
            </span>
            <button type="button" className="oik-date__nav" aria-label={words.next} onClick={() => shift(0, 1)}>
              <Icon name="chevron" />
            </button>
          </div>
          <div className="oik-date__typing">
            <input
              className="oik-input"
              inputMode="numeric"
              placeholder="YYYY-MM-DD"
              aria-label={words.typed ?? "Type a day"}
              aria-invalid={wrong || undefined}
              value={typed}
              onChange={(e) => {
                setTyped(e.target.value);
                setWrong(false);
                const day = typedDay(e.target.value);
                if (day) setFocused(day);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  take();
                }
              }}
            />
            {wrong && <span className="oik-date__wrong">{words.invalid ?? "Not a day it can be"}</span>}
          </div>
          <div className="oik-date__grid" role="grid">
            {weekdays.map((w, i) => (
              <span key={i} className="oik-date__dow" aria-hidden="true">
                {w}
              </span>
            ))}
            {days.map((d) => {
              const day = isoDay(d);
              return (
                <button
                  key={day}
                  type="button"
                  data-day={day}
                  tabIndex={day === focused ? 0 : -1}
                  className={cx(
                    "oik-date__day",
                    d.getMonth() !== month.getMonth() && "oik-date__day--out",
                    day === today && "oik-date__day--today",
                  )}
                  aria-pressed={day === value}
                  aria-label={new Intl.DateTimeFormat(locale, { dateStyle: "full" }).format(d)}
                  disabled={!allowed(day)}
                  onClick={() => pick(day)}
                >
                  {d.getDate()}
                </button>
              );
            })}
          </div>
          <div className="oik-date__foot">
            {value ? (
              <button type="button" className="oik-date__link" onClick={() => pick(undefined)}>
                {words.clear}
              </button>
            ) : (
              <span />
            )}
            {allowed(today) && (
              <button type="button" className="oik-date__link" onClick={() => pick(today)}>
                {words.today}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * A modal over the page: the standard place for a short task (sharing) or a
 * question (removing). A native `<dialog>`: the page behind is inert, focus
 * stays inside, Escape closes it. On a phone it rises from the bottom.
 */
export function Dialog({
  title,
  closeLabel,
  onClose,
  footer,
  children,
  closeButton = true,
  placement = "center",
}: {
  title: string;
  closeLabel: string;
  onClose: () => void;
  footer: ReactNode;
  children?: ReactNode;
  /** A close button in the corner; a question leaves it out (Cancel says it). */
  closeButton?: boolean;
  /** Long desktop tasks keep their top still as their content changes height. */
  placement?: "center" | "top";
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
    return () => dialog?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      className={cx("oik-dialog", placement === "top" && "oik-dialog--top")}
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <header className="oik-dialog__head">
        <h2 id={titleId} className="oik-dialog__title">
          {title}
        </h2>
        {closeButton && <IconButton icon="close" label={closeLabel} filled onClick={onClose} />}
      </header>
      {children && <div className="oik-dialog__body">{children}</div>}
      <footer className="oik-dialog__actions">{footer}</footer>
      <ToastOutlet />
    </dialog>
  );
}

/** Asks before removing something; focus starts on Cancel, the safe choice. */
export function ConfirmDialog({
  title,
  body,
  confirmLabel,
  cancelLabel,
  busy,
  error,
  onConfirm,
  onCancel,
}: {
  title: string;
  body: ReactNode;
  confirmLabel: string;
  cancelLabel: string;
  busy?: boolean;
  error?: string;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Dialog
      title={title}
      closeLabel={cancelLabel}
      onClose={onCancel}
      closeButton={false}
      footer={
        <>
          <Button autoFocus onClick={onCancel}>
            {cancelLabel}
          </Button>
          <Button variant="destructive" disabled={busy} onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <p className="oik-dialog__text">{body}</p>
      {error && <ErrorText>{error}</ErrorText>}
    </Dialog>
  );
}
