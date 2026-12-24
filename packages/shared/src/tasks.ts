import { z } from 'zod';
import { TaskFilter } from './task-filter.ts';

// Tasks from Notion. Notion values are normalised into PropValue so the UI does not
// deal with the raw API shapes; the core converts back when writing.

export const NotionOption = z.object({ id: z.string(), name: z.string(), color: z.string() });
export type NotionOption = z.infer<typeof NotionOption>;

export const NotionUser = z.object({ id: z.string(), name: z.string() });
export type NotionUser = z.infer<typeof NotionUser>;

export const PropValue = z.discriminatedUnion('type', [
  z.object({ type: z.literal('title'), text: z.string() }),
  z.object({ type: z.literal('rich_text'), text: z.string() }),
  z.object({ type: z.literal('status'), option: NotionOption.nullable() }),
  z.object({ type: z.literal('select'), option: NotionOption.nullable() }),
  z.object({ type: z.literal('multi_select'), options: z.array(NotionOption) }),
  z.object({ type: z.literal('people'), people: z.array(NotionUser) }),
  z.object({
    type: z.literal('date'),
    date: z.object({ start: z.string(), end: z.string().nullable() }).nullable(),
  }),
  z.object({ type: z.literal('number'), number: z.number().nullable() }),
  z.object({ type: z.literal('checkbox'), checkbox: z.boolean() }),
  z.object({ type: z.literal('relation'), ids: z.array(z.string()) }),
  z.object({ type: z.literal('url'), text: z.string() }),
  z.object({ type: z.literal('email'), text: z.string() }),
  z.object({ type: z.literal('phone_number'), text: z.string() }),
  z.object({ type: z.literal('unique_id'), text: z.string() }),
  /** Formula, rollup, created/edited time, files…: shown as text, not editable. */
  z.object({ type: z.literal('readonly'), text: z.string() }),
]);
export type PropValue = z.infer<typeof PropValue>;
export type PropType = PropValue['type'];

/** Property types the UI can edit (security: everything else is read-only). */
export const EDITABLE_TYPES: readonly PropType[] = [
  'title',
  'rich_text',
  'status',
  'select',
  'multi_select',
  'people',
  'date',
  'number',
  'checkbox',
  'relation',
  'url',
  'email',
  'phone_number',
];

export const PropertyMeta = z.object({
  id: z.string(),
  name: z.string(),
  /** Notion property type (e.g. "status", "formula"). */
  type: z.string(),
  options: z.array(NotionOption).optional(),
  /** Status groups: To-do / In progress / Complete → option ids. */
  groups: z.array(z.object({ name: z.string(), optionIds: z.array(z.string()) })).optional(),
  /** Relation target data source. */
  relationTo: z.string().optional(),
});
export type PropertyMeta = z.infer<typeof PropertyMeta>;

export const DataSourceSummary = z.object({
  id: z.string(),
  title: z.string(),
  url: z.string().optional(),
});
export type DataSourceSummary = z.infer<typeof DataSourceSummary>;

/** Which data source is which, and which property plays which role (property ids). */
export const TaskMapping = z.object({
  tasks: z.object({
    dataSourceId: z.string(),
    title: z.string(),
    status: z.string().nullable().default(null),
    assignee: z.string().nullable().default(null),
    due: z.string().nullable().default(null),
    project: z.string().nullable().default(null),
    difficulty: z.string().nullable().default(null),
    taskId: z.string().nullable().default(null),
  }),
  projects: z.string().nullable().default(null),
  leave: z.string().nullable().default(null),
  ot: z.string().nullable().default(null),
});
export type TaskMapping = z.infer<typeof TaskMapping>;

export const Task = z.object({
  id: z.string(),
  url: z.string(),
  title: z.string(),
  lastEdited: z.string(),
  props: z.record(z.string(), PropValue),
});
export type Task = z.infer<typeof Task>;

export const TaskLink = z.object({
  pageId: z.string(),
  branch: z.string().nullable(),
  claudeProjectId: z.number().int().nullable(),
  sessionId: z.string().nullable(),
});
export type TaskLink = z.infer<typeof TaskLink>;

export const TaskBoard = z.object({
  /** Goes up when the cached tasks change (see `api.tasks.board`). */
  rev: z.number(),
  mapping: TaskMapping.nullable(),
  schema: z.array(PropertyMeta),
  tasks: z.array(Task),
  /** Pages of the Projects data source (id → title), for relation pickers and labels. */
  projects: z.array(z.object({ id: z.string(), title: z.string() })),
  links: z.array(TaskLink),
  /** Statuses only the lead may set or change: DevHub leaves those tasks alone. */
  lockedOptionIds: z.array(z.string()).default([]),
  /** Saved filter for the Tasks page (like a Notion view). */
  filter: TaskFilter.nullable().default(null),
  /** Pages that filtered relations point at (e.g. sprints), for "Sprint: Current". */
  related: z.array(Task).default([]),
  /** Schemas of those related data sources (status options for the filter editor). */
  relatedSchemas: z.record(z.string(), z.array(PropertyMeta)).default({}),
  syncedAt: z.string().nullable(),
  syncing: z.boolean(),
  error: z.string().nullable(),
});
export type TaskBoard = z.infer<typeof TaskBoard>;

export const UpdatePropBody = z.object({ propId: z.string().min(1), value: PropValue });
export type UpdatePropBody = z.infer<typeof UpdatePropBody>;

export const NotionComment = z.object({
  id: z.string(),
  author: z.string(),
  text: z.string(),
  createdAt: z.string(),
});
export type NotionComment = z.infer<typeof NotionComment>;

/** Plain text of a value for search, sort and labels. */
export function propText(v: PropValue | undefined): string {
  if (!v) return '';
  switch (v.type) {
    case 'status':
    case 'select':
      return v.option?.name ?? '';
    case 'multi_select':
      return v.options.map((o) => o.name).join(', ');
    case 'people':
      return v.people.map((p) => p.name).join(', ');
    case 'date':
      return v.date ? v.date.start + (v.date.end ? ` → ${v.date.end}` : '') : '';
    case 'number':
      return v.number === null ? '' : String(v.number);
    case 'checkbox':
      return v.checkbox ? '✓' : '';
    case 'relation':
      return v.ids.join(', ');
    default:
      return v.text;
  }
}
