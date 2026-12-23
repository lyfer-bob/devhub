import { useMemo } from 'react';
import { useQueries, useQuery } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import {
  count,
  PAGES,
  relativeTime,
  t,
  until,
  upcoming,
  withPerson,
  type ClaudeSession,
  type GitRef,
  type PageId,
} from '@devhub/shared';
import { Button, Icon, Tag } from '@devhub/ui';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';
import { personParam, usePersonOn } from '../../stores/person';
import { useUi } from '../../stores/ui';
import { useClaude } from '../claude/store';
import { dayKey, dayTitle, hhmm, timedOn, timeRange } from '../calendar/model';
import { openExternal, useCalendar, useNow } from '../calendar/queries';
import { fields, homeTasks, notionColor } from '../tasks/model';
import { useBoard } from '../tasks/queries';
import { monthKey, monthShort, usePoints, useTimesheet } from '../dashboard/queries';

const path = (id: PageId) => PAGES.find((p) => p.id === id)!.path;

function greeting(h: number) {
  if (h < 12) return t('Good morning', h < 11 ? 'สวัสดีตอนเช้า' : 'สวัสดีตอนสาย');
  if (h < 17) return t('Good afternoon', 'สวัสดีตอนบ่าย');
  return t('Good evening', 'สวัสดีตอนเย็น');
}

function useActiveTasks() {
  const q = useBoard(30_000);
  const b = q.data;
  const person = usePersonOn('home');
  // Thousands of tasks: once per change, not on every tick of the clock.
  return useMemo(() => {
    if (!b?.mapping) return { board: b ?? null, active: [], backlog: false };
    const filter = withPerson(b.filter, b.mapping.tasks.assignee, person);
    return { board: b, ...homeTasks({ ...b, filter }) };
  }, [b, person]);
}

function useRecentSessions() {
  const projects = useQuery({ queryKey: ['claude', 'projects'], queryFn: api.claude.projects });
  const lists = useQueries({
    queries: (projects.data ?? []).map((p) => ({
      queryKey: ['claude', 'sessions', p.id],
      queryFn: () => api.claude.sessions(p.id),
      staleTime: 60_000,
    })),
  });
  const all: (ClaudeSession & { projectId: number; projectName: string })[] = [];
  (projects.data ?? []).forEach((p, i) => {
    for (const s of lists[i]?.data ?? []) all.push({ ...s, projectId: p.id, projectName: p.name });
  });
  return all.sort((a, b) => b.lastModified - a.lastModified).slice(0, 4);
}

function usePendingBranches() {
  const repos = useQuery({ queryKey: qk.repos, queryFn: api.repos });
  const refs = useQueries({
    queries: (repos.data ?? []).map((r) => ({
      queryKey: qk.git(r.id, 'refs'),
      queryFn: () => api.refs(r.id),
      staleTime: 60_000,
    })),
  });
  const out: (GitRef & { repo: string })[] = [];
  (repos.data ?? []).forEach((r, i) => {
    const data = refs[i]?.data;
    for (const ref of data?.refs ?? [])
      if (
        ref.kind === 'head' &&
        ref.name !== data?.defaultBranch &&
        !ref.merged &&
        ((ref.ahead ?? 0) > 0 || (ref.behind ?? 0) > 0 || !ref.upstream)
      )
        out.push({ ...ref, repo: r.name });
  });
  return out.sort((a, b) => b.date - a.date).slice(0, 4);
}

export default function HomePage() {
  const navigate = useNavigate();
  const now = useNow();
  const cal = useCalendar();
  const { board, active, backlog } = useActiveTasks();
  const sessions = useRecentSessions();
  const branches = usePendingBranches();
  const ts = useTimesheet(monthKey(new Date()), !!board?.mapping);
  const pts = usePoints(0, personParam(usePersonOn('home')), !!board?.mapping);
  // Nothing to continue yet: offer the setup instead.
  const fresh = !!board && !board.mapping && cal.data?.connected === false;
  const today = new Date(now);
  const events = cal.data?.connected ? cal.data.events : [];
  const todays = timedOn(events, today)
    .filter((e) => e.myStatus !== 'declined')
    .sort((a, b) => (a.start < b.start ? -1 : 1));
  const next = upcoming(events, now)[0] ?? null;
  const tomorrow = new Date(now + 86_400_000);
  const dueCount = (d: Date) =>
    board?.mapping
      ? active.filter((t) => fields(t, board.mapping!, board.projects).due === dayKey(d)).length
      : 0;

  const go = (id: PageId) => void navigate({ to: path(id) });
  const resume = (pageId: string) => {
    const link = board?.links.find((l) => l.pageId === pageId);
    if (link?.claudeProjectId && link.sessionId) {
      useClaude.getState().openProject(link.claudeProjectId);
      useClaude.getState().openSession(link.sessionId);
      go('claude');
    } else go('tasks');
  };

  return (
    <div className="page" data-testid="page-home">
      <div className="hello">
        <div>
          <h2>{greeting(today.getHours())}</h2>
          <p>
            {dayTitle(today)}
            {cal.data?.connected
              ? t(
                  todays.length === 1 ? ' · 1 meeting' : ` · ${todays.length} meetings`,
                  ` · มีประชุม ${todays.length} นัด`,
                )
              : ''}
            {board?.mapping && !backlog
              ? t(` · ${active.length} in progress`, ` · งานที่กำลังทำ ${active.length} งาน`)
              : ''}
          </p>
        </div>
        {fresh ? (
          <Button variant="primary" onClick={() => useUi.getState().setWizard(true)}>
            <Icon name="link" size={14} />
            {t('Set up DevHub', 'ตั้งค่า DevHub')}
          </Button>
        ) : (
          <Button variant="primary" onClick={() => go('tasks')}>
            <Icon name="play" size={14} />
            {t('Continue working', 'เริ่มทำงานต่อ')}
          </Button>
        )}
      </div>

      <div className="grid g4">
        <div className="card stat" data-testid="stat-next-meeting">
          <div className="lbl">
            <Icon name="cal" size={14} />
            {t('Next meeting', 'ประชุมถัดไป')}
          </div>
          {next ? (
            <>
              <div className="val">{hhmm(next.start)}</div>
              <div className="hint">
                {next.title} · {until(next.start, now)}
              </div>
            </>
          ) : (
            <>
              <div className="val">–</div>
              <div className="hint">
                {cal.data?.connected
                  ? t('No more meetings', 'ไม่มีประชุมที่เหลือ')
                  : t('Google not connected', 'ยังไม่ได้เชื่อม Google')}
              </div>
            </>
          )}
        </div>
        <div className="card stat">
          <div className="lbl">
            <Icon name="tasks" size={14} />
            {t('In progress', 'งานที่กำลังทำ')}
          </div>
          <div className="val">
            {board?.mapping ? (backlog ? 0 : active.length) : '–'}
            <small>{t(active.length === 1 && !backlog ? 'task' : 'tasks', 'งาน')}</small>
          </div>
          <div className="hint">
            {board?.mapping
              ? t(
                  `Due today ${dueCount(today)} · tomorrow ${dueCount(tomorrow)}`,
                  `ครบกำหนดวันนี้ ${dueCount(today)} · พรุ่งนี้ ${dueCount(tomorrow)}`,
                )
              : t('Notion not connected', 'ยังไม่ได้เชื่อม Notion')}
          </div>
        </div>
        <div className="card stat">
          <div className="lbl">
            <Icon name="dash" size={14} />
            {pts.data?.own === false
              ? t('Your man-hours this month', 'Man-hour ของคุณเดือนนี้')
              : t('Man-hours this month', 'Man-hour เดือนนี้')}
          </div>
          <div className="val num" data-testid="home-manhour">
            {ts.data ? ts.data.summary.totalHours : '–'}
            <small>{t('h', 'ชม.')}</small>
          </div>
          <div className="hint">
            {ts.data
              ? t(
                  `${monthShort(ts.data.month)} · ${count(ts.data.summary.workDays, 'work day')}`,
                  `${monthShort(ts.data.month)} · ทำงาน ${ts.data.summary.workDays} วัน`,
                )
              : board?.mapping
                ? t('Calculating…', 'กำลังคำนวณ…')
                : t('Notion not connected', 'ยังไม่ได้เชื่อม Notion')}
          </div>
        </div>
        <div className="card stat">
          <div className="lbl">
            <Icon name="dash" size={14} />
            {t('Sprint points', 'Point ของ sprint')}
          </div>
          <div className="val num" data-testid="home-points">
            {pts.data ? pts.data.total : '–'}
            <small>pt</small>
          </div>
          <div className="hint">
            {pts.data
              ? t(
                  `Sprint ${pts.data.sprint.number} · of ${pts.data.capacity.points} pt capacity`,
                  `Sprint ${pts.data.sprint.number} · จาก ${pts.data.capacity.points} pt ที่ทำได้`,
                )
              : t('2 pt a day, split by hours × difficulty', 'วันละ 2 pt แบ่งตามชั่วโมง × ความยาก')}
          </div>
        </div>
      </div>

      <div className="grid mt home-row">
        <div className="card">
          <div className="card-h">
            {backlog
              ? t(
                  'Nothing in progress · start from the sprint backlog',
                  'ยังไม่มีงานที่กำลังทำ · เริ่มจาก backlog ของ sprint',
                )
              : t('In progress', 'งานที่กำลังทำ')}
            {board?.syncedAt && (
              <span className="sub">
                {t('From Notion · synced', 'จาก Notion · sync')}{' '}
                {relativeTime(Math.floor(Date.parse(board.syncedAt) / 1000))}
              </span>
            )}
            <Button
              size="sm"
              variant="ghost"
              style={{ marginLeft: 'auto' }}
              onClick={() => go('tasks')}
            >
              {t('View all', 'ดูทั้งหมด')}
            </Button>
          </div>
          {active.slice(0, 6).map((task) => {
            const f = fields(task, board!.mapping!, board!.projects);
            return (
              <div key={task.id} className="task-row">
                <span className="sdot" style={{ background: notionColor(f.status?.color) }} />
                <span className="id mono">{f.id}</span>
                <span className="ttl">{task.title}</span>
                {f.projectLabel && <span className="tag">{f.projectLabel}</span>}
                <Button size="sm" onClick={() => resume(task.id)}>
                  <Icon name="play" size={12} />
                  {backlog ? t('Start', 'เริ่มทำ') : t('Continue', 'ทำต่อ')}
                </Button>
              </div>
            );
          })}
          {!active.length && (
            <div className="card-b muted home-empty">
              {board?.mapping
                ? t('Nothing in progress', 'ไม่มีงานที่กำลังทำ')
                : t('Your tasks from Notion show up here', 'งานจาก Notion จะขึ้นที่นี่')}
              {!board?.mapping && (
                <Button size="sm" onClick={() => go('tasks')}>
                  {t('Connect Notion', 'เชื่อม Notion')}
                </Button>
              )}
            </div>
          )}
        </div>
        <div className="card">
          <div className="card-h">{t('Today', 'วันนี้')}</div>
          <div className="card-b">
            {todays.length ? (
              <div className="tl" data-testid="today-timeline">
                {todays.map((e) => (
                  <div key={e.id} className={`tl-item${Date.parse(e.end) < now ? ' past' : ''}`}>
                    <div className="tm">
                      {timeRange(e)}
                      {e.meetUrl ? ' · Google Meet' : ''}
                    </div>
                    <div className="row between">
                      <b>{e.title}</b>
                      {e.meetUrl && Date.parse(e.end) > now && (
                        <Button size="sm" variant="ghost" onClick={() => openExternal(e.meetUrl!)}>
                          Join
                        </Button>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            ) : (
              <div className="muted home-empty">
                {cal.data?.connected
                  ? t('No meetings today', 'วันนี้ไม่มีประชุม')
                  : t('Your meetings show up here', 'ประชุมของคุณจะขึ้นที่นี่')}
                {cal.data?.connected === false && (
                  <Button size="sm" onClick={() => go('calendar')}>
                    {t('Connect Google Calendar', 'เชื่อม Google Calendar')}
                  </Button>
                )}
              </div>
            )}
          </div>
        </div>
      </div>

      <div className="grid g2 mt">
        <div className="card">
          <div className="card-h">{t('Recent Claude sessions', 'Claude session ล่าสุด')}</div>
          {sessions.map((s) => (
            <div
              key={s.id}
              className="task-row clickable-row"
              role="button"
              tabIndex={0}
              onClick={() => {
                useClaude.getState().openProject(s.projectId);
                useClaude.getState().openSession(s.id);
                go('claude');
              }}
            >
              <span className="cl-logo">✳</span>
              <span className="ttl">{s.title}</span>
              <span className="muted">
                {s.projectName} · {relativeTime(Math.floor(s.lastModified / 1000))}
              </span>
            </div>
          ))}
          {!sessions.length && (
            <div className="card-b muted home-empty">
              {t('No sessions yet', 'ยังไม่มี session')}
              <Button size="sm" onClick={() => go('claude')}>
                {t('Open Claude Code', 'เปิดหน้า Claude Code')}
              </Button>
            </div>
          )}
        </div>
        <div className="card">
          <div className="card-h">{t('Pending Git work', 'Git ที่ยังค้าง')}</div>
          {branches.map((b) => (
            <div key={`${b.repo}/${b.name}`} className="task-row">
              <span style={{ color: 'var(--accent)' }}>
                <Icon name="git" size={14} />
              </span>
              <span className="ttl mono">{b.name}</span>
              {(b.ahead ?? 0) > 0 && <Tag tone="green">↑ {b.ahead}</Tag>}
              {(b.behind ?? 0) > 0 && <Tag tone="yellow">↓ {b.behind}</Tag>}
              {!b.upstream && <Tag>{t('Not pushed', 'ยังไม่ push')}</Tag>}
              <span className="muted">{b.repo}</span>
            </div>
          ))}
          {!branches.length && (
            <div className="card-b muted">{t('No pending branches', 'ไม่มี branch ค้าง')}</div>
          )}
        </div>
      </div>
    </div>
  );
}
