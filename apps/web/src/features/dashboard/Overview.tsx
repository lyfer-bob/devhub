import { Link } from '@tanstack/react-router';
import { count, PAGES, t, type OverviewResponse, type OverviewTask } from '@devhub/shared';
import { Button, Spinner, Tag } from '@devhub/ui';
import { weekdayLong } from '../calendar/model';
import { openExternal } from '../calendar/queries';
import { errMsg } from '../claude/util';
import { queryClient } from '../../lib/query';
import { personParam, usePerson, usePersonOn } from '../../stores/person';
import { NotMapped, notMapped } from './common';
import { dayShort, monthShort, useOverview, usePeople, usePoints } from './queries';

// Dashboard → Overview: what needs attention today, from data the app already has.

const TIMESHEET_PATH = PAGES.find((p) => p.id === 'timesheet')!.path;

const groupLabel = (g: OverviewTask['group']) =>
  g === 'doing'
    ? t('In progress', 'กำลังทำ')
    : g === 'todo'
      ? t('To do', 'รอทำ')
      : t('Done', 'เสร็จ');
const GROUP_TONE = { doing: 'blue', todo: 'default', done: 'green' } as const;
const UPCOMING_TONE = { holiday: 'blue', leave: 'yellow', half: 'yellow', bd: 'green' } as const;

const dow = (d: string) => weekdayLong(new Date(`${d}T12:00:00`));
const fmt = (n: number) => (Number.isInteger(n) ? String(n) : n.toFixed(1));

function TaskLine({ task, extra }: { task: OverviewTask; extra?: React.ReactNode }) {
  return (
    <div
      className="task-row ov-task"
      role="button"
      tabIndex={0}
      title={t('Open in Notion', 'เปิดใน Notion')}
      onClick={() => openExternal(task.url)}
      onKeyDown={(e) => e.key === 'Enter' && openExternal(task.url)}
    >
      <span className="mono muted ov-id">{task.taskId || '—'}</span>
      <span className="ttl">{task.title}</span>
      {extra}
      <Tag tone={GROUP_TONE[task.group]}>{task.status || groupLabel(task.group)}</Tag>
    </div>
  );
}

function SprintCard({ o }: { o: OverviewResponse }) {
  const n = { todo: 0, doing: 0, done: 0 };
  for (const x of o.sprint.tasks) n[x.group] += 1;
  const total = o.sprint.tasks.length;
  const pct = total ? Math.round((n.done / total) * 100) : 0;
  return (
    <div className="card" data-testid="ov-sprint">
      <div className="card-h">
        Sprint {o.sprint.number}
        <span className="muted" style={{ fontWeight: 400 }}>
          {dayShort(o.sprint.start)} – {dayShort(o.sprint.end)} ·{' '}
          {t(
            `${count(o.sprint.daysLeft, 'working day')} left`,
            `เหลือ ${o.sprint.daysLeft} วันทำงาน`,
          )}
        </span>
      </div>
      <div className="card-b">
        <div className="row between" style={{ marginBottom: 6 }}>
          <span>{t(`Done ${n.done}/${total}`, `เสร็จ ${n.done}/${total}`)}</span>
          <span className="muted">
            {t(`In progress ${n.doing} · To do ${n.todo}`, `กำลังทำ ${n.doing} · รอทำ ${n.todo}`)}
          </span>
        </div>
        <div className="progress" aria-label={t(`Done ${pct}%`, `เสร็จ ${pct}%`)}>
          <div style={{ width: `${pct}%` }} />
        </div>
      </div>
      <div className="ov-list">
        {o.sprint.tasks.length ? (
          o.sprint.tasks.map((x) => <TaskLine key={x.pageId} task={x} />)
        ) : (
          <div className="card-b muted">
            {t(
              'No tasks in this sprint (check the person at the top and the filter on the Tasks page)',
              'ไม่มี task ใน sprint (ดูคนที่เลือกด้านบน และ filter ในหน้า Tasks)',
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function DueCard({ o }: { o: OverviewResponse }) {
  return (
    <div className="card" data-testid="ov-due">
      <div className="card-h">{t('Due soon / overdue', 'ใกล้ครบกำหนด / เลยกำหนด')}</div>
      {o.due.length ? (
        o.due.map((x) => (
          <TaskLine
            key={x.pageId}
            task={x}
            extra={
              <span
                className={x.overdue ? 'status-bad' : 'muted'}
                style={{ fontSize: 'var(--fs-sm)' }}
              >
                {x.overdue ? t('overdue ', 'เลย ') : ''}
                {dayShort(x.due!)}
              </span>
            }
          />
        ))
      ) : (
        <div className="card-b muted">
          {t('Nothing due in the next 3 days', 'ไม่มีงานใกล้ครบกำหนดใน 3 วัน')}
        </div>
      )}
    </div>
  );
}

function MonthCard({ o }: { o: OverviewResponse }) {
  const m = o.month;
  const pct = m.target ? Math.min(100, Math.round((m.hours / m.target) * 100)) : 0;
  return (
    <div className="card stat" data-testid="ov-month">
      <div className="lbl">
        {t(`Man-hours ${monthShort(m.month)} to date`, `Man-hour ${monthShort(m.month)} ถึงวันนี้`)}
      </div>
      <div className="val num">
        {fmt(m.hours)}
        <small>/ {t(`${fmt(m.target)} h`, `${fmt(m.target)} ชม.`)}</small>
      </div>
      <div className="progress" style={{ margin: '6px 0' }}>
        <div style={{ width: `${pct}%` }} />
      </div>
      <div className="hint">
        {m.emptyDays.length ? (
          <Link to={TIMESHEET_PATH} className="status-bad">
            {t(
              `${count(m.emptyDays.length, 'day')} without data`,
              `ยังไม่มีข้อมูล ${m.emptyDays.length} วัน`,
            )}{' '}
            ({m.emptyDays.slice(0, 5).map(dayShort).join(', ')}
            {m.emptyDays.length > 5 ? ', …' : ''}) →
          </Link>
        ) : (
          t('Every day filled in', 'ครบทุกวันแล้ว')
        )}
        {m.bdDays ? ` · Break Down ${m.bdDays}` : ''}
        {m.leaveDays ? t(` · Leave ${fmt(m.leaveDays)}`, ` · ลา ${fmt(m.leaveDays)}`) : ''}
      </div>
    </div>
  );
}

function LeaveCard({ o }: { o: OverviewResponse }) {
  const year = o.today.slice(0, 4);
  const taken = o.leaveYear.reduce((s, l) => s + l.taken, 0);
  return (
    <div className="card stat" data-testid="ov-leave">
      <div className="lbl">{t(`Leave in ${year}`, `วันลาปี ${year}`)}</div>
      <div className="val num">
        {fmt(taken)}
        <small>{t(taken === 1 ? 'day' : 'days', 'วัน')}</small>
      </div>
      <div className="hint">
        {o.leaveYear.length
          ? o.leaveYear
              .map(
                (l) =>
                  `${l.type} ${fmt(l.taken)}${l.planned ? t(` (+${fmt(l.planned)} planned)`, ` (+${fmt(l.planned)} ที่ลงไว้)`) : ''}`,
              )
              .join(' · ')
          : t('No leave yet', 'ยังไม่มีวันลา')}
      </div>
    </div>
  );
}

function CommitsCard({ o }: { o: OverviewResponse }) {
  const max = Math.max(1, ...o.commits.map((c) => c.count));
  const total = o.commits.reduce((s, c) => s + c.count, 0);
  return (
    <div className="card stat" data-testid="ov-commits">
      <div className="lbl">{t('Commits, last 14 days', 'Commit 14 วันล่าสุด')}</div>
      <div className="val num">
        {total}
        <small>{t('commits', 'commit')}</small>
      </div>
      <div className="spark" aria-label={t('Commits per day', 'commit ต่อวัน')}>
        {o.commits.map((c) => (
          <div
            key={c.date}
            title={`${dayShort(c.date)}: ${c.count} ${t(c.count === 1 ? 'commit' : 'commits', 'commit')}`}
            style={{ height: `${Math.max(4, (c.count / max) * 100)}%` }}
            className={c.count ? '' : 'zero'}
          />
        ))}
      </div>
    </div>
  );
}

function UpcomingCard({ o }: { o: OverviewResponse }) {
  return (
    <div className="card" data-testid="ov-upcoming">
      <div className="card-h">
        {t('Next 30 days · holidays / leave / Break Down', '30 วันข้างหน้า · วันหยุด / ลา / Break Down')}
      </div>
      {o.upcoming.length ? (
        o.upcoming.map((u) => (
          <div key={u.date} className="task-row">
            <span className="muted ov-date">
              {dow(u.date)} {dayShort(u.date)}
            </span>
            <span className="ttl">{u.label}</span>
            <Tag tone={UPCOMING_TONE[u.kind]}>
              {u.kind === 'holiday'
                ? t('Holiday', 'วันหยุด')
                : u.kind === 'bd'
                  ? t('Break Down 8 h', 'Break Down 8 ชม.')
                  : u.kind === 'half'
                    ? t('Half-day leave', 'ลาครึ่งวัน')
                    : t('Leave', 'ลา')}
            </Tag>
          </div>
        ))
      ) : (
        <div className="card-b muted">
          {t('No holidays or leave in the next 30 days', 'ไม่มีวันหยุดหรือวันลาใน 30 วัน')}
        </div>
      )}
    </div>
  );
}

/** Someone else: their sprint points, in place of the hours only the user has. */
function PointsCard({ person }: { person: string }) {
  const p = usePoints(0, person).data;
  return (
    <div className="card stat" data-testid="ov-points">
      <div className="lbl">{t('Sprint points', 'Point ของ sprint')}</div>
      <div className="val num">
        {p ? p.total : '–'}
        <small>pt</small>
      </div>
      <div className="hint">
        {p && t(`of ${p.capacity.points} pt capacity`, `จาก ${p.capacity.points} pt ที่ทำได้`)}
      </div>
    </div>
  );
}

function OpenCard({ o }: { o: OverviewResponse }) {
  const open = o.sprint.tasks.filter((x) => x.group !== 'done').length;
  const late = o.due.filter((x) => x.overdue).length;
  return (
    <div className="card stat" data-testid="ov-open">
      <div className="lbl">{t('Open tasks in the sprint', 'Task ที่ยังไม่เสร็จใน sprint')}</div>
      <div className="val num">
        {open}
        <small>{t(open === 1 ? 'task' : 'tasks', 'งาน')}</small>
      </div>
      <div className={`hint${late ? ' status-bad' : ''}`}>
        {late ? t(`${late} overdue`, `เลยกำหนด ${late}`) : t('None overdue', 'ไม่มีงานเลยกำหนด')}
      </div>
    </div>
  );
}

/** Why a colleague has no hours or commits here, and a way to say "that is me". */
function NotMineNote({ person }: { person: { id: string; name: string } }) {
  const people = usePeople().data?.people;
  if (!people) return null;
  const known = people.some((p) => p.me);
  return (
    <p className="hint row ov-note" data-testid="ov-note">
      {known
        ? t(
            'Commits, Claude sessions and man-hours on this computer are yours, so they are not shown for other people.',
            'Commit, Claude session และ man-hour ในเครื่องนี้เป็นของคุณ จึงไม่แสดงเมื่อดูของคนอื่น',
          )
        : t(
            'DevHub does not know which person is you, so commits and man-hours are left out.',
            'DevHub ยังไม่รู้ว่าคุณคือใคร จึงยังไม่แสดง commit และ man-hour',
          )}
      {!known && (
        <Button
          size="sm"
          onClick={() =>
            void usePerson
              .getState()
              .setMe(person.id)
              .then(() => queryClient.invalidateQueries({ queryKey: ['dashboard'] }))
          }
        >
          {t('This is me', 'นี่คือฉัน')}
        </Button>
      )}
    </p>
  );
}

export function OverviewView() {
  const person = personParam(usePersonOn('overview'));
  const q = useOverview(person);
  if (q.isPending) return <Spinner />;
  if (q.error)
    return notMapped(q.error) ? <NotMapped /> : <p className="status-bad">{errMsg(q.error)}</p>;
  const o = q.data;
  return (
    <div className="ov" data-testid="dash-overview" aria-busy={q.isPlaceholderData}>
      <div className="grid g3">
        {o.own ? <MonthCard o={o} /> : <PointsCard person={o.person?.id ?? person} />}
        <LeaveCard o={o} />
        {o.own ? <CommitsCard o={o} /> : <OpenCard o={o} />}
      </div>
      {!o.own && o.person && <NotMineNote person={o.person} />}
      <div className="grid ov-main">
        <SprintCard o={o} />
        <div className="grid" style={{ alignContent: 'start' }}>
          <DueCard o={o} />
          <UpcomingCard o={o} />
        </div>
      </div>
    </div>
  );
}
