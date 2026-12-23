// A drag handle that sets the width of a side panel, and remembers it. Every page that has a panel beside a plan uses
// this one (2026-12-13: the blueprints page's panels were fixed widths, and a long row of buttons overlapped in one).
//
// The width is kept per panel in localStorage (a convenience only: it throws or is missing in some viewers, and the page
// works without it) and is always clamped to `min`..`max`, so a stale or hand-edited value cannot hide the panel.

import { useCallback, useEffect, useRef, useState } from "react";

function read(key: string, fallback: number, min: number, max: number): number {
  try {
    const n = Number(window.localStorage.getItem(`panel-width:${key}`));
    return Number.isFinite(n) && n > 0 ? Math.min(max, Math.max(min, n)) : fallback;
  } catch {
    return fallback;
  }
}

/** A panel's width in pixels and the setter the handle calls. */
export function usePanelWidth(key: string, fallback: number, min: number, max: number): [number, (w: number) => void] {
  const [width, setWidth] = useState(() => read(key, fallback, min, max));
  const set = useCallback(
    (w: number) => {
      const clamped = Math.min(max, Math.max(min, Math.round(w)));
      setWidth(clamped);
      try {
        window.localStorage.setItem(`panel-width:${key}`, String(clamped));
      } catch {
        /* a viewer without storage keeps the width for this visit only */
      }
    },
    [key, min, max],
  );
  return [width, set];
}

/**
 * The handle. `side` is the side of the HANDLE'S PANEL that faces the plan: a panel on the left grows when the handle is
 * dragged right, one on the right grows when it is dragged left. Arrow keys nudge it, so it works without a pointer.
 */
export function Resizer({
  width,
  onChange,
  side,
  label,
  className,
}: {
  width: number;
  onChange: (w: number) => void;
  side: "left" | "right";
  label: string;
  className?: string;
}) {
  const start = useRef<{ x: number; w: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const sign = side === "left" ? 1 : -1;

  useEffect(() => {
    if (!dragging) return;
    const move = (e: PointerEvent) => {
      if (start.current) onChange(start.current.w + sign * (e.clientX - start.current.x));
    };
    const up = () => {
      start.current = null;
      setDragging(false);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
  }, [dragging, onChange, sign]);

  return (
    <div
      className={`resizer edge-${side}${dragging ? " dragging" : ""}${className ? ` ${className}` : ""}`}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={width}
      tabIndex={0}
      onPointerDown={(e) => {
        e.preventDefault();
        start.current = { x: e.clientX, w: width };
        setDragging(true);
      }}
      onKeyDown={(e) => {
        const step = e.shiftKey ? 48 : 16;
        if (e.key === "ArrowLeft") onChange(width + (side === "left" ? -step : step));
        else if (e.key === "ArrowRight") onChange(width + (side === "left" ? step : -step));
      }}
    />
  );
}
