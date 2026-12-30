import { useEffect, useState, type ReactNode } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { useMutation, useQuery } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import {
  PAGES,
  propText,
  relativeTime,
  t,
  type PropValue,
  type Task,
  type TaskBoard,
} from '@devhub/shared';
import { Button, Icon, Input, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { useClaude } from '../claude/store';
import { fields, isDone, isLocked, knownPeople, safeNotionUrl, statusMeta } from './model';
import { PropEditor } from './PropEditor';
import { editProp, tk } from './queries';
import { TaskRelated } from './links';
import { Markdown } from './markdown';
import { openExternal } from '../../lib/external';
import { useGoto } from '../../lib/goto';
import { ck } from '../claude/Sidebar';

const CLAUDE_PATH = PAGES.find((p) => p.id === 'claude')!.path;

function Content({ pageId }: { pageId: string }) {
  const q = useQuery({
    queryKey: ['tasks', 'content', pageId],
    queryFn: () => api.tasks.content(pageId),
    staleTime: 60_000,
  });
  if (q.isLoading) return <Spinner />;
  if (q.error) return <p className="status-bad">{errMsg(q.error)}</p>;
  const text = q.data?.markdown.trim();
  // Untrusted Notion content: built as React text nodes, never as HTML.
  return text ? (
    <div className="task-body" data-testid="task-content">
      <Markdown text={text} pageId={pageId} />
      {q.data?.truncated && (
        <p className="muted">
          {t(
            '… (shortened — open in Notion to see everything)',
            '… (ตัดให้สั้นลง เปิดใน Notion เพื่อดูทั้งหมด)',
          )}
        </p>
      )}
    </div>
  ) : (
    <p className="muted">{t('This page has no content yet', 'หน้านี้ยังไม่มีเนื้อหา')}</p>
  );
}

/** Notion-like glyph per property type. */
const TYPE_ICON: Record<string, string> = {
  title: 'Aa',
  rich_text: '≡',
  number: '#',
  select: '◉',
  multi_select: '☰',
  status: '◌',
  date: '▦',
  people: '◍',
  checkbox: '☑',
  url: '⌁',
  email: '@',
  phone_number: '☏',
  relation: '↗',
  rollup: '⌕',
  formula: 'Σ',
  unique_id: '№',
  created_time: '◷',
  last_edited_time: '◷',
  created_by: '◍',
  last_edited_by: '◍',
  files: '⎘',
  button: '▸',
};
const SYSTEM_TYPES = ['created_time', 'created_by', 'last_edited_time', 'last_edited_by'];

function isEmpty(v: PropValue | undefined): boolean {
  if (!v) return true;
  if (v.type === 'checkbox') return false;
  if (v.type === 'number') return v.number === null;
  return !propText(v);
}

function Comments({ pageId, locked }: { pageId: string; locked: boolean }) {
  const key = ['tasks', 'comments', pageId];
  const q = useQuery({ queryKey: key, queryFn: () => api.tasks.comments(pageId) });
  const [text, setText] = useState('');
  const add = useMutation({
    mutationFn: (t: string) => api.tasks.addComment(pageId, t),
    onSuccess: (list) => {
      queryClient.setQueryData(key, list);
      setText('');
    },
    onError: (e) => toast(errMsg(e), 'bad', 4000),
  });
  return (
    <div data-testid="task-comments">
      {q.isLoading && <Spinner />}
      {q.error && <p className="status-bad">{errMsg(q.error)}</p>}
      {q.data?.map((c) => (
        <div key={c.id} className="cmt">
          <div className="muted" style={{ fontSize: 'var(--fs-xs)' }}>
            <b style={{ color: 'var(--text)' }}>{c.author}</b> ·{' '}
            {relativeTime(Math.floor(Date.parse(c.createdAt) / 1000))}
          </div>
          <div className="cmt-t">{c.text}</div>
        </div>
      ))}
      {q.data && !q.data.length && (
        <p className="muted">{t('No comments yet', 'ยังไม่มีความคิดเห็น')}</p>
      )}
      <form
        className="row"
        hidden={locked}
        style={{ marginTop: 8 }}
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) add.mutate(text.trim());
        }}
      >
        <Input
          aria-label={t('Write a comment', 'เขียนความคิดเห็น')}
          placeholder={t('Write a comment…', 'เขียนความคิดเห็น…')}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <Button type="submit" size="sm" disabled={add.isPending || !text.trim()}>
          {t('Send', 'ส่ง')}
        </Button>
      </form>
    </div>
  );
}

export function StartTask({
  task,
  board,
  onStarted,
}: {
  task: Task;
  board: TaskBoard;
  onStarted?: () => void;
}) {
  const projects = useQuery({ queryKey: ['claude', 'projects'], queryFn: api.claude.projects });
  const lastProject = useClaude((s) => s.projectId);
  const link = board.links.find((l) => l.pageId === task.id);
  const [pid, setPid] = useState<number | null>(null);
  const navigate = useNavigate();
  const chosen = pid ?? link?.claudeProjectId ?? lastProject ?? projects.data?.[0]?.id ?? null;
  const project = projects.data?.find((p) => p.id === chosen);
  // One session per task: go on in it, unless its file is gone or the user wants a fresh one.
  const goto = useGoto();
  const [fresh, setFresh] = useState(false);
  const linked = link?.sessionId && link.claudeProjectId ? link : null;
  const sessions = useQuery({
    queryKey: ck.sessions(linked?.claudeProjectId ?? 0),
    queryFn: () => api.claude.sessions(linked!.claudeProjectId!),
    enabled: !!linked,
  });
  const gone = !!sessions.data && !sessions.data.some((s) => s.id === linked?.sessionId);
  const start = useMutation({
    mutationFn: () => api.tasks.start(task.id, chosen!),
    onSuccess: (r) => {
      // The Claude page picks the run up from the core on mount.
      useClaude.setState({ projectId: chosen, sessionId: null, runId: r.run.id });
      toast(
        r.branch
          ? t(
              `Created branch ${r.branch} · Claude session opened`,
              `สร้าง branch ${r.branch} · เปิด Claude session แล้ว`,
            )
          : t('Claude session opened', 'เปิด Claude session แล้ว'),
        'ok',
        3000,
      );
      if (r.note) toast(r.note, 'warn', 6000);
      void queryClient.invalidateQueries({ queryKey: tk.board });
      onStarted?.();
      void navigate({ to: CLAUDE_PATH });
    },
    onError: (e) => toast(errMsg(e), 'bad', 5000),
  });
  if (projects.data && !projects.data.length)
    return (
      <p className="hint">
        {t(
          'Add a project folder on the Claude page first, then you can start tasks from here',
          'เพิ่มโฟลเดอร์โปรเจกต์ในหน้า Claude ก่อน แล้วจึงเริ่มงานจากที่นี่ได้',
        )}
      </p>
    );
  const hint = (text: ReactNode) => (
    <div className="muted" style={{ fontSize: 'var(--fs-sm)', marginBottom: 6 }}>
      {text}
    </div>
  );
  if (linked && !gone && !fresh)
    return (
      <>
        {hint(
          t(
            'This task already has a Claude session, which knows what was done so far',
            'task นี้มี Claude session อยู่แล้ว และรู้ว่าทำอะไรไปถึงไหน',
          ),
        )}
        <div className="row" style={{ gap: 8, flexWrap: 'wrap' }}>
          <Button
            variant="primary"
            size="sm"
            onClick={() => goto.session(linked.claudeProjectId!, linked.sessionId!)}
          >
            <Icon name="play" size={12} />
            {t('Continue this task', 'ทำ task นี้ต่อ')}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setFresh(true)}>
            {t('Start over in a new session', 'เริ่มใหม่ใน session ใหม่')}
          </Button>
        </div>
      </>
    );
  return (
    <>
      {hint(
        project?.rules ? (
          t(
            "Sets the status to In progress · opens a Claude session that follows this project's own steps (CLAUDE.md), its branch rules too",
            'เปลี่ยนสถานะเป็น In progress · เปิด Claude session ที่ทำตามขั้นตอนของโปรเจกต์เอง (CLAUDE.md) รวมถึงกฎการสร้าง branch',
          )
        ) : (
          <>
            {t('Creates branch ', 'สร้าง branch ')}
            <span className="mono">feature/&lt;ID&gt;-…</span>
            {t(
              ' · sets the status to In progress · opens a Claude session for the task',
              ' · เปลี่ยนสถานะเป็น In progress · เปิด Claude session ของงานนี้',
            )}
          </>
        ),
      )}
      <div className="row" style={{ gap: 8, flexWrap: 'wrap' }}>
        <select
          className="input"
          aria-label={t('Project folder', 'โฟลเดอร์โปรเจกต์')}
          style={{ width: 'auto', minWidth: 160 }}
          value={chosen ?? ''}
          onChange={(e) => setPid(Number(e.target.value))}
        >
          {projects.data?.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <Button
          variant="primary"
          size="sm"
          disabled={!chosen || start.isPending}
          onClick={() => start.mutate()}
        >
          <Icon name="play" size={12} />
          {t('Start this task', 'เริ่มทำ task นี้')}
        </Button>
        {link?.branch && <span className="muted mono">{link.branch}</span>}
      </div>
    </>
  );
}

/** Copies the task ID, like the button Notion shows on that row. */
function CopyId({ text }: { text: string }) {
  if (!text) return null;
  const label = t('Copy task ID', 'คัดลอกรหัสงาน');
  return (
    <button
      type="button"
      className="prop-copy"
      aria-label={label}
      title={label}
      onClick={() =>
        void navigator.clipboard.writeText(text).then(
          () => toast(t(`${text} copied`, `คัดลอก ${text} แล้ว`), 'ok'),
          () => toast(t('Could not copy', 'คัดลอกไม่ได้'), 'bad'),
        )
      }
    >
      <Icon name="copy" size={15} />
    </button>
  );
}

export function TaskDrawer({
  board,
  taskId,
  onClose,
}: {
  board: TaskBoard;
  taskId: string | null;
  onClose: () => void;
}) {
  const task = board.tasks.find((t) => t.id === taskId) ?? null;
  const [more, setMore] = useState(false);
  useEffect(() => setMore(false), [taskId]);
  const m = board.mapping!;
  const locked = !!task && isLocked(board, task);
  const f = task ? fields(task, m, board.projects) : null;
  const people = knownPeople(board.tasks);
  const url = task ? safeNotionUrl(task.url) : null;
  const done = task && isDone(statusMeta(board), f?.status?.id);
  // Titles for relation values: projects, related pages (sprints) and other tasks.
  const titles = new Map<string, string>();
  for (const t of board.tasks) titles.set(t.id, t.title);
  for (const t of board.related) titles.set(t.id, t.title);
  for (const p of board.projects) titles.set(p.id, p.title);
  // Mapped roles first, then the rest; system fields (created/edited) last.
  const order = [
    m.tasks.taskId,
    m.tasks.status,
    m.tasks.assignee,
    m.tasks.project,
    m.tasks.due,
    m.tasks.difficulty,
  ].filter((x): x is string => !!x);
  const rank = (p: { id: string; type: string }) => {
    const i = order.indexOf(p.id);
    if (i >= 0) return i;
    return SYSTEM_TYPES.includes(p.type) ? 200 : 100;
  };
  const props = board.schema
    .filter((p) => p.id !== m.tasks.title)
    .map((p, i) => ({ p, i }))
    .sort((a, b) => rank(a.p) - rank(b.p) || a.i - b.i)
    .map(({ p }) => p);
  const shown = task ? props.filter((p) => order.includes(p.id) || !isEmpty(task.props[p.id])) : [];
  const hidden = task ? props.filter((p) => !shown.includes(p)) : [];

  const row = (p: (typeof props)[number]) => (
    <div className="prop" key={p.id}>
      <span className="prop-k" title={p.name}>
        <span className="prop-i" aria-hidden>
          {TYPE_ICON[p.type] ?? '•'}
        </span>
        {p.name}
      </span>
      <div className="prop-v">
        <fieldset className="prop-lock" disabled={locked}>
          <PropEditor
            meta={p}
            value={task!.props[p.id]}
            board={board}
            people={people}
            titles={titles}
            onSave={(v) => void editProp(task!.id, p.id, v)}
          />
        </fieldset>
        {p.id === m.tasks.taskId && <CopyId text={propText(task!.props[p.id])} />}
      </div>
    </div>
  );

  return (
    <Dialog.Root open={!!task} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className="drawer" aria-describedby={undefined} data-testid="task-drawer">
          {task && f && (
            <>
              <div className="row between drawer-top">
                <span className="muted" style={{ fontSize: 'var(--fs-sm)' }}>
                  {f.projectLabel || 'Task'}
                </span>
                <div className="row" style={{ gap: 4 }}>
                  {url && (
                    <a
                      className="btn ghost sm"
                      href={url}
                      target="_blank"
                      rel="noreferrer noopener"
                      onClick={(e) => openExternal(e, url)}
                      data-testid="open-in-notion"
                    >
                      <Icon name="link" size={12} />
                      {t('Open in Notion', 'เปิดใน Notion')}
                    </a>
                  )}
                  <Dialog.Close className="btn ghost sm" aria-label={t('Close', 'ปิด')}>
                    ✕
                  </Dialog.Close>
                </div>
              </div>
              <Dialog.Title className="sr-only">{task.title}</Dialog.Title>
              <div className="drawer-title">
                <fieldset className="prop-lock" disabled={locked}>
                  <PropEditor
                    meta={
                      board.schema.find((p) => p.id === m.tasks.title) ?? {
                        id: m.tasks.title,
                        name: t('Title', 'ชื่องาน'),
                        type: 'title',
                      }
                    }
                    value={task.props[m.tasks.title]}
                    board={board}
                    people={people}
                    onSave={(v) => void editProp(task.id, m.tasks.title, v)}
                  />
                </fieldset>
              </div>
              {locked && (
                <p className="hint" data-testid="task-locked">
                  {t(
                    'Only your lead changes tasks in this status, so DevHub leaves this one as it is.',
                    'สถานะนี้หัวหน้าปรับได้คนเดียว DevHub จึงไม่แก้ task นี้',
                  )}
                </p>
              )}
              <div className="props">
                {shown.map(row)}
                {more && hidden.map(row)}
              </div>
              {hidden.length > 0 && (
                <button className="props-more" onClick={() => setMore(!more)}>
                  {more
                    ? t('⌃ Hide empty properties', '⌃ ซ่อน property ที่ว่าง')
                    : t(
                        `⌄ ${hidden.length} more empty properties`,
                        `⌄ อีก ${hidden.length} property (ว่าง)`,
                      )}
                </button>
              )}
              <TaskRelated task={task} board={board} />
              {!done && !locked && (
                <div className="card start-box">
                  <StartTask task={task} board={board} onStarted={onClose} />
                </div>
              )}
              <div className="drawer-sec">
                <Content pageId={task.id} />
              </div>
              <div className="drawer-sec">
                <div className="drawer-h">{t('Comments', 'ความคิดเห็น')}</div>
                <Comments pageId={task.id} locked={locked} />
              </div>
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
