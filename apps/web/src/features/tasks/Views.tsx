import { useMemo, useState } from 'react';
import { dateFormat, t, type Task, type TaskBoard } from '@devhub/shared';
import { Button } from '@devhub/ui';
import {
  columns,
  fields,
  isDone,
  monthGrid,
  notionColor,
  sortTasks,
  statusMeta,
  type SortKey,
  isLocked,
} from './model';
import { editProp } from './queries';

interface ViewProps {
  board: TaskBoard;
  tasks: Task[];
  onOpen: (id: string) => void;
}

function Card({
  board,
  task,
  onOpen,
}: {
  board: TaskBoard;
  task: Task;
  onOpen: (id: string) => void;
}) {
  const f = fields(task, board.mapping!, board.projects);
  const linked = board.links.some((l) => l.pageId === task.id);
  const overdue = f.due && f.due < new Date().toISOString().slice(0, 10);
  return (
    <div
      className="kcard"
      draggable={!isLocked(board, task)}
      role="button"
      tabIndex={0}
      data-testid="task-card"
      onDragStart={(e) => {
        e.dataTransfer.setData('text/x-devhub-task', task.id);
        e.dataTransfer.effectAllowed = 'move';
        e.currentTarget.classList.add('dragging');
      }}
      onDragEnd={(e) => e.currentTarget.classList.remove('dragging')}
      onClick={() => onOpen(task.id)}
      onKeyDown={(e) =>
        (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), onOpen(task.id))
      }
    >
      <div className="top">
        <span className="mono">{f.id}</span>
        {linked && (
          <span title={t('Has a branch / Claude session', 'มี branch / Claude session แล้ว')}>⎇</span>
        )}
        {f.difficulty && (
          <span className="pts" title={t('Difficulty', 'ความยาก')}>
            {t(`Level ${f.difficulty}`, `ยาก ${f.difficulty}`)}
          </span>
        )}
      </div>
      <div className="kt">{task.title}</div>
      {(f.projectLabel || f.due) && (
        <div className="ft">
          {f.projectLabel && <span className="tag">{f.projectLabel}</span>}
          {f.due && (
            <span className={overdue ? 'status-bad' : 'muted'} style={{ fontSize: 'var(--fs-xs)' }}>
              {t('Due', 'ครบ')} {f.due.slice(5).split('-').reverse().join('/')}
            </span>
          )}
        </div>
      )}
    </div>
  );
}

/** Cards drawn per column at a time: without a filter a column can hold thousands. */
const COLUMN_STEP = 100;

export function BoardView({ board, tasks, onOpen }: ViewProps) {
  const cols = columns(board, tasks);
  const meta = statusMeta(board);
  const [over, setOver] = useState<string | null>(null);
  const [limit, setLimit] = useState<Record<string, number>>({});
  return (
    <div
      className="board"
      data-testid="task-board"
      style={{ gridTemplateColumns: `repeat(${cols.length}, minmax(220px, 1fr))` }}
    >
      {cols.map((c) => {
        const key = c.id ?? '__none';
        return (
          <section
            key={key}
            className={`col${over === key ? ' over' : ''}`}
            aria-label={c.name}
            data-testid={`col-${c.name}`}
            onDragOver={(e) => {
              if (!meta || !c.id || board.lockedOptionIds.includes(c.id)) return;
              e.preventDefault();
              setOver(key);
            }}
            onDragLeave={() => setOver((o) => (o === key ? null : o))}
            onDrop={(e) => {
              e.preventDefault();
              setOver(null);
              const id = e.dataTransfer.getData('text/x-devhub-task');
              const opt = meta?.options?.find((o) => o.id === c.id);
              const t = tasks.find((x) => x.id === id);
              if (!meta || !opt || !t) return;
              const cur = t.props[meta.id];
              if (cur && 'option' in cur && cur.option?.id === opt.id) return;
              void editProp(t.id, meta.id, { type: meta.type as 'status', option: opt });
            }}
          >
            <div className="col-h">
              <span className="sdot" style={{ background: c.color }} />
              {c.name}
              <span className="cnt">{c.tasks.length}</span>
            </div>
            {c.tasks.slice(0, limit[key] ?? COLUMN_STEP).map((t) => (
              <Card key={t.id} board={board} task={t} onOpen={onOpen} />
            ))}
            {c.tasks.length > (limit[key] ?? COLUMN_STEP) && (
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  setLimit((l) => ({ ...l, [key]: (l[key] ?? COLUMN_STEP) + COLUMN_STEP }))
                }
              >
                {t(
                  `Show more (${(c.tasks.length - (limit[key] ?? COLUMN_STEP)).toLocaleString()} left)`,
                  `แสดงเพิ่ม (เหลือ ${(c.tasks.length - (limit[key] ?? COLUMN_STEP)).toLocaleString()})`,
                )}
              </Button>
            )}
          </section>
        );
      })}
    </div>
  );
}

const TABLE_CAP = 500;

export function TableView({ board, tasks, onOpen }: ViewProps) {
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: 'due', dir: 1 });
  const m = board.mapping!;
  const sorted = useMemo(
    () => sortTasks(tasks, sort.key, sort.dir, m, board),
    [tasks, sort, m, board],
  );
  const th = (key: SortKey, label: string, right = false) => (
    <th
      className={right ? 'right' : undefined}
      aria-sort={sort.key === key ? (sort.dir === 1 ? 'ascending' : 'descending') : 'none'}
    >
      <button
        className="th-btn"
        onClick={() => setSort((s) => ({ key, dir: s.key === key ? (s.dir === 1 ? -1 : 1) : 1 }))}
      >
        {label}
        {sort.key === key ? (sort.dir === 1 ? ' ↑' : ' ↓') : ''}
      </button>
    </th>
  );
  return (
    <div className="card" style={{ overflow: 'auto' }}>
      <table className="t" data-testid="task-table">
        <thead>
          <tr>
            {th('id', 'Task ID')}
            {th('title', t('Title', 'ชื่อ'))}
            {th('status', t('Status', 'สถานะ'))}
            {th('project', 'Project')}
            {th('due', t('Due', 'ครบกำหนด'))}
            {th('difficulty', t('Difficulty', 'ความยาก'), true)}
          </tr>
        </thead>
        <tbody>
          {sorted.slice(0, TABLE_CAP).map((t) => {
            const f = fields(t, m, board.projects);
            return (
              <tr key={t.id} className="clickable" onClick={() => onOpen(t.id)}>
                <td className="mono">{f.id}</td>
                <td>
                  <button className="link-btn" onClick={() => onOpen(t.id)}>
                    {t.title}
                  </button>
                </td>
                <td>
                  {f.status && (
                    <span className="tag" style={{ color: notionColor(f.status.color) }}>
                      ● {f.status.name}
                    </span>
                  )}
                </td>
                <td>{f.projectLabel}</td>
                <td>{f.due ?? ''}</td>
                <td className="right num">{f.difficulty}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {sorted.length > TABLE_CAP && (
        <p className="hint" style={{ padding: 10 }}>
          {t(
            `Showing ${TABLE_CAP} of ${sorted.length} tasks — use search to narrow down`,
            `แสดง ${TABLE_CAP} จาก ${sorted.length} งาน — ใช้ช่องค้นหาเพื่อกรอง`,
          )}
        </p>
      )}
      {!sorted.length && (
        <p className="muted" style={{ padding: 12 }}>
          {t('No tasks match the filter', 'ไม่มีงานที่ตรงกับตัวกรอง')}
        </p>
      )}
    </div>
  );
}

const TH_MONTHS = [
  'มกราคม',
  'กุมภาพันธ์',
  'มีนาคม',
  'เมษายน',
  'พฤษภาคม',
  'มิถุนายน',
  'กรกฎาคม',
  'สิงหาคม',
  'กันยายน',
  'ตุลาคม',
  'พฤศจิกายน',
  'ธันวาคม',
];
const weekDays = () => t('Mon|Tue|Wed|Thu|Fri|Sat|Sun', 'จ.|อ.|พ.|พฤ.|ศ.|ส.|อา.').split('|');
/** "December 2026" in English, "ธันวาคม 2569" (Buddhist year) in Thai. */
const monthTitle = (y: number, m: number) =>
  t(
    dateFormat({ month: 'long', year: 'numeric' }).format(new Date(y, m, 1)),
    `${TH_MONTHS[m]} ${y + 543}`,
  );

export function CalendarView({ board, tasks, onOpen }: ViewProps) {
  const now = new Date();
  const [ym, setYm] = useState({ y: now.getFullYear(), m: now.getMonth() });
  const days = monthGrid(ym.y, ym.m);
  const meta = statusMeta(board);
  const byDay = useMemo(() => {
    const map = new Map<string, Task[]>();
    for (const t of tasks) {
      const due = fields(t, board.mapping!, board.projects).due;
      if (due) map.set(due, [...(map.get(due) ?? []), t]);
    }
    return map;
  }, [tasks, board]);
  const undated = tasks.filter((t) => !fields(t, board.mapping!, board.projects).due).length;
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const shift = (d: number) =>
    setYm(({ y, m }) => {
      const n = new Date(y, m + d, 1);
      return { y: n.getFullYear(), m: n.getMonth() };
    });
  const inMonth = `${ym.y}-${String(ym.m + 1).padStart(2, '0')}`;
  return (
    <div className="card" data-testid="task-calendar">
      <div className="card-h">
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Previous month', 'เดือนก่อน')}
          onClick={() => shift(-1)}
        >
          ‹
        </Button>
        <b style={{ minWidth: 150, textAlign: 'center' }}>{monthTitle(ym.y, ym.m)}</b>
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Next month', 'เดือนถัดไป')}
          onClick={() => shift(1)}
        >
          ›
        </Button>
        <Button
          size="sm"
          variant="ghost"
          onClick={() => setYm({ y: now.getFullYear(), m: now.getMonth() })}
        >
          {t('Today', 'วันนี้')}
        </Button>
        {undated > 0 && (
          <span className="sub" style={{ marginLeft: 'auto' }}>
            {t(`${undated} without a due date`, `ไม่มีกำหนดส่ง ${undated} งาน`)}
          </span>
        )}
      </div>
      <div className="mcal">
        {weekDays().map((d) => (
          <div key={d} className="mcal-h">
            {d}
          </div>
        ))}
        {days.map((d) => (
          <div
            key={d}
            className={`mcal-d${d.startsWith(inMonth) ? '' : ' out'}${d === today ? ' today' : ''}`}
          >
            <span className="mcal-n">{Number(d.slice(8))}</span>
            {byDay.get(d)?.map((t) => {
              const st = fields(t, board.mapping!, board.projects).status;
              return (
                <button
                  key={t.id}
                  className={`mcal-t${isDone(meta, st?.id) ? ' done' : ''}`}
                  style={{ borderLeftColor: notionColor(st?.color) }}
                  title={t.title}
                  onClick={() => onOpen(t.id)}
                >
                  {t.title}
                </button>
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}
