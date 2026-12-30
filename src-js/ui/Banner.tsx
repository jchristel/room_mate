// What a page has to say about the last thing that happened, announced to a screen reader as well as shown.
// The live regions are always in the document and only their text changes: one added together with its text is not
// read out by most screen readers.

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
  /failed to fetch|networkerror|load failed/i.test(error) ? "Cannot reach the RoomMate server. Check that it is running, then try again." : error;
