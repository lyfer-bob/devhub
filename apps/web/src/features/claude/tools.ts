// Tool calls in a row are one line in the chat, "Ran 6 commands, read 2 files", as in Claude Code.
import { t, type ChatItem } from '@devhub/shared';

export type ToolItem = Extract<ChatItem, { kind: 'tool' }>;

/** A call that is folded away. Claude's questions stay: their answers are part of the talk. */
export const isFolded = (it: ChatItem | undefined): boolean =>
  it?.kind === 'tool' && it.name !== 'AskUserQuestion';

type Kind = 'edit' | 'write' | 'run' | 'read' | 'search' | 'web' | 'agent' | 'plan' | 'other';

const KIND: Record<string, Kind> = {
  Edit: 'edit',
  MultiEdit: 'edit',
  NotebookEdit: 'edit',
  Write: 'write',
  Bash: 'run',
  PowerShell: 'run',
  Read: 'read',
  Grep: 'search',
  Glob: 'search',
  WebFetch: 'web',
  WebSearch: 'web',
  Task: 'agent',
  Agent: 'agent',
  TodoWrite: 'plan',
};
const kindOf = (name: string): Kind => (Object.hasOwn(KIND, name) ? KIND[name]! : 'other');

const pathOf = (it: ToolItem) => {
  const p = it.input.file_path ?? it.input.notebook_path;
  return typeof p === 'string' ? p : '';
};

/** What `n` calls of one kind did; `file` is the name when it was one file. */
function phrase(kind: Kind, n: number, file: string): string {
  const one = n === 1;
  switch (kind) {
    case 'edit':
      return one ? t(`edited ${file}`, `แก้ ${file}`) : t(`edited ${n} files`, `แก้ ${n} ไฟล์`);
    case 'write':
      return one ? t(`wrote ${file}`, `เขียน ${file}`) : t(`wrote ${n} files`, `เขียน ${n} ไฟล์`);
    case 'read':
      return one ? t(`read ${file}`, `อ่าน ${file}`) : t(`read ${n} files`, `อ่าน ${n} ไฟล์`);
    case 'run':
      return t(one ? 'ran a command' : `ran ${n} commands`, `รัน ${n} คำสั่ง`);
    case 'search':
      return t(one ? 'searched the code' : `searched the code ${n} times`, `ค้นโค้ด ${n} ครั้ง`);
    case 'web':
      return t(one ? 'looked on the web' : `looked on the web ${n} times`, `ดูเว็บ ${n} ครั้ง`);
    case 'agent':
      return t(one ? 'ran an agent' : `ran ${n} agents`, `ใช้ agent ${n} ตัว`);
    case 'plan':
      return t('updated the plan', 'อัปเดตแผนงาน');
    case 'other':
      return t(one ? 'used a tool' : `used ${n} tools`, `ใช้เครื่องมือ ${n} ครั้ง`);
  }
}

const BY_FILE = new Set<Kind>(['edit', 'write', 'read']);

export interface ToolsSummary {
  /** What was done, in the order it began. Empty when nothing was. */
  text: string;
  added: number;
  removed: number;
  failed: number;
  denied: number;
  /** The newest call that is still going on. */
  running: ToolItem | undefined;
}

export function summarize(tools: ToolItem[]): ToolsSummary {
  const done = new Map<Kind, { n: number; files: Set<string> }>();
  const out: ToolsSummary = {
    text: '',
    added: 0,
    removed: 0,
    failed: 0,
    denied: 0,
    running: undefined,
  };
  for (const it of tools) {
    if (it.status === 'running') out.running = it;
    if (it.status === 'denied') out.denied++;
    if (it.status === 'error') out.failed++;
    const kind = kindOf(it.name);
    // A command that failed did run; an edit that failed changed nothing.
    if (it.status !== 'ok' && !(it.status === 'error' && kind === 'run')) continue;
    out.added += it.lines?.[0] ?? 0;
    out.removed += it.lines?.[1] ?? 0;
    const k = done.get(kind) ?? { n: 0, files: new Set() };
    k.n++;
    k.files.add(pathOf(it));
    done.set(kind, k);
  }
  const text = [...done]
    .map(([kind, { n, files }]) =>
      phrase(
        kind,
        BY_FILE.has(kind) ? files.size : n,
        [...files][0]!.split(/[\\/]/).pop() || t('a file', 'ไฟล์'),
      ),
    )
    .join(', ');
  out.text = text.charAt(0).toUpperCase() + text.slice(1);
  return out;
}
