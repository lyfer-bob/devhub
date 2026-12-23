import { z } from 'zod';
import type { Task } from './tasks.ts';

// A saved filter for the Tasks page, like a Notion view's filter (all conditions must match).
// It is applied to the local cache, so the timesheet still sees every task.

export const FilterCond = z.discriminatedUnion('kind', [
  /** Checkbox is (not) ticked. */
  z.object({ kind: z.literal('checked'), propId: z.string(), value: z.boolean() }),
  /** Status / select / multi-select is any of these options. */
  z.object({
    kind: z.literal('option'),
    propId: z.string(),
    optionIds: z.array(z.string()).max(200),
  }),
  /** People property contains any of these users. */
  z.object({
    kind: z.literal('person'),
    propId: z.string(),
    userIds: z.array(z.string()).max(50),
  }),
  /**
   * Relation points at a page whose status/select is one of these options
   * (e.g. Sprint → "Sprint status" is Current, like Notion's "Sprint: Current").
   */
  z.object({
    kind: z.literal('related'),
    propId: z.string(),
    targetPropId: z.string(),
    optionIds: z.array(z.string()).max(200),
  }),
]);
export type FilterCond = z.infer<typeof FilterCond>;

export const TaskFilter = z.object({
  on: z.boolean().default(true),
  conds: z.array(FilterCond).max(20),
});
export type TaskFilter = z.infer<typeof TaskFilter>;

/**
 * The saved filter with the picked person in place of its own conditions on `assignee`
 * (`undefined`: nobody was ever picked, the filter stays as it is; null: everyone).
 */
export function withPerson(
  filter: TaskFilter | null | undefined,
  assignee: string | null | undefined,
  person: { id: string } | null | undefined,
): TaskFilter | null {
  if (person === undefined || !assignee) return filter ?? null;
  const conds = (filter?.on ? filter.conds : []).filter(
    (c) => !(c.kind === 'person' && c.propId === assignee),
  );
  if (person) conds.unshift({ kind: 'person', propId: assignee, userIds: [person.id] });
  return { on: true, conds };
}

function optionIdsOf(t: Pick<Task, 'props'>, propId: string): string[] {
  const p = t.props[propId];
  if (!p) return [];
  if (p.type === 'status' || p.type === 'select') return p.option ? [p.option.id] : [];
  if (p.type === 'multi_select') return p.options.map((o) => o.id);
  return [];
}

/** Does one task pass every condition? `related` holds the pages relations point at. */
export function passesFilter(
  t: Task,
  filter: TaskFilter | null | undefined,
  related: ReadonlyMap<string, Pick<Task, 'props'>> = new Map(),
): boolean {
  if (!filter?.on) return true;
  return filter.conds.every((c) => {
    const p = t.props[c.propId];
    switch (c.kind) {
      case 'checked':
        return (p?.type === 'checkbox' ? p.checkbox : false) === c.value;
      case 'option': {
        if (c.optionIds.length === 0) return true;
        const want = new Set(c.optionIds);
        return optionIdsOf(t, c.propId).some((id) => want.has(id));
      }
      case 'person': {
        if (c.userIds.length === 0) return true;
        const want = new Set(c.userIds);
        return p?.type === 'people' && p.people.some((u) => want.has(u.id));
      }
      case 'related': {
        if (c.optionIds.length === 0) return true;
        if (p?.type !== 'relation') return false;
        const want = new Set(c.optionIds);
        return p.ids.some((id) => {
          const page = related.get(id);
          return !!page && optionIdsOf(page, c.targetPropId).some((o) => want.has(o));
        });
      }
    }
  });
}
