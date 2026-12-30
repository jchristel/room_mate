// What survives a save: each of the two Save buttons sends its own drafts, and the task it answers with must not take
// the other's. The sheet drawing is stood in for by two buttons, one per kind of drag.

import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";

import { TaskSheets } from "./TaskSheets.js";
import type { Task } from "./types.js";

vi.mock("../ui/sheet/SheetPreview.js", () => ({
  SheetsPreview: (p: { onMove(sheet: number, port: number, centre: [number, number], to: number): void; onAim(sheet: number, index: number, heading: [number, number]): void }) =>
    createElement(
      "div",
      null,
      createElement("button", { onClick: () => p.onMove(0, 0, [1, 2], 0) }, "drag viewport"),
      createElement("button", { onClick: () => p.onAim(0, 0, [0, 1]) }, "drag arrow"),
    ),
}));
vi.mock("./sheetPreviews.js", () => ({
  taskSheetPreviews: () => [{ record: {}, title: "1", keys: ["k"] }],
  sheetStatus: () => ({ state: "fits" }),
  strandedViews: () => null,
}));
vi.mock("./saveBodies.js", () => ({
  movesBody: (_t: unknown, drafts: Map<string, unknown>) => (drafts.size ? { moves: [] } : null),
  aimsBody: (_t: unknown, aims: Map<number, unknown>) => (aims.size ? { cameras: [] } : null),
}));

const task = (updated_at: string) =>
  ({ id: "t", kind: "create_rls", state: "queued", updated_at, rls: { room_outline: [[0, 0], [1, 0], [1, 1]], three_ds: [{}] } }) as unknown as Task;

describe("saving a task's sheets", () => {
  for (const [save, kept] of [["Save directions", "Save positions"], ["Save positions", "Save directions"]] as const) {
    it(`keeps what is not saved yet after ${save}`, () => {
      (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
      const host = document.body.appendChild(document.createElement("div"));
      const root = createRoot(host);
      const show = (at: string) => act(() => root.render(createElement(TaskSheets, { task: task(at), busy: false, onMoveViewports: () => {}, onAimCameras: () => {}, onDirty: () => {} })));
      const button = (text: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === text)!;
      const click = (text: string) => act(() => button(text).click());

      show("1");
      click("drag viewport");
      click("drag arrow");
      click(save);
      show("2"); // the server's answer to the save

      expect(button(save).disabled).toBe(true);
      expect(button(kept).disabled).toBe(false);
      act(() => root.unmount());
      host.remove();
    });
  }
});
