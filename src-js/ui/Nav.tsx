// The links between the pages, in one order on every page, with the current one marked rather than left out.
// Each page used to carry its own list without itself, so every link moved as you moved between pages.

import { Help } from "./Help.js";

const PAGES = [
  ["viewer", "/"],
  ["blueprints", "/blueprints/"],
  ["tasks", "/tasks/"],
  ["library", "/library/"],
  ["reports", "/reports/"],
  ["settings", "/settings/"],
] as const;

export type PageName = (typeof PAGES)[number][0];

export function Nav({ current }: { current: PageName }) {
  return (
    <nav className="links" aria-label="Pages">
      {PAGES.map(([name, href]) => (
        <a key={name} href={href} {...(name === current && { "aria-current": "page" as const })}>
          {name}
        </a>
      ))}
      <Help />
    </nav>
  );
}
