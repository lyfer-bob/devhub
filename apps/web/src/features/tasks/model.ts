import {
  t,
  passesFilter,
  propText,
  type NotionOption,
  type NotionUser,
  type PropValue,
  type PropertyMeta,
  type Task,
  type TaskBoard,
  type TaskMapping,
} from '@devhub/shared';

// Pure helpers for the Tasks page (unit-tested).

/** Notion colour name → CSS colour. */
export function notionColor(c: string | undefined): string {
  switch (c) {
    case 'blue':
      return 'var(--blue)';
    case 'green':
      return 'var(--green)';
    case 'yellow':
    case 'orange':
    case 'brown':
      return 'var(--yellow)';
    case 'red':
      return 'var(--red)';
    case 'purple':
      return 'var(--accent)';
    case 'pink':
      return 'var(--pink)';
    default:
      return 'var(--muted)';
  }
}

export function statusMeta(b: TaskBoard): PropertyMeta | null {
  const id = b.mapping?.tasks.status;
  return (id && b.schema.find((p) => p.id === id)) || null;
}

export function optionOf(t: Task, propId: string | null | undefined): NotionOption | null {
  const v = propId ? t.props[propId] : undefined;
  return v && (v.type === 'status' || v.type === 'select') ? v.option : null;
}

export interface Column {
  /** Option id, or null for "no status". */
  id: string | null;
  name: string;
  color: string;
  tasks: Task[];
}

/** Board columns in the order of the Notion status options. */
export function columns(b: TaskBoard, tasks: Task[]): Column[] {
  const meta = statusMeta(b);
  if (!meta) return [{ id: null, name: t('All tasks', 'งานทั้งหมด'), color: 'var(--muted)', tasks }];
  const cols: Column[] = (meta.options ?? []).map((o) => ({
    id: o.id,
    name: o.name,
    color: notionColor(o.color),
    tasks: [],
  }));
  const none: Column = {
    id: null,
    name: t('No status', 'ไม่มีสถานะ'),
    color: 'var(--faint)',
    tasks: [],
  };
  for (const t of tasks) {
    const o = optionOf(t, meta.id);
    const col = (o && cols.find((c) => c.id === o.id)) || none;
    col.tasks.push(t);
  }
  // With a filter on, show only columns that have tasks (like Notion's "hide empty groups").
  const filtered = !!b.filter?.on && b.filter.conds.length > 0;
  const shown = filtered ? cols.filter((c) => c.tasks.length) : cols;
  return none.tasks.length ? [...shown, none] : shown;
}

/** Is this option in the "Complete" group (or named Done)? */
export function isDone(meta: PropertyMeta | null, optionId: string | null | undefined): boolean {
  if (!meta || !optionId) return false;
  const g = meta.groups?.find((x) => /complete|done/i.test(x.name));
  if (g) return g.optionIds.includes(optionId);
  const o = meta.options?.find((x) => x.id === optionId);
  return !!o && /^(done|complete|completed|เสร็จ)/i.test(o.name);
}

export interface TaskFields {
  id: string;
  status: NotionOption | null;
  due: string | null;
  projectIds: string[];
  projectLabel: string;
  difficulty: string;
  people: NotionUser[];
}

/** Project titles by id, made once per list: `fields` runs for every task. */
const titles = new WeakMap<TaskBoard['projects'], Map<string, string>>();
function titlesOf(projects: TaskBoard['projects']): Map<string, string> {
  let m = titles.get(projects);
  if (!m) titles.set(projects, (m = new Map(projects.map((p) => [p.id, p.title]))));
  return m;
}

export function fields(t: Task, m: TaskMapping, projects: TaskBoard['projects']): TaskFields {
  const get = (id: string | null) => (id ? t.props[id] : undefined);
  const due = get(m.tasks.due);
  const proj = get(m.tasks.project);
  const projectIds = proj?.type === 'relation' ? proj.ids : [];
  const projectLabel =
    proj?.type === 'relation'
      ? proj.ids.map((id) => titlesOf(projects).get(id) ?? '…').join(', ')
      : propText(proj);
  const ppl = get(m.tasks.assignee);
  return {
    id: propText(get(m.tasks.taskId)),
    status: optionOf(t, m.tasks.status),
    due: due?.type === 'date' && due.date ? due.date.start.slice(0, 10) : null,
    projectIds,
    projectLabel,
    difficulty: propText(get(m.tasks.difficulty)),
    people: ppl?.type === 'people' ? ppl.people : [],
  };
}

/** Everyone seen in people properties (the API token may not list workspace users). */
export function knownPeople(tasks: Task[]): NotionUser[] {
  let list = people.get(tasks);
  if (!list) people.set(tasks, (list = collectPeople(tasks)));
  return list;
}
const people = new WeakMap<Task[], NotionUser[]>();

function collectPeople(tasks: Task[]): NotionUser[] {
  const map = new Map<string, NotionUser>();
  for (const t of tasks)
    for (const v of Object.values(t.props))
      if (v.type === 'people') for (const p of v.people) map.set(p.id, p);
  return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
}

export function matches(t: Task, q: string): boolean {
  if (!q.trim()) return true;
  let text = searchText.get(t);
  if (text === undefined) {
    // One line per value, so a match never runs from one property into the next.
    text = [t.title, ...Object.values(t.props).map(propText)].join('\n').toLowerCase();
    searchText.set(t, text);
  }
  return text.includes(q.trim().toLowerCase());
}
/** Built the first time a task is searched; an edited task is a new object. */
const searchText = new WeakMap<Task, string>();

export type SortKey = 'id' | 'title' | 'status' | 'project' | 'due' | 'difficulty';

export function sortTasks(
  list: Task[],
  key: SortKey,
  dir: 1 | -1,
  m: TaskMapping,
  b: TaskBoard,
): Task[] {
  const meta = statusMeta(b);
  const order = new Map((meta?.options ?? []).map((o, i) => [o.id, i]));
  const val = (t: Task): string | number => {
    const f = fields(t, m, b.projects);
    switch (key) {
      case 'id': {
        const n = /(\d+)$/.exec(f.id);
        return n ? Number(n[1]) : f.id;
      }
      case 'title':
        return t.title.toLowerCase();
      case 'status':
        return f.status ? (order.get(f.status.id) ?? 999) : 1000;
      case 'project':
        return f.projectLabel.toLowerCase();
      case 'due':
        return f.due ?? '9999';
      case 'difficulty':
        return Number(f.difficulty) || 0;
    }
  };
  return [...list].sort((a, b2) => {
    const x = val(a);
    const y = val(b2);
    return (x < y ? -1 : x > y ? 1 : 0) * dir;
  });
}

/** Board with one property of one task replaced (optimistic edit). */
export function withProp(
  b: TaskBoard,
  pageId: string,
  propId: string,
  value: PropValue,
): TaskBoard {
  return {
    ...b,
    tasks: b.tasks.map((t) =>
      t.id === pageId
        ? {
            ...t,
            ...(value.type === 'title' ? { title: value.text } : {}),
            props: { ...t.props, [propId]: value },
          }
        : t,
    ),
  };
}

export function withTask(b: TaskBoard, task: Task): TaskBoard {
  const has = b.tasks.some((t) => t.id === task.id);
  return {
    ...b,
    tasks: has ? b.tasks.map((t) => (t.id === task.id ? task : t)) : [task, ...b.tasks],
  };
}

/** 6×7 month grid (Monday first) of ISO dates. */
export function monthGrid(year: number, month: number): string[] {
  const first = new Date(Date.UTC(year, month, 1));
  const offset = (first.getUTCDay() + 6) % 7;
  const start = Date.UTC(year, month, 1 - offset);
  return Array.from({ length: 42 }, (_, i) =>
    new Date(start + i * 86_400_000).toISOString().slice(0, 10),
  );
}

/** Best guess of which property plays which role (the user confirms). */
export function guessMapping(
  dataSourceId: string,
  schema: PropertyMeta[],
  projectsDs: string | null,
): TaskMapping['tasks'] {
  const of = (type: string) => schema.filter((p) => p.type === type);
  const named = (list: PropertyMeta[], re: RegExp) => list.find((p) => re.test(p.name));
  const title = of('title')[0]?.id ?? '';
  const status = of('status')[0] ?? named(of('select'), /status|state|สถานะ/i) ?? null;
  const dates = of('date');
  const due = named(dates, /due|deadline|กำหนด|ส่ง/i) ?? dates[0] ?? null;
  const relations = of('relation');
  const project =
    (projectsDs && relations.find((p) => p.relationTo === projectsDs)) ||
    named([...relations, ...of('select')], /project|โปรเจกต์|โครงการ/i) ||
    null;
  const difficulty =
    named([...of('select'), ...of('number'), ...of('status')], /diff|complex|ยาก|ระดับ|effort/i) ??
    null;
  const taskId = of('unique_id')[0] ?? named(of('rich_text'), /^(id|task ?id|รหัส)/i) ?? null;
  return {
    dataSourceId,
    title,
    status: status?.id ?? null,
    assignee: of('people')[0]?.id ?? null,
    due: due?.id ?? null,
    project: project?.id ?? null,
    difficulty: difficulty?.id ?? null,
    taskId: taskId?.id ?? null,
  };
}

/** In a status only the lead may change (`DEVHUB_LOCKED_STATUSES`): shown, never edited here. */
export function isLocked(board: TaskBoard, task: Task): boolean {
  const v = task.props[board.mapping?.tasks.status ?? ''];
  return !!v && 'option' in v && !!v.option && board.lockedOptionIds.includes(v.option.id);
}

/** Only links with https and a Notion host are opened. */
export function safeNotionUrl(url: string): string | null {
  try {
    const u = new URL(url);
    return u.protocol === 'https:' && /(^|\.)notion\.(so|site|com)$/.test(u.hostname) ? url : null;
  } catch {
    return null;
  }
}

/**
 * Home's "In progress": the user's own tasks in the current sprint (the board's saved filter,
 * as on the Tasks page) in an "In progress" status. With none, the sprint's backlog / to-do
 * tasks to start on (`backlog: true`).
 */
export function homeTasks(b: TaskBoard): { active: Task[]; backlog: boolean } {
  if (!b.mapping) return { active: [], backlog: false };
  const m = b.mapping;
  const meta = statusMeta(b);
  const group = (re: RegExp) => meta?.groups?.find((g) => re.test(g.name))?.optionIds ?? [];
  const inProgress = group(/in progress/i);
  const toDo = group(/to-?do|not started/i);
  const related = new Map(b.related.map((p) => [p.id, p]));
  const open = b.tasks.filter((t) => {
    const st = fields(t, m, b.projects).status;
    return passesFilter(t, b.filter, related) && !!st && !isDone(meta, st.id);
  });
  const status = (t: Task) => fields(t, m, b.projects).status!;
  const active = open.filter((t) => {
    const st = status(t);
    return inProgress.length ? inProgress.includes(st.id) : /progress|doing|review/i.test(st.name);
  });
  if (active.length) return { active, backlog: false };
  const next = open.filter((t) => {
    const st = status(t);
    return (
      /backlog/i.test(st.name) ||
      (toDo.length ? toDo.includes(st.id) : /not started|to-?do/i.test(st.name))
    );
  });
  return { active: next, backlog: next.length > 0 };
}
