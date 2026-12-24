import { useDeferredValue, useEffect, useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { passesFilter, relativeTime, t, withPerson } from '@devhub/shared';
import { Button, EmptyState, Icon, Input, Segmented, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { qk, queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { FilterBar, useActiveFilter } from './FilterBar';
import { MappingSetup } from './MappingSetup';
import { matches, statusMeta, withTask } from './model';
import { ToConnections } from '../../pages/ToConnections';
import { syncNow, tk, useBoard, usePolling } from './queries';
import { TaskDrawer } from './TaskDrawer';
import { BoardView, CalendarView, TableView } from './Views';
import './tasks.css';
import { useNav } from '../../lib/goto';
import { usePersonOn } from '../../stores/person';

type View = 'board' | 'table' | 'calendar';
const VIEW_KEY = 'devhub.tasks.view';

function NewTask({ statusId, onDone }: { statusId: string | null; onDone: () => void }) {
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  return (
    <form
      className="row new-task"
      onSubmit={(e) => {
        e.preventDefault();
        if (!title.trim()) return;
        setBusy(true);
        api.tasks
          .create(title.trim(), statusId)
          .then((task) => {
            const b = queryClient.getQueryData<Parameters<typeof withTask>[0]>(tk.board);
            if (b) queryClient.setQueryData(tk.board, withTask(b, task));
            toast(t('Task created in Notion', 'สร้าง task ใน Notion แล้ว'));
            onDone();
          })
          .catch((err) => toast(errMsg(err), 'bad', 4000))
          .finally(() => setBusy(false));
      }}
    >
      <Input
        autoFocus
        aria-label={t('New task title', 'ชื่อ task ใหม่')}
        placeholder={t('New task title, then press Enter', 'ชื่อ task ใหม่ แล้วกด Enter')}
        value={title}
        onChange={(e) => setTitle(e.target.value)}
        onKeyDown={(e) => e.key === 'Escape' && onDone()}
      />
      <Button type="submit" size="sm" variant="primary" disabled={busy || !title.trim()}>
        {t('Create', 'สร้าง')}
      </Button>
      <Button type="button" size="sm" variant="ghost" onClick={onDone}>
        {t('Cancel', 'ยกเลิก')}
      </Button>
    </form>
  );
}

export default function TasksPage() {
  const conns = useQuery({ queryKey: qk.connections, queryFn: api.connections });
  const notionOn = conns.data?.find((c) => c.id === 'notion')?.state === 'on';
  const board = useBoard();
  const b = board.data;
  usePolling(!!notionOn && !!b?.mapping);
  const [view, setViewState] = useState<View>(
    () => (localStorage.getItem(VIEW_KEY) as View | null) ?? 'board',
  );
  const setView = (v: View) => {
    setViewState(v);
    localStorage.setItem(VIEW_KEY, v);
  };
  const [q, setQ] = useState('');
  // Typing stays smooth while thousands of tasks are searched.
  const search = useDeferredValue(q);
  // Cmd+K and cross-links ask for a drawer through useNav (useGoto().task): take the request,
  // then clear it so coming back later does not reopen the drawer.
  const intent = useNav((st) => st.openTask);
  const [open, setOpen] = useState<string | null>(intent);
  useEffect(() => {
    if (!intent) return;
    setOpen(intent);
    useNav.getState().setOpenTask(null);
  }, [intent]);
  const [adding, setAdding] = useState(false);
  const [editMapping, setEditMapping] = useState(false);
  const saved = useActiveFilter(b);
  const person = usePersonOn('tasks');
  const assignee = b?.mapping?.tasks.assignee;
  const filter = useMemo(() => withPerson(saved, assignee, person), [saved, assignee, person]);
  const tasks = useMemo(() => {
    if (!b) return [];
    const related = new Map(b.related.map((p) => [p.id, p]));
    return b.tasks.filter((t) => passesFilter(t, filter, related) && matches(t, search));
  }, [b, search, filter]);

  let body;
  if (conns.isLoading || board.isLoading) body = <Spinner />;
  else if (!notionOn)
    body = (
      <EmptyState
        icon={<Icon name="tasks" size={22} />}
        title={t('Notion is not connected', 'ยังไม่ได้เชื่อม Notion')}
      >
        <p>
          {t(
            'Paste a Notion integration token on the Connections page, then come back to pick your tasks database',
            'วาง integration token ของ Notion ในหน้า Connections แล้วกลับมาเลือก database ของงาน',
          )}
        </p>
        <ToConnections />
      </EmptyState>
    );
  else if (!b?.mapping || editMapping)
    body = (
      <MappingSetup
        current={b?.mapping ?? null}
        onDone={b?.mapping ? () => setEditMapping(false) : undefined}
      />
    );
  else if (view === 'board')
    body = <BoardView board={{ ...b, filter }} tasks={tasks} onOpen={setOpen} />;
  else if (view === 'table') body = <TableView board={b} tasks={tasks} onOpen={setOpen} />;
  else body = <CalendarView board={b} tasks={tasks} onOpen={setOpen} />;

  const ready = notionOn && b?.mapping && !editMapping;
  const firstStatus = b ? (statusMeta(b)?.options?.[0]?.id ?? null) : null;
  const synced = b?.syncedAt ? relativeTime(Math.floor(Date.parse(b.syncedAt) / 1000)) : null;

  return (
    <div className="page" data-testid="page-tasks">
      {ready && (
        <div className="row between" style={{ marginBottom: 14, flexWrap: 'wrap', gap: 10 }}>
          <div className="row" style={{ gap: 10 }}>
            <Segmented
              label={t('View', 'มุมมอง')}
              value={view}
              onChange={setView}
              options={[
                { value: 'board', label: 'Board' },
                { value: 'table', label: 'Table' },
                { value: 'calendar', label: 'Calendar' },
              ]}
            />
            <Input
              className="task-search"
              aria-label={t('Search tasks', 'ค้นหางาน')}
              placeholder={t('Search…', 'ค้นหา…')}
              value={q}
              onChange={(e) => setQ(e.target.value)}
            />
          </div>
          <div className="row" style={{ gap: 8 }}>
            <span className="muted" data-testid="sync-status">
              {b?.syncing
                ? t('Syncing…', 'กำลัง sync…')
                : synced
                  ? t(`Synced with Notion · ${synced}`, `sync กับ Notion ${synced}`)
                  : t('Never synced', 'ยังไม่เคย sync')}
            </span>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t('Sync now', 'sync ตอนนี้')}
              onClick={() => void syncNow(true)}
            >
              ↻
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setEditMapping(true)}>
              {t('Settings', 'ตั้งค่า')}
            </Button>
            <Button size="sm" variant="primary" onClick={() => setAdding(true)}>
              {t('+ New task', '+ Task ใหม่')}
            </Button>
          </div>
        </div>
      )}
      {ready && b && (
        <FilterBar
          board={b}
          shown={tasks.length}
          replaced={person === undefined ? null : (assignee ?? null)}
        />
      )}
      {/* The error is of the last sync: not while the next one is trying again. */}
      {ready && b?.error && !b.syncing && <div className="banner tasks-error">{b.error}</div>}
      {ready && adding && <NewTask statusId={firstStatus} onDone={() => setAdding(false)} />}
      {body}
      {b?.mapping && <TaskDrawer board={b} taskId={open} onClose={() => setOpen(null)} />}
    </div>
  );
}
