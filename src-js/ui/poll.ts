// An interval that rests while the tab is hidden and catches up the moment it is shown again: a page left open in a
// background tab has nobody to show a fresh answer to.

export function pollWhileVisible(run: () => void, ms: number): () => void {
  const tick = () => {
    if (!document.hidden) run();
  };
  const shown = () => tick();
  const timer = window.setInterval(tick, ms);
  document.addEventListener("visibilitychange", shown);
  return () => {
    window.clearInterval(timer);
    document.removeEventListener("visibilitychange", shown);
  };
}
