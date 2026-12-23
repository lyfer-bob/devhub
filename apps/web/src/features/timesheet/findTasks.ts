import type { TimesheetTask } from '@devhub/shared';

/** Rows shown at once: more is slower to draw and no easier to read. */
export const PICK_LIMIT = 30;

/** Tasks that hold every typed word in their ID, title or project, in the given order. */
export function findTasks(tasks: TimesheetTask[], q: string): TimesheetTask[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const out: TimesheetTask[] = [];
  for (const x of tasks) {
    const text = `${x.taskId} ${x.title} ${x.projectName}`.toLowerCase();
    if (words.every((w) => text.includes(w)) && out.push(x) >= PICK_LIMIT) break;
  }
  return out;
}
