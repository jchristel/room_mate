// CSS colour -> GL floats.
//
// The plan's palette lives in the page's stylesheet as custom properties
// (`--ink`, `--fill`, `--paper`, `--accent`, `--error`, `--rule`) and follows
// the light/dark theme. SVG got that for free by naming the variables; GL needs
// literal numbers, so they are read once per paint and converted here.
//
// Read at PAINT time, never cached across paints: the theme can change under a
// running page, and a cached palette would leave the plan in the old theme while
// every other surface moved.

import { usableColour } from "../style.js";

export type Rgba = readonly [number, number, number, number];

const CACHE = new Map<string, Rgba>();

/**
 * Parse any colour the browser will hand back. Deliberately delegates to the
 * browser rather than pattern-matching hex: `getComputedStyle` returns
 * `rgb(...)`/`rgba(...)`, but a custom property read with `getPropertyValue`
 * comes back as AUTHORED — which in tokens.css is hex, and elsewhere could be
 * any CSS colour syntax. One canvas 2D context normalises all of it.
 */
export function parseColour(css: string): Rgba {
  const key = css.trim();
  const hit = CACHE.get(key);
  if (hit) return hit;

  let out: Rgba = [0, 0, 0, 1];
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(key);
  if (m) {
    const h = m[1]!;
    const full = h.length === 3 ? h[0]! + h[0]! + h[1]! + h[1]! + h[2]! + h[2]! : h;
    const n = parseInt(full, 16);
    out = [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255, 1];
  } else {
    const rgb = /^rgba?\(([^)]+)\)$/i.exec(key);
    if (rgb) {
      const parts = rgb[1]!.split(/[,\s/]+/).filter(Boolean).map(Number);
      out = [
        (parts[0] ?? 0) / 255,
        (parts[1] ?? 0) / 255,
        (parts[2] ?? 0) / 255,
        parts[3] === undefined ? 1 : parts[3],
      ];
    }
  }
  CACHE.set(key, out);
  return out;
}

/**
 * A layer's colour: the project's override when it has a usable one, the
 * theme's value otherwise.
 *
 * The pattern test is not belt-and-braces. `parseColour` answers opaque BLACK
 * for anything it does not recognise, which is the right answer for a computed
 * style (the browser only hands back colours) and the wrong one here: these
 * strings come from a project's TOML, which a person may edit by hand, and a
 * typo resolving to black would black out a whole layer rather than being
 * ignored. Falling back keeps an unusable override indistinguishable from an
 * absent one, which is the "signal, not error" reading of a bad value.
 */
export function overrideOr(css: string | null | undefined, fallback: Rgba): Rgba {
  const usable = usableColour(css);
  return usable ? parseColour(usable) : fallback;
}

export interface PlanPalette {
  ink: Rgba;
  fill: Rgba;
  fillHover: Rgba;
  paper: Rgba;
  accent: Rgba;
  error: Rgba;
  rule: Rgba;
}

/** Resolve the plan palette from the document's custom properties. */
export function readPalette(root: HTMLElement): PlanPalette {
  const cs = getComputedStyle(root);
  const v = (name: string, fallback: string) => parseColour(cs.getPropertyValue(name).trim() || fallback);
  return {
    ink: v("--ink", "#1f2421"),
    fill: v("--fill", "#e4ddc9"),
    fillHover: v("--fill-hover", "#d4c9a8"),
    paper: v("--paper", "#f3efe6"),
    accent: v("--accent", "#9c4719"),
    error: v("--error", "#c98c86"),
    rule: v("--rule", "#cfc7b4"),
  };
}

/** `a` mixed toward `b` by `share` (0 is `a`, 1 is `b`), opaque: for a fill that must not show through itself. */
export function mixColour(a: Rgba, b: Rgba, share: number): Rgba {
  const mix = (x: number, y: number) => x + (y - x) * share;
  return [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2]), 1];
}

/** Multiply a colour's alpha — how `.dim` (opacity 0.15) is expressed when
 *  opacity is not a thing a vertex has. */
export function withAlpha(c: Rgba, a: number): Rgba {
  return [c[0], c[1], c[2], c[3] * a];
}
