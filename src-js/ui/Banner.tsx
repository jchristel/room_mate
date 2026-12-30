// What a page has to say about the last thing that happened, announced to a screen reader as well as shown.
// The live regions are always in the document and only their text changes: one added together with its text is not
// read out by most screen readers.

import { useEffect } from "react";

export function Banners({ error, notice, onRetry }: { error: string | null; notice?: string | null; onRetry?: (() => void) | undefined }) {
  return (
    <>
      <div role="alert">
        {error ? (
          <p className="banner error">
            {explain(error)}
            {onRetry ? (
              <button type="button" onClick={onRetry}>
                Try again
              </button>
            ) : null}
          </p>
        ) : null}
      </div>
      <div role="status">{notice && !error ? <p className="banner">{notice}</p> : null}</div>
    </>
  );
}

/** The browser's "Failed to fetch" says nothing a person can act on; every other error is the server's own text. */
export const explain = (error: string): string =>
  isUnreachable(error) ? "Cannot reach the RoomMate server. Check that it is running, then try again." : error;

/** Nothing answered: the three browsers' own words for it (Chrome, Firefox, Safari). */
export const isUnreachable = (error: string): boolean => /failed to fetch|networkerror|load failed/i.test(error);

/** A success notice says what just happened, so it goes once that is old news. Errors are not given to this: they stay
 *  until something changes them. */
export function useFading(notice: string | null, clear: (value: null) => void): void {
  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => clear(null), 10_000);
    return () => window.clearTimeout(timer);
  }, [notice, clear]);
}
