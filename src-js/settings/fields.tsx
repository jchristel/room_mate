// The editor's small parts: a row, a labelled field, the inputs, and the
// reorder/remove controls every list section uses.
//
// **Extracted because the sections repeat, not to abstract for its own sake.**
// The page edits eleven sections and five of them are ordered lists with the
// same ↑/↓/✕ controls; the `static/settings.html` this page replaced solved that
// with `rowControls` and `textInput` helpers, and these are their typed
// equivalents. Anything used by exactly one section stays in that section's file.
//
// Every input here is CONTROLLED and writes straight through to the settings
// object the page holds. The one deliberate exception is `NumberInput`: a number
// field has to keep what was typed while it is half-typed ("-", "1.", "") and
// cannot round-trip that through a `number`, so it is string-backed and reports
// `null` until the text parses.

import { createContext, useContext, type ReactNode } from "react";
import type { SettingFinding } from "./types.js";

/** What the server found wrong with the loaded project's property names. Provided
 *  once by the page; the sections read it through `Block` and `Warn`. Findings are
 *  about the SAVED settings and the data stored now, not about unsaved edits. */
export const FindingsContext = createContext<readonly SettingFinding[]>([]);

/** Called just before a row or a chip is removed, so the page can offer to put it back. */
export const RemovingContext = createContext<() => void>(() => {});

/** A red triangle for the findings at `setting` (exactly; with `within`, every
 *  finding of the section of that name), with the missing names in its tooltip.
 *  Nothing when there are none. */
export function Warn({ setting, within = false }: { setting: string; within?: boolean }) {
  const hits = useContext(FindingsContext).filter((f) => f.setting === setting || (within && f.section === setting));
  if (hits.length === 0) return null;
  return (
    <span className="warn" role="img" aria-label="property not found" title={hits.map((f) => f.message).join("\n")}>
      ▲
    </span>
  );
}

export function Row({ children }: { children: ReactNode }) {
  return <div className="row">{children}</div>;
}

/** A list row's leading marker: the index, or one of the page's ↳ / ↳↳ glyphs
 *  for a row that belongs to the one above it. */
export function RowHead({ children }: { children: ReactNode }) {
  return <span className="row-head">{children}</span>;
}

export function Field({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <label className="field">
      {label}
      {children}
    </label>
  );
}

interface TextInputProps {
  value: string;
  onChange: (value: string) => void;
  size?: number;
  placeholder?: string;
  /** A `<datalist>` id, for the property-name and CSV-label vocabularies. */
  list?: string;
  readOnly?: boolean;
  title?: string;
  /** The box's accessible name, where no visible label wraps it. */
  label?: string;
}

/** The `<datalist>` id App draws for one entity's property names (hover, element tags). */
export const entityListId = (entity: string): string => `entityPropertyOptions-${entity}`;

export function TextInput({ value, onChange, size = 16, placeholder, list, readOnly, title, label }: TextInputProps) {
  return (
    <input
      type="text"
      size={size}
      value={value}
      placeholder={placeholder ?? ""}
      list={list ?? undefined}
      readOnly={readOnly ?? false}
      title={title ?? undefined}
      aria-label={label}
      onChange={(ev) => onChange(ev.target.value)}
    />
  );
}

/**
 * A text input over an optional string: blank in the box means `null` in the
 * settings, which is what "not configured" is on every one of these fields.
 *
 * Blank is normalised on the way out rather than on the way in, so typing a
 * space does not fight the cursor — the same call `saveBody` makes for the
 * top-level scalars.
 */
export function OptionalText({
  value,
  onChange,
  ...rest
}: Omit<TextInputProps, "value" | "onChange"> & {
  value: string | null | undefined;
  onChange: (value: string | null) => void;
}) {
  return <TextInput value={value ?? ""} onChange={(text) => onChange(text.trim() === "" ? null : text)} {...rest} />;
}

/**
 * A number input that keeps what is typed.
 *
 * `value` is the settings value; the box shows `text`, which the caller holds,
 * because "" and "-" and "1." are all states a `number` cannot represent. The
 * caller gets `null` while the text does not parse, which is exactly the shape
 * `Option<f64>` fields want — and for a required number (`max_wall_thickness`)
 * the caller keeps the last good value and lets the server reject a blank.
 */
export function NumberInput({
  text,
  onChange,
  size = 8,
  placeholder,
  title,
  required = false,
  label,
  problem,
  disabled = false,
  onBlur,
}: {
  text: string;
  onChange: (text: string, parsed: number | null) => void;
  size?: number;
  placeholder?: string;
  title?: string;
  /** Blank is wrong too: there is no "not set" for this number. */
  required?: boolean;
  /** The box's accessible name, where no visible label wraps it. */
  label?: string;
  /** Why a number that reads cannot be saved: the box is marked like one that does not read. */
  problem?: string | undefined;
  disabled?: boolean;
  onBlur?: () => void;
}) {
  const invalid = text.trim() === "" ? required : !Number.isFinite(Number(text));
  return (
    <input
      type="text"
      inputMode="decimal"
      aria-invalid={invalid || problem !== undefined}
      aria-label={label}
      disabled={disabled}
      onBlur={onBlur}
      size={size}
      value={text}
      placeholder={placeholder ?? ""}
      title={problem ?? title ?? undefined}
      onChange={(ev) => {
        const next = ev.target.value;
        const parsed = next.trim() === "" ? null : Number(next);
        onChange(next, parsed !== null && Number.isFinite(parsed) ? parsed : null);
      }}
    />
  );
}

/** A `<select>` over a string-union type — every enum in the settings tree
 *  generates as one, so the options are exhaustive by construction. */
export function Select<T extends string>({
  value,
  options,
  onChange,
  title,
}: {
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
  title?: string;
}) {
  return (
    <select value={value} title={title ?? undefined} onChange={(ev) => onChange(ev.target.value as T)}>
      {options.map(([option, label]) => (
        <option key={option} value={option}>
          {label}
        </option>
      ))}
    </select>
  );
}

/** The same, over an OPTIONAL enum: the first option is the absent state, whose
 *  label says what absent *means* rather than showing an empty row. */
export function OptionalSelect<T extends string>({
  value,
  options,
  absentLabel,
  onChange,
  title,
}: {
  value: T | null | undefined;
  options: readonly (readonly [T, string])[];
  absentLabel: string;
  onChange: (value: T | null) => void;
  title?: string;
}) {
  return (
    <select
      value={value ?? ""}
      title={title ?? undefined}
      onChange={(ev) => onChange(ev.target.value === "" ? null : (ev.target.value as T))}
    >
      <option value="">{absentLabel}</option>
      {options.map(([option, label]) => (
        <option key={option} value={option}>
          {label}
        </option>
      ))}
    </select>
  );
}

export function Check({
  checked,
  onChange,
  children,
  title,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  children: ReactNode;
  title?: string;
}) {
  return (
    <label className="field" title={title ?? undefined}>
      <input type="checkbox" checked={checked} onChange={(ev) => onChange(ev.target.checked)} />
      {children}
    </label>
  );
}

/**
 * One optional colour: a swatch, and a button that hands the answer back to the
 * theme.
 *
 * **Absent is a real, useful value here, not an empty field**, which is why a
 * bare `<input type="color">` will not do: it has no null. A colour left unset
 * means "whatever the reader's light/dark theme says", and that is the state
 * every project starts in and most should stay in for most entities -- a plan
 * with all fifteen colours pinned looks correct in one theme and unreadable in
 * the other.
 *
 * So the button is the important half of this control. It reads `theme` and is
 * disabled while the colour is following the theme, and `reset` once it is not,
 * which makes the two states tellable apart at a glance across a grid of
 * fifteen.
 *
 * `fallback` is what the swatch shows while absent -- the theme's own value for
 * this colour, passed in by the caller because only it knows which of the seven
 * palette entries this field falls back to.
 */
export function OptionalColour({
  value,
  fallback,
  onChange,
  title,
  label,
}: {
  value: string | null | undefined;
  fallback: string;
  /** What this colour is of, for the swatch and its button. */
  label: string;
  /** `null` clears the override. NOT `undefined`: the generated types spell an
   *  absent `Option<String>` as `string | null`, and the page compiles under
   *  `exactOptionalPropertyTypes`, where those two are not interchangeable. */
  onChange: (value: string | null) => void;
  title?: string;
}) {
  const set = typeof value === "string" && value !== "";
  return (
    <span className="colour-field" title={title ?? undefined}>
      <input
        type="color"
        className={set ? "colour-swatch set" : "colour-swatch"}
        value={set ? value : fallback}
        aria-label={label}
        onChange={(ev) => onChange(ev.target.value)}
      />
      <button
        type="button"
        className="colour-reset"
        disabled={!set}
        title={set ? "Clear this override and follow the theme again" : "Following the theme"}
        aria-label={set ? `Reset ${label} to the theme` : `${label} follows the theme`}
        onClick={() => onChange(null)}
      >
        {set ? "reset" : "theme"}
      </button>
    </span>
  );
}

/**
 * Move-up / move-down / remove for one entry of an ordered list.
 *
 * Order is meaning in every list that uses this — hierarchy tiers are
 * outermost-first, room label fields are the label's reading order, colour
 * bands must be sorted — so the controls travel with the row rather than being
 * a drag-and-drop nicety.
 */
export function ListControls<T>({
  list,
  index,
  onChange,
}: {
  list: readonly T[];
  index: number;
  onChange: (next: T[]) => void;
}) {
  const removing = useContext(RemovingContext);
  const move = (to: number) => {
    if (to < 0 || to >= list.length) return;
    const next = [...list];
    const [moved] = next.splice(index, 1);
    if (moved === undefined) return;
    next.splice(to, 0, moved);
    onChange(next);
  };
  return (
    <>
      <button type="button" className="action icon" title="move up" aria-label="move up" onClick={() => move(index - 1)}>
        ↑
      </button>
      <button type="button" className="action icon" title="move down" aria-label="move down" onClick={() => move(index + 1)}>
        ↓
      </button>
      <button
        type="button"
        className="action icon"
        title="remove"
        aria-label="remove"
        onClick={() => {
          removing();
          onChange(list.filter((_, i) => i !== index));
        }}
      >
        ✕
      </button>
    </>
  );
}

/**
 * A section of the editor: heading, the "why this exists" hint, and its rows --
 * an expander, so the page is a list of headings to open rather than one long
 * scroll. Closed by default except where `open` says otherwise.
 *
 * Its content stays MOUNTED while closed (a `<details>` only hides it), so a
 * half-typed number or an unadded chip in a closed section is not lost, and a
 * save sends the same settings whichever sections are open.
 */
export function Block({
  title,
  hint,
  open = false,
  section,
  children,
}: {
  title: string;
  hint?: ReactNode;
  open?: boolean;
  /** The section's key in the server's findings, when it names properties. The
   *  triangle sits on the summary so a closed section still shows it. */
  section?: string;
  children: ReactNode;
}) {
  return (
    <details
      className="block"
      id={section}
      open={open || (section !== undefined && window.location.hash === `#${section}`)}
      // a link to the section from another page lands on it
      ref={(el) => {
        if (el && section !== undefined && window.location.hash === `#${section}` && !el.dataset.landed) {
          el.dataset.landed = "yes";
          requestAnimationFrame(() => el.scrollIntoView());
        }
      }}
    >
      <summary>
        <h2>{title}</h2>
        {section ? <Warn setting={section} within /> : null}
      </summary>
      {hint !== undefined && <p className="hint">{hint}</p>}
      {children}
    </details>
  );
}
