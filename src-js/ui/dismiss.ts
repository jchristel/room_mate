// A drop-down closes on Escape and on a press outside it. Escape puts the focus back on what opened it, so a keyboard
// is not dropped at the top of the page.

import { useEffect, type RefObject } from "react";

export function useDismiss(open: boolean, root: RefObject<HTMLElement | null>, close: () => void): void {
  useEffect(() => {
    if (!open) return;
    const outside = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) close();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // taken here, so the Escape that closes a menu does not also clear a search or close a tool under it
      e.stopPropagation();
      close();
      root.current?.querySelector<HTMLElement>("[aria-expanded]")?.focus();
    };
    document.addEventListener("click", outside);
    document.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("click", outside);
      document.removeEventListener("keydown", key, true);
    };
  }, [open, root, close]);
}
