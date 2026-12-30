// Ask before the browser leaves a page that holds unsaved work: a link, a reload or a closed tab. A switch inside the
// page (another project, another task) is the page's own to guard, with `discardOk`.

import { useEffect } from "react";

export function useUnsavedGuard(dirty: boolean): void {
  useEffect(() => {
    if (!dirty) return;
    const ask = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", ask);
    return () => window.removeEventListener("beforeunload", ask);
  }, [dirty]);
}

/** True when there is nothing to lose, or the person says to lose it. */
export const discardOk = (dirty: boolean, what: string): boolean => !dirty || window.confirm(`Discard the unsaved changes to ${what}?`);
