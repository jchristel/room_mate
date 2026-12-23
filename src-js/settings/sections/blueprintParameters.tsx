// Which instance parameters a blueprint task copies, family by family.
//
// **Copied as captured, in every room** (decided 2026-12-06): a ticked parameter is written onto each new instance with
// the value the blueprint has, and the audit reports an element whose value differs. A value that follows a room's shape,
// a wall finish's width, is therefore right only in a room the size of the source and is fitted by a person afterwards.
// Nothing is ticked by default, because most families have nothing to copy.
//
// **One family at a time**: a box on top picks the family (type to narrow the drop-down), and below it that family's
// instance parameters are listed ten rows at a time, with a filter of their own. Families with something ticked are listed
// under the list so they can be found again.
//
// The list comes from the blueprints themselves (`/projects/{id}/blueprint-parameters`): the families they hold and the
// instance parameters those items carry, each with an example value and whether it differs between items. A family
// ticked here that no blueprint holds any more is kept and shown, so it is never lost by being out of sight.

import { useEffect, useState } from "react";

import { apiGet } from "../../ui/common.js";
import { matchesAll } from "../../ui/match.js";
import { Block, Check, TextInput } from "../fields.js";
import type { BlueprintParametersResponse, FamilyParameters, Settings } from "../types.js";

/** `ticked` with `name` of `family` switched on or off; a family left with nothing ticked drops out of the list. */
export function toggled(
  ticked: readonly FamilyParameters[],
  family: string,
  name: string,
  on: boolean,
): FamilyParameters[] {
  const others = ticked.filter((t) => t.family !== family);
  const names = ticked.find((t) => t.family === family)?.parameters ?? [];
  const next = on ? (names.includes(name) ? names : [...names, name]) : names.filter((n) => n !== name);
  return next.length === 0 ? others : [...others, { family, parameters: next }].sort((a, b) => a.family.localeCompare(b.family));
}

const FAMILY_LIST_ID = "blueprintParameterFamilies";

export function BlueprintParametersSection({
  settings,
  edit,
  projectId,
  isNew,
}: {
  settings: Settings;
  edit: (change: (s: Settings) => Settings) => void;
  projectId: string | null;
  isNew: boolean;
}) {
  const ticked = settings.blueprint_parameters ?? [];
  const [found, setFound] = useState<BlueprintParametersResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [familyText, setFamilyText] = useState("");
  const [filter, setFilter] = useState("");

  useEffect(() => {
    setFound(null);
    setError(null);
    if (projectId === null || isNew) return;
    let current = true;
    apiGet<BlueprintParametersResponse>(`/projects/${encodeURIComponent(projectId)}/blueprint-parameters`)
      .then((r) => current && setFound(r))
      .catch((e: unknown) => current && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      current = false;
    };
  }, [projectId, isNew]);

  const set = (family: string, name: string, on: boolean) =>
    edit((s) => {
      const next = toggled(s.blueprint_parameters ?? [], family, name, on);
      const { blueprint_parameters: _old, ...rest } = s;
      return next.length === 0 ? rest : { ...rest, blueprint_parameters: next };
    });

  const families = found?.families ?? [];
  const inBlueprints = new Set(families.map((f) => f.family));
  // ticked for a family no blueprint holds: still offered, so it can be found and unticked
  const names = [...families.map((f) => f.family), ...ticked.map((t) => t.family).filter((f) => !inBlueprints.has(f))];
  const family = names.includes(familyText) ? familyText : null;
  const known = families.find((f) => f.family === family);
  const on = ticked.find((t) => t.family === family)?.parameters ?? [];
  // a ticked name the blueprints no longer carry is listed too, last, so it can be unticked
  const rows = [
    ...(known?.parameters ?? []),
    ...on.filter((n) => !(known?.parameters ?? []).some((p) => p.name === n)).map((n) => ({ name: n, items: 0, values: 0, example: "" })),
  ];
  const shown = rows.filter((p) => matchesAll(`${p.name} ${p.example}`, filter));

  return (
    <Block
      title="Blueprint instance parameters"
      hint={
        <>
          Instance parameters a blueprint task <strong>copies as captured</strong>, per family, on populate and update.
          The audit reports an element whose value differs. A value that follows a room&apos;s shape (a wall finish&apos;s
          width) is right only in a room the size of the source and is fitted by hand afterwards. Nothing is ticked by
          default. <em>varies</em> marks a parameter whose value differs between the blueprints&apos; items.
        </>
      }
    >
      {isNew || projectId === null ? (
        <p className="hint">Save the project first: the list is read from its blueprints.</p>
      ) : error !== null ? (
        <p className="hint">The blueprints could not be read: {error}</p>
      ) : found === null ? (
        <p className="hint">Reading the blueprints...</p>
      ) : names.length === 0 ? (
        <p className="hint">The project has no blueprints with a family name to tick parameters of.</p>
      ) : (
        <>
          <datalist id={FAMILY_LIST_ID}>
            {names.map((n) => (
              <option key={n} value={n} />
            ))}
          </datalist>
          <label className="field">
            family
            <TextInput
              value={familyText}
              size={44}
              list={FAMILY_LIST_ID}
              placeholder={`type to find one of ${names.length} families`}
              onChange={(v) => {
                setFamilyText(v);
                setFilter("");
              }}
            />
          </label>
          {family === null ? (
            <p className="hint">Pick a family from the list.</p>
          ) : (
            <>
              <p className="hint">
                {known ? `${known.items} blueprint item${known.items === 1 ? "" : "s"}` : "in no blueprint now"}
                {on.length > 0 ? `, ${on.length} ticked` : ""}
              </p>
              <label className="field">
                filter
                <TextInput
                  value={filter}
                  size={24}
                  placeholder="name or value"
                  onChange={setFilter}
                />
                <span className="hint">{shown.length} of {rows.length}</span>
              </label>
              <div className="param-list">
                {shown.map((p) => (
                  <Check
                    key={p.name}
                    checked={on.includes(p.name)}
                    onChange={(isOn) => set(family, p.name, isOn)}
                    title={known ? `${p.items} of ${known.items} items carry it` : "no blueprint carries it now"}
                  >
                    {p.name}{" "}
                    <span className="hint">
                      {p.items === 0 ? "(in no blueprint now)" : p.example === "" ? "(no readable value)" : p.example}
                      {p.values > 1 ? " - varies" : ""}
                    </span>
                  </Check>
                ))}
              </div>
            </>
          )}
          {ticked.length > 0 && (
            <p className="hint">
              Ticked:{" "}
              {ticked.map((t) => (
                <button
                  key={t.family}
                  type="button"
                  className="link"
                  onClick={() => {
                    setFamilyText(t.family);
                    setFilter("");
                  }}
                >
                  {t.family} ({t.parameters.length})
                </button>
              ))}
            </p>
          )}
          {found.items_without_family > 0 && (
            <p className="hint">
              {found.items_without_family} blueprint item(s) record no family name and cannot be ticked for.
            </p>
          )}
        </>
      )}
    </Block>
  );
}
