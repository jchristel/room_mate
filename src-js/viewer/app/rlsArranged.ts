// The zones whose set composer holds a layout somebody arranged by hand: leaving the RLS tool asks first, since the
// layout is kept nowhere until the task is saved.

const arranged = new Set<string>();

export const markArranged = (zoneId: string, on: boolean): void => {
  if (on) arranged.add(zoneId);
  else arranged.delete(zoneId);
};

/** True when there is nothing to lose, or the person says to lose it. */
export const mayLeaveRls = (zoneId: string): boolean =>
  !arranged.has(zoneId) || window.confirm("Leave the RLS tool? The sheet layout you arranged has not been saved as a task and will be lost.");
