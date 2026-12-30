import type { FetchLike as NotionFetch } from './types';

/**
 * In-memory Notion API for tests and E2E (DEVHUB_NOTION_FAKE=1). Covers the endpoints DevHub
 * calls, with the 2025-09-03 data-source shapes. The first query of each data source answers
 * 429 + Retry-After so the retry path is exercised.
 */

type J = Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any

export const FAKE_IDS = {
  tasksDs: '11111111-1111-4111-8111-111111111111',
  projectsDs: '22222222-2222-4222-8222-222222222222',
  leaveDs: '33333333-3333-4333-8333-333333333333',
  otDs: '44444444-4444-4444-8444-444444444444',
  sprintsDs: '55555555-5555-4555-8555-555555555555',
  me: 'aaaaaaaa-0000-4000-8000-000000000001',
  colleague: 'aaaaaaaa-0000-4000-8000-000000000002',
  bot: 'bbbbbbbb-0000-4000-8000-000000000001',
} as const;

const opt = (id: string, name: string, color: string) => ({ id, name, color });
const STATUS = [
  opt('st-todo', 'Not started', 'default'),
  opt('st-doing', 'In progress', 'blue'),
  opt('st-review', 'Review', 'yellow'),
  opt('st-done', 'Done', 'green'),
];
const DIFF = ['1', '2', '3', '4', '5'].map((n) => opt(`df-${n}`, n, 'gray'));
const USERS: Record<string, string> = {
  [FAKE_IDS.me]: 'Alex',
  [FAKE_IDS.colleague]: 'Fuse',
};

function rt(text: string) {
  return text ? [{ type: 'text', text: { content: text }, plain_text: text, annotations: {} }] : [];
}

function tasksSchema(): J {
  return {
    Name: { id: 'title', name: 'Name', type: 'title', title: {} },
    Status: {
      id: 'p-status',
      name: 'Status',
      type: 'status',
      status: {
        options: STATUS,
        groups: [
          { name: 'To-do', option_ids: ['st-todo'] },
          { name: 'In progress', option_ids: ['st-doing', 'st-review'] },
          { name: 'Complete', option_ids: ['st-done'] },
        ],
      },
    },
    Assignee: { id: 'p-assignee', name: 'Assignee', type: 'people', people: {} },
    Due: { id: 'p-due', name: 'Due', type: 'date', date: {} },
    Project: {
      id: 'p-project',
      name: 'Project',
      type: 'relation',
      relation: { data_source_id: FAKE_IDS.projectsDs },
    },
    Difficulty: { id: 'p-diff', name: 'Difficulty', type: 'select', select: { options: DIFF } },
    ID: { id: 'p-id', name: 'ID', type: 'unique_id', unique_id: { prefix: 'DEV' } },
    Estimate: { id: 'p-est', name: 'Estimate', type: 'formula', formula: {} },
    'Ready to Work?': { id: 'p-ready', name: 'Ready to Work?', type: 'checkbox', checkbox: {} },
    Sprint: {
      id: 'p-sprint',
      name: 'Sprint',
      type: 'relation',
      relation: { data_source_id: FAKE_IDS.sprintsDs },
    },
  };
}

function sprintsSchema(): J {
  return {
    'Sprint name': { id: 'title', name: 'Sprint name', type: 'title', title: {} },
    Dates: { id: 'p-sprint-dates', name: 'Dates', type: 'date', date: {} },
    'Sprint status': {
      id: 'p-sprint-status',
      name: 'Sprint status',
      type: 'status',
      status: {
        options: [opt('sp-current', 'Current', 'blue'), opt('sp-past', 'Past', 'brown')],
        groups: [],
      },
    },
  };
}

function projectsSchema(): J {
  return {
    Name: { id: 'title', name: 'Name', type: 'title', title: {} },
    Code: { id: 'p-code', name: 'Code', type: 'rich_text', rich_text: {} },
  };
}

function leaveSchema(): J {
  return {
    Name: { id: 'title', name: 'Name', type: 'title', title: {} },
    Date: { id: 'p-date', name: 'Date', type: 'date', date: {} },
    Type: {
      id: 'p-type',
      name: 'Type',
      type: 'select',
      select: {
        options: [
          opt('lv-annual', 'Annual leave', 'blue'),
          opt('lv-sick', 'Sick leave', 'red'),
          opt('lv-holiday', 'Company holiday', 'green'),
          opt('lv-outing', 'Outing', 'brown'),
        ],
      },
    },
    'Half day': { id: 'p-half', name: 'Half day', type: 'checkbox', checkbox: {} },
    Person: { id: 'p-person', name: 'Person', type: 'people', people: {} },
  };
}

function otSchema(): J {
  return {
    Name: { id: 'title', name: 'Name', type: 'title', title: {} },
    Date: { id: 'p-date', name: 'Date', type: 'date', date: {} },
    Hours: { id: 'p-hours', name: 'Hours', type: 'number', number: {} },
    Task: {
      id: 'p-task',
      name: 'Task',
      type: 'relation',
      relation: { data_source_id: FAKE_IDS.tasksDs },
    },
  };
}

const ymd = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
/** The weekday before `d` (local). */
function prevWeekday(d: Date): Date {
  const x = new Date(d.getFullYear(), d.getMonth(), d.getDate() - 1);
  while (x.getDay() === 0 || x.getDay() === 6) x.setDate(x.getDate() - 1);
  return x;
}

export interface FakeNotion {
  fetch: NotionFetch;
  /** Every request seen, as "METHOD path". */
  calls: string[];
  pages: Map<string, J>;
  /** Simulate an edit made in Notion itself. */
  touch(pageId: string, props: J): void;
  /** Adds a page to a data source (tests). */
  addPage(dsId: string, props: J): J;
  /** Token the fake accepts. */
  token: string;
  /** Where page-body images live (the HTTP server sets its own `/files/`). */
  filesBase: string;
  /** Bytes of a page-body image by file name (`null`: not found). */
  file(name: string): { type: string; bytes: Uint8Array } | null;
  /** Adds a picture to the end of the page of the task with this title, as an upload in Notion does. */
  addPicture(title: string, name: string, type: string, bytes: Uint8Array): void;
  /** Someone adds a block to the text of a task. */
  writeBody(pageId: string, by: string, at: string): void;
}

/** Block ids of the images in every fake page body. */
export const FAKE_IMAGE_BLOCKS = {
  png: 'eeeeeeee-0000-4000-8000-000000000001',
  svg: 'eeeeeeee-0000-4000-8000-000000000002',
};

export function createFakeNotion(
  opts: { token?: string; rateLimitOnce?: boolean; today?: Date } = {},
): FakeNotion {
  const token = opts.token ?? 'secret_fake_notion_token';
  const calls: string[] = [];
  const pages = new Map<string, J>();
  const comments = new Map<string, J[]>();
  /** Page id → the blocks of its text (tests of who changed it and when). */
  const bodies = new Map<string, J[]>();
  const sources: Record<string, { title: string; schema: J }> = {
    [FAKE_IDS.tasksDs]: { title: 'Tasks', schema: tasksSchema() },
    [FAKE_IDS.projectsDs]: { title: 'Projects', schema: projectsSchema() },
    [FAKE_IDS.leaveDs]: { title: 'Leave', schema: leaveSchema() },
    [FAKE_IDS.otDs]: { title: 'OT', schema: otSchema() },
    [FAKE_IDS.sprintsDs]: { title: 'Sprints', schema: sprintsSchema() },
  };
  const limited = new Set<string>();
  /** Pictures added later: markdown by task title. */
  const pictures = new Map<string, string>();
  let pictureBlock = 0x100;
  // Page-body images: a real 1×1 PNG, and an SVG that must never be shown.
  const files: Record<string, { type: string; bytes: Uint8Array }> = {
    'ev.png': {
      type: 'image/png',
      bytes: Uint8Array.from(
        atob(
          'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
        ),
        (c) => c.charCodeAt(0),
      ),
    },
    'evil.svg': {
      type: 'image/png',
      bytes: new TextEncoder().encode(
        '<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>',
      ),
    },
  };
  const self = { filesBase: 'https://prod-files-secure.s3.us-west-2.amazonaws.com/fake/' };
  const image = (alt: string, name: string, block: string) =>
    `![${alt}](${self.filesBase}${name}?X-Amz-Expires=3600&X-Amz-Signature=fake#notion_record=block.${block}.fake)`;
  let clock = Date.parse('2026-12-01T09:00:00.000Z');
  let seq = 0;
  let uniq = 140;
  const tick = () => new Date((clock += 60_000)).toISOString();
  const newId = () => {
    seq += 1;
    const hex = seq.toString(16).padStart(12, '0');
    return `cccccccc-0000-4000-8000-${hex}`;
  };

  function findProp(dsId: string, key: string): [string, J] | null {
    for (const [name, p] of Object.entries(sources[dsId]!.schema))
      if (p.id === key || name === key) return [name, p];
    return null;
  }

  /** Encoded property value (request) → stored page property (response shape). */
  function store(dsId: string, schemaProp: J, value: J): J {
    const t = schemaProp.type as string;
    const base = { id: schemaProp.id, type: t };
    const v = value[t];
    switch (t) {
      case 'title':
      case 'rich_text':
        return {
          ...base,
          [t]: (v as J[]).map((x) => ({ ...x, plain_text: x.text?.content ?? x.plain_text ?? '' })),
        };
      case 'status':
      case 'select': {
        if (!v) return { ...base, [t]: null };
        const options = (schemaProp[t].options as J[]) ?? [];
        const o = options.find((x) => x.id === v.id || x.name === v.name);
        if (!o) throw Object.assign(new Error('bad option'), { status: 400 });
        return { ...base, [t]: o };
      }
      case 'people':
        return {
          ...base,
          people: (v as J[]).map((u) => ({
            object: 'user',
            id: u.id,
            name: USERS[u.id] ?? 'Someone',
          })),
        };
      case 'relation':
        return { ...base, relation: v, has_more: false };
      default:
        void dsId;
        return { ...base, [t]: v };
    }
  }

  function makePage(dsId: string, props: J, created = tick()): J {
    const id = newId();
    const properties: J = {};
    for (const [name, sp] of Object.entries(sources[dsId]!.schema)) {
      const t = sp.type as string;
      const empty: J = {
        title: [],
        rich_text: [],
        status: null,
        select: null,
        people: [],
        date: null,
        relation: [],
        number: null,
        checkbox: false,
      };
      if (t === 'unique_id')
        properties[name] = { id: sp.id, type: t, unique_id: { prefix: 'DEV', number: ++uniq } };
      else if (t === 'formula')
        properties[name] = { id: sp.id, type: t, formula: { type: 'number', number: 3 } };
      else properties[name] = { id: sp.id, type: t, [t]: empty[t] ?? null };
    }
    const page: J = {
      object: 'page',
      id,
      url: `https://www.notion.so/fake-${id.replace(/-/g, '')}`,
      created_time: created,
      last_edited_time: created,
      in_trash: false,
      archived: false,
      parent: { type: 'data_source_id', data_source_id: dsId },
      properties,
    };
    pages.set(id, page);
    apply(page, props);
    page.last_edited_time = created;
    return page;
  }

  function apply(page: J, props: J) {
    const dsId = page.parent.data_source_id as string;
    for (const [key, value] of Object.entries(props)) {
      const found = findProp(dsId, key);
      if (!found) throw Object.assign(new Error(`unknown property ${key}`), { status: 400 });
      const [name, sp] = found;
      if (!(sp.type in (value as J)))
        throw Object.assign(new Error(`${name} expects ${sp.type}`), { status: 400 });
      page.properties[name] = store(dsId, sp, value as J);
    }
    page.last_edited_time = tick();
  }

  // Seed data.
  const pAuth = makePage(FAKE_IDS.projectsDs, {
    Name: { title: rt('Customer Portal') },
    Code: { rich_text: rt('CP-01') },
  });
  const pInt = makePage(FAKE_IDS.projectsDs, {
    Name: { title: rt('Internal Tools') },
    Code: { rich_text: rt('IT-07') },
  });
  // Sprint 103 started 3 days before "today"; 102 two weeks before that.
  const now0 = opts.today ?? new Date();
  const dayStr = (n: number) =>
    ymd(new Date(now0.getFullYear(), now0.getMonth(), now0.getDate() + n));
  const sNow = makePage(FAKE_IDS.sprintsDs, {
    'Sprint name': { title: rt('Sprint 103') },
    Dates: { date: { start: dayStr(-3), end: dayStr(10) } },
    'Sprint status': { status: { id: 'sp-current' } },
  });
  const sOld = makePage(FAKE_IDS.sprintsDs, {
    'Sprint name': { title: rt('Sprint 102') },
    Dates: { date: { start: dayStr(-17), end: dayStr(-4) } },
    'Sprint status': { status: { id: 'sp-past' } },
  });
  // Sprint board view: ready + current sprint → "Refactor auth middleware" and "Add export to CSV".
  const sprintOf: Record<string, [J, boolean]> = {
    'Refactor auth middleware': [sNow, true],
    'Fix login redirect loop': [sOld, true],
    'Add export to CSV': [sNow, true],
    'Upgrade Node to 24': [sNow, false],
  };
  const seedTask = (title: string, status: string, due: string | null, proj: J, diff: string) =>
    makePage(FAKE_IDS.tasksDs, {
      'Ready to Work?': { checkbox: sprintOf[title]![1] },
      Sprint: { relation: [{ id: sprintOf[title]![0].id }] },
      Name: { title: rt(title) },
      Status: { status: { id: status } },
      Assignee: { people: [{ id: FAKE_IDS.me }] },
      Due: { date: due ? { start: due, end: null } : null },
      Project: { relation: [{ id: proj.id }] },
      Difficulty: { select: { id: `df-${diff}` } },
    });
  const t1 = seedTask('Refactor auth middleware', 'st-doing', '2026-12-05', pAuth, '3');
  seedTask('Fix login redirect loop', 'st-todo', '2026-12-08', pAuth, '2');
  const t3 = seedTask('Add export to CSV', 'st-review', '2026-12-10', pInt, '4');
  seedTask('Upgrade Node to 24', 'st-done', null, pInt, '1');
  // Leave / OT relative to "today": sick leave on the previous weekday, 2 h OT on the one before.
  const today = opts.today ?? new Date();
  const sick = prevWeekday(today);
  const otDay = prevWeekday(sick);
  makePage(FAKE_IDS.leaveDs, {
    Name: { title: rt('ลาป่วย') },
    Date: { date: { start: ymd(sick), end: null } },
    Type: { select: { id: 'lv-sick' } },
    Person: { people: [{ id: FAKE_IDS.me }] },
  });
  makePage(FAKE_IDS.otDs, {
    Name: { title: rt('Release night') },
    Date: { date: { start: ymd(otDay), end: null } },
    Hours: { number: 2 },
    Task: { relation: [{ id: t3.id }] },
  });

  comments.set(t1.id, [
    {
      object: 'comment',
      id: newId(),
      created_time: tick(),
      created_by: { object: 'user', id: FAKE_IDS.me },
      display_name: { type: 'user', resolved_name: 'Alex' },
      rich_text: rt('Remember to check the refresh token too'),
    },
  ]);

  const json = (status: number, body: unknown, headers: Record<string, string> = {}) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { 'content-type': 'application/json', ...headers },
    });
  const err = (status: number, code: string, message: string, headers?: Record<string, string>) =>
    json(status, { object: 'error', status, code, message }, headers);

  function queryPages(dsId: string, body: J) {
    let list = [...pages.values()].filter((p) => p.parent.data_source_id === dsId && !p.in_trash);
    const f = body.filter as J | undefined;
    if (f?.timestamp === 'last_edited_time' && f.last_edited_time?.on_or_after) {
      const since = Date.parse(f.last_edited_time.on_or_after as string);
      list = list.filter((p) => Date.parse(p.last_edited_time as string) >= since);
    }
    list.sort((a, b) => (a.created_time < b.created_time ? -1 : 1));
    const size = Math.min(Number(body.page_size ?? 100), 100);
    const start = body.start_cursor ? Number(body.start_cursor) : 0;
    const slice = list.slice(start, start + size);
    const more = start + size < list.length;
    return {
      object: 'list',
      results: slice,
      has_more: more,
      next_cursor: more ? String(start + size) : null,
    };
  }

  const fetch: NotionFetch = async (input, init) => {
    const url = new URL(String(input));
    const path = url.pathname.replace(/^\/v1\//, '');
    const method = (init?.method ?? 'GET').toUpperCase();
    calls.push(`${method} ${path}`);
    const headers = new Headers(init?.headers as ConstructorParameters<typeof Headers>[0]);
    if (headers.get('authorization') !== `Bearer ${token}`)
      return err(401, 'unauthorized', 'API token is invalid.');
    const body: J = init?.body ? JSON.parse(String(init.body)) : {};
    try {
      let m: RegExpMatchArray | null;
      if (method === 'GET' && path === 'users/me')
        return json(200, { object: 'user', id: FAKE_IDS.bot, type: 'bot', name: 'DevHub (fake)' });
      if (method === 'POST' && path === 'search') {
        const q = String(body.query ?? '').toLowerCase();
        return json(200, {
          object: 'list',
          has_more: false,
          next_cursor: null,
          results: Object.entries(sources)
            .filter(([, s]) => !q || s.title.toLowerCase().includes(q))
            .map(([id, s]) => ({
              object: 'data_source',
              id,
              title: rt(s.title),
              url: `https://www.notion.so/fake-${id}`,
            })),
        });
      }
      if ((m = path.match(/^data_sources\/([^/]+)$/)) && method === 'GET') {
        const s = sources[m[1]!];
        if (!s) return err(404, 'object_not_found', 'Could not find data source.');
        return json(200, {
          object: 'data_source',
          id: m[1],
          title: rt(s.title),
          properties: s.schema,
        });
      }
      if ((m = path.match(/^data_sources\/([^/]+)\/query$/)) && method === 'POST') {
        const id = m[1]!;
        if (!sources[id]) return err(404, 'object_not_found', 'Could not find data source.');
        if ((opts.rateLimitOnce ?? true) && !limited.has(id)) {
          limited.add(id);
          return err(429, 'rate_limited', 'Rate limited', { 'retry-after': '0' });
        }
        return json(200, queryPages(id, body));
      }
      if ((m = path.match(/^pages\/([^/]+)\/markdown$/)) && method === 'GET') {
        const p = pages.get(m[1]!);
        if (!p) return err(404, 'object_not_found', 'Could not find page.');
        const title = (p.properties.Name?.title as J[] | undefined)?.[0]?.plain_text ?? '';
        return json(200, {
          object: 'page_markdown',
          id: p.id,
          markdown: `## Background\n- \`${title}\` must be complete — \`lib/modules/demo/controller.dart:57-60\`\n\t- sub-detail **important**\n## Scope\n1. Write the code\n2. Write tests\n## Acceptance Criteria\n- [ ] All tests pass\n- [x] Reviewed\n\n<script>alert(1)</script>\n### Evidence\n${image('Evidence TC-01', 'ev.png', FAKE_IMAGE_BLOCKS.png)}\n${image('svg', 'evil.svg', FAKE_IMAGE_BLOCKS.svg)}\n![tracker](https://tracker.example/pixel.png)${pictures.get(title) ?? ''}`,
          truncated: false,
          unknown_block_ids: [],
        });
      }
      if ((m = path.match(/^pages\/([^/]+)$/))) {
        const p = pages.get(m[1]!);
        if (!p) return err(404, 'object_not_found', 'Could not find page.');
        if (method === 'GET') return json(200, p);
        if (method === 'PATCH') {
          apply(p, (body.properties as J) ?? {});
          return json(200, p);
        }
      }
      if ((m = path.match(/^blocks\/([^/]+)\/children$/)) && method === 'GET')
        return json(200, {
          object: 'list',
          results: bodies.get(m[1]!) ?? [],
          has_more: false,
          next_cursor: null,
        });
      // Every block is on the first task ("Refactor auth middleware").
      if ((m = path.match(/^blocks\/([^/]+)$/)) && method === 'GET') {
        if (!Object.values(FAKE_IMAGE_BLOCKS).includes(m[1]! as never))
          return err(404, 'object_not_found', 'Could not find block.');
        return json(200, {
          object: 'block',
          id: m[1],
          type: 'image',
          parent: { type: 'page_id', page_id: t1.id },
        });
      }
      if (method === 'POST' && path === 'pages') {
        const dsId = body.parent?.data_source_id as string | undefined;
        if (!dsId || !sources[dsId]) return err(404, 'object_not_found', 'Could not find parent.');
        return json(200, makePage(dsId, (body.properties as J) ?? {}, tick()));
      }
      if (path === 'comments' && method === 'GET') {
        const id = url.searchParams.get('block_id') ?? '';
        return json(200, {
          object: 'list',
          results: comments.get(id) ?? [],
          has_more: false,
          next_cursor: null,
        });
      }
      if (path === 'comments' && method === 'POST') {
        const id = body.parent?.page_id as string;
        if (!pages.has(id)) return err(404, 'object_not_found', 'Could not find page.');
        const c = {
          object: 'comment',
          id: newId(),
          created_time: tick(),
          created_by: { object: 'user', id: FAKE_IDS.bot },
          display_name: { type: 'integration', resolved_name: 'DevHub' },
          rich_text: (body.rich_text as J[]).map((x) => ({ ...x, plain_text: x.text.content })),
        };
        comments.set(id, [...(comments.get(id) ?? []), c]);
        return json(200, c);
      }
      return err(400, 'invalid_request_url', `fake: ${method} ${path} not implemented`);
    } catch (e) {
      const status = (e as { status?: number }).status ?? 500;
      return err(
        status,
        status === 400 ? 'validation_error' : 'internal_server_error',
        String((e as Error).message),
      );
    }
  };

  return {
    fetch,
    calls,
    pages,
    token,
    get filesBase() {
      return self.filesBase;
    },
    set filesBase(v: string) {
      self.filesBase = v;
    },
    file: (name: string) => files[name] ?? null,
    addPicture(title: string, name: string, type: string, bytes: Uint8Array) {
      files[name] = { type, bytes };
      const block = `eeeeeeee-0000-4000-8000-${(++pictureBlock).toString(16).padStart(12, '0')}`;
      pictures.set(title, `${pictures.get(title) ?? ''}\n${image(name, name, block)}`);
    },
    writeBody(pageId: string, by: string, at: string) {
      const p = pages.get(pageId);
      if (!p) return;
      const user = { object: 'user', id: by };
      const block = {
        object: 'block',
        id: newId(),
        type: 'paragraph',
        has_children: false,
        created_time: at,
        created_by: user,
        last_edited_time: at,
        last_edited_by: user,
      };
      bodies.set(pageId, [...(bodies.get(pageId) ?? []), block]);
      const now = tick();
      p.last_edited_time = at > now ? at : now;
    },
    /** Adds a page to a data source (tests). */
    addPage: (dsId: string, props: J) => makePage(dsId, props),
    touch(pageId, props) {
      const p = pages.get(pageId);
      if (p) apply(p, props);
    },
  };
}
