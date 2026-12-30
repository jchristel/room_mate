// Keyboard use of a table's rows. One row is in the tab order (the selected one, else the first); the arrow keys move
// between rows and Enter or Space picks, so a table of thousands is one tab stop rather than thousands.

import type { KeyboardEvent } from "react";

export function rowKeys(e: KeyboardEvent<HTMLTableRowElement>, pick: (e: KeyboardEvent) => void): void {
  if (e.target !== e.currentTarget) return;
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    pick(e);
  } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    let next = e.currentTarget as Element | null;
    do next = e.key === "ArrowDown" ? (next?.nextElementSibling ?? null) : (next?.previousElementSibling ?? null);
    while (next && !next.hasAttribute("tabindex"));
    (next as HTMLElement | null)?.focus();
  }
}
