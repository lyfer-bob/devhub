import { useEffect, useState } from 'react';
import { relativeTime, t, until, upcoming, type CalEvent } from '@devhub/shared';
import { Button, EmptyState, Icon, Segmented, Spinner, Tag } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { ToConnections } from '../../pages/ToConnections';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import {
  addDays,
  addMonths,
  allDayOn,
  attendeeSummary,
  dayKey,
  dayTitle,
  eventsOn,
  hhmm,
  hourRange,
  layoutDay,
  monthGrid,
  monthTitle,
  responseLabel,
  startOfDay,
  startOfWeek,
  timeRange,
  weekdayShort,
} from './model';
import { calKey, openExternal, useCalendar, useNow } from './queries';
import './calendar.css';

type View = 'day' | 'week' | 'month' | 'list';
const MONTH_MAX = 3;
const HOUR_PX = 60;

function color(e: CalEvent) {
  if (e.myStatus === 'tentative' || e.myStatus === 'needsAction') return 'var(--yellow)';
  return e.meetUrl ? 'var(--accent)' : 'var(--blue)';
}

/** Hour grid with absolutely-positioned events for one day. */
function DayColumn({
  events,
  day,
  range,
  now,
  compact,
  onPick,
  selected,
}: {
  events: CalEvent[];
  day: Date;
  range: [number, number];
  now: number;
  compact?: boolean;
  onPick: (id: string) => void;
  selected: string | null;
}) {
  const placed = layoutDay(events, day);
  const [from, to] = range;
  const nowMin = (now - startOfDay(day).getTime()) / 60_000;
  const isToday = dayKey(day) === dayKey(new Date(now));
  const left = compact ? 4 : 64;
  return (
    <div className={`day${compact ? ' compact' : ''}`} style={{ height: (to - from) * HOUR_PX }}>
      {!compact &&
        Array.from({ length: to - from }, (_, i) => (
          <div key={i} className="hour" style={{ top: i * HOUR_PX }}>
            {String(from + i).padStart(2, '0')}:00
          </div>
        ))}
      {compact &&
        Array.from({ length: to - from }, (_, i) => (
          <div key={i} className="hour line" style={{ top: i * HOUR_PX }} />
        ))}
      {placed.map((p) => {
        const c = color(p.ev);
        const past = Date.parse(p.ev.end) < now;
        const height = Math.max(18, (p.height / 60) * HOUR_PX - 4);
        return (
          <button
            key={p.ev.id}
            className={`ev${past ? ' past' : ''}${height < 32 ? ' short' : ''}${selected === p.ev.id ? ' sel' : ''}`}
            data-testid="cal-event"
            style={{
              top: (p.top / 60 - from) * HOUR_PX,
              height,
              left: `calc(${left}px + (100% - ${left + 14}px) * ${p.lane / p.lanes})`,
              width: `calc((100% - ${left + 14}px) / ${p.lanes} - 4px)`,
              background: `color-mix(in srgb, ${c} 14%, transparent)`,
              borderColor: c,
            }}
            onClick={() => onPick(p.ev.id)}
          >
            <b>{p.ev.title}</b>
            {!compact && (
              <div className="muted">
                {timeRange(p.ev)}
                {p.ev.meetUrl ? ' · Google Meet' : p.ev.location ? ` · ${p.ev.location}` : ''}
              </div>
            )}
          </button>
        );
      })}
      {isToday && nowMin >= from * 60 && nowMin <= to * 60 && (
        <div
          className="now"
          style={{ top: (nowMin / 60 - from) * HOUR_PX, left: compact ? 0 : 56 }}
        />
      )}
    </div>
  );
}

function AllDay({ events, day }: { events: CalEvent[]; day: Date }) {
  const list = allDayOn(events, day);
  if (!list.length) return null;
  return (
    <div className="allday">
      {list.map((e) => (
        <Tag key={e.id} tone="yellow">
          {e.title}
        </Tag>
      ))}
    </div>
  );
}

/** Month grid: each day shows up to MONTH_MAX events; clicking a day opens its day view. */
function MonthGrid({
  events,
  month,
  now,
  onDay,
  onPick,
  selected,
}: {
  events: CalEvent[];
  month: Date;
  now: number;
  onDay: (d: Date) => void;
  onPick: (id: string) => void;
  selected: string | null;
}) {
  const today = dayKey(new Date(now));
  return (
    <div className="month" data-testid="cal-month">
      {Array.from({ length: 7 }, (_, i) => (
        <div key={i} className="mo-h">
          {weekdayShort(addDays(startOfWeek(month), i))}
        </div>
      ))}
      {monthGrid(month).map((d) => {
        const list = eventsOn(events, d);
        const k = dayKey(d);
        const cls = [
          'mo-cell',
          d.getMonth() !== month.getMonth() && 'out',
          k === today && 'today',
          (d.getDay() === 0 || d.getDay() === 6) && 'wkend',
        ]
          .filter(Boolean)
          .join(' ');
        return (
          <div key={k} className={cls} data-testid="mo-cell" data-day={k}>
            <button
              className="mo-num"
              aria-label={t(`View ${dayTitle(d)}`, `ดูวัน ${dayTitle(d)}`)}
              onClick={() => onDay(d)}
            >
              {d.getDate()}
            </button>
            {list.slice(0, MONTH_MAX).map((e) => (
              <button
                key={e.id}
                className={`mo-ev${e.allDay ? ' allday' : ''}${selected === e.id ? ' sel' : ''}${!e.allDay && Date.parse(e.end) < now ? ' past' : ''}`}
                style={{ ['--ev' as string]: color(e) }}
                title={`${timeRange(e)} ${e.title}`}
                onClick={() => onPick(e.id)}
              >
                {!e.allDay && <span className="mo-t">{hhmm(e.start)}</span>}
                {e.title}
              </button>
            ))}
            {list.length > MONTH_MAX && (
              <button className="mo-more" onClick={() => onDay(d)}>
                {t(`+${list.length - MONTH_MAX} more`, `+${list.length - MONTH_MAX} เพิ่มเติม`)}
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}

function Detail({ e, now }: { e: CalEvent; now: number }) {
  const started = Date.parse(e.start) <= now && Date.parse(e.end) > now;
  return (
    <div className="card" data-testid="event-detail">
      <div className="card-h">{t('Details', 'รายละเอียด')}</div>
      <div className="card-b">
        <div className="muted">
          {dayTitle(new Date(e.start))} · {timeRange(e)}
          {!e.allDay && Date.parse(e.end) > now && ` · ${until(e.start, now)}`}
        </div>
        <div className="ev-title">{e.title}</div>
        {e.myStatus && (
          <Tag
            tone={
              e.myStatus === 'accepted' ? 'green' : e.myStatus === 'declined' ? 'red' : 'yellow'
            }
          >
            {t('You', 'คุณ')}: {responseLabel(e.myStatus)}
          </Tag>
        )}
        {e.meetUrl && (
          <Button
            variant="primary"
            className="mt"
            style={{ width: '100%', justifyContent: 'center' }}
            onClick={() => openExternal(e.meetUrl!)}
          >
            {started
              ? t('Join Google Meet (in progress)', 'Join Google Meet (กำลังประชุม)')
              : 'Join Google Meet'}
          </Button>
        )}
        {e.location && <div className="mt">📍 {e.location}</div>}
        {e.attendees.length > 0 && (
          <>
            <div className="mt muted" style={{ fontSize: 'var(--fs-sm)' }}>
              {attendeeSummary(e)}
            </div>
            <ul className="att">
              {e.attendees.map((a, i) => (
                <li key={`${a.email ?? a.name}-${i}`}>
                  <span className={`rs ${a.status}`} />
                  {a.name}
                  {a.organizer && <span className="muted"> · {t('organizer', 'ผู้จัด')}</span>}
                  <span className="muted" style={{ marginLeft: 'auto' }}>
                    {responseLabel(a.status)}
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
        {e.description && <pre className="ev-desc">{e.description}</pre>}
        {e.attachments.length > 0 && (
          <div className="mt">
            {e.attachments.map((a) => (
              <button key={a.url} className="link-like" onClick={() => openExternal(a.url)}>
                📎 {a.title}
              </button>
            ))}
          </div>
        )}
        {e.htmlLink && (
          <button className="link-like mt" onClick={() => openExternal(e.htmlLink!)}>
            {t('Open in Google Calendar', 'เปิดใน Google Calendar')}
          </button>
        )}
      </div>
    </div>
  );
}

function NotifyButton() {
  const [perm, setPerm] = useState(
    typeof Notification === 'undefined' ? 'unsupported' : Notification.permission,
  );
  if (perm === 'granted' || perm === 'unsupported') return null;
  return (
    <Button
      size="sm"
      variant="ghost"
      onClick={() => void Notification.requestPermission().then((p) => setPerm(p))}
    >
      {t('Turn on meeting reminders', 'เปิดแจ้งเตือนก่อนประชุม')}
    </Button>
  );
}

export default function CalendarPage() {
  const q = useCalendar();
  const now = useNow();
  const [view, setView] = useState<View>('day');
  const [day, setDay] = useState(() => startOfDay(new Date()));
  const [picked, setPicked] = useState<string | null>(null);
  const s = q.data;

  useEffect(() => {
    if (!s?.connected) return;
    api.calendar
      .sync()
      .then((st) => queryClient.setQueryData(calKey, st))
      .catch(() => {});
  }, [s?.connected]);

  if (q.isLoading) return <Spinner />;
  if (!s?.connected)
    return (
      <div className="page" data-testid="page-calendar">
        <EmptyState
          icon={<Icon name="cal" size={22} />}
          title={t('Google Calendar is not connected', 'ยังไม่ได้เชื่อม Google Calendar')}
        >
          <p>
            {t(
              'Sign in with Google on the Connections page. DevHub can only read your calendar',
              'กด Sign in with Google ในหน้า Connections โดย DevHub อ่านปฏิทินได้อย่างเดียว',
            )}
          </p>
          <ToConnections />
        </EmptyState>
      </div>
    );

  const events = s.events;
  const next = upcoming(events, now)[0] ?? null;
  const selected = events.find((e) => e.id === picked) ?? null;
  const step = view === 'week' ? 7 : 1;
  const go = (dir: number) =>
    setDay(view === 'month' ? addMonths(day, dir) : addDays(day, dir * step));
  const isCurrent =
    view === 'month'
      ? monthTitle(day) === monthTitle(new Date(now))
      : dayKey(day) === dayKey(new Date(now));
  const weekStart = startOfWeek(day);
  const weekDays = Array.from({ length: 7 }, (_, i) => addDays(weekStart, i));
  const rangeDays = view === 'week' ? weekDays : [day];
  const range = hourRange(rangeDays.flatMap((d) => layoutDay(events, d)));
  const nextWeek = upcoming(events, startOfWeek(addDays(new Date(now), 7)).getTime())
    .filter((e) => Date.parse(e.start) < addDays(startOfWeek(new Date(now)), 14).getTime())
    .concat(
      events.filter(
        (e) =>
          e.allDay &&
          e.start >= dayKey(startOfWeek(addDays(new Date(now), 7))) &&
          e.start < dayKey(addDays(startOfWeek(new Date(now)), 14)),
      ),
    )
    .sort((a, b) => (a.start < b.start ? -1 : 1));

  const title =
    view === 'week'
      ? `${weekDays[0]!.getDate()} – ${dayTitle(weekDays[6]!).split(' ').slice(1).join(' ')}`
      : view === 'month'
        ? monthTitle(day)
        : view === 'list'
          ? t('Next 7 days', '7 วันถัดไป')
          : dayTitle(day);

  return (
    <div className="page" data-testid="page-calendar">
      {s.error && <div className="banner cal-error">{s.error}</div>}
      <div className="grid cal">
        <div className="card">
          <div className="card-h">
            {view !== 'list' && (
              <>
                <Button
                  size="sm"
                  variant="ghost"
                  aria-label={t('Previous', 'ก่อนหน้า')}
                  onClick={() => go(-1)}
                >
                  ‹
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  aria-label={t('Next', 'ถัดไป')}
                  onClick={() => go(1)}
                >
                  ›
                </Button>
              </>
            )}
            <span data-testid="cal-title">{title}</span>
            {view !== 'list' && !isCurrent && (
              <Button size="sm" variant="ghost" onClick={() => setDay(startOfDay(new Date()))}>
                {t('Today', 'วันนี้')}
              </Button>
            )}
            <div style={{ marginLeft: 'auto' }}>
              <Segmented
                label={t('Calendar view', 'มุมมองปฏิทิน')}
                value={view}
                onChange={setView}
                options={[
                  { value: 'day', label: t('Day', 'วัน') },
                  { value: 'week', label: t('Week', 'สัปดาห์') },
                  { value: 'month', label: t('Month', 'เดือน') },
                  { value: 'list', label: t('List', 'รายการ') },
                ]}
              />
            </div>
          </div>
          <div className="card-b cal-body">
            {view === 'day' && (
              <>
                <AllDay events={events} day={day} />
                <DayColumn
                  events={events}
                  day={day}
                  range={range}
                  now={now}
                  onPick={setPicked}
                  selected={picked}
                />
              </>
            )}
            {view === 'week' && (
              <div className="week">
                <div />
                {weekDays.map((d) => (
                  <div
                    key={dayKey(d)}
                    className={`wk-h${dayKey(d) === dayKey(new Date(now)) ? ' today' : ''}`}
                  >
                    {weekdayShort(d)} {d.getDate()}
                    <AllDay events={events} day={d} />
                  </div>
                ))}
                <div className="wk-hours" style={{ height: (range[1] - range[0]) * HOUR_PX }}>
                  {Array.from({ length: range[1] - range[0] }, (_, i) => (
                    <div key={i} className="hour" style={{ top: i * HOUR_PX }}>
                      {String(range[0] + i).padStart(2, '0')}:00
                    </div>
                  ))}
                </div>
                {weekDays.map((d) => (
                  <DayColumn
                    key={dayKey(d)}
                    events={events}
                    day={d}
                    range={range}
                    now={now}
                    compact
                    onPick={setPicked}
                    selected={picked}
                  />
                ))}
              </div>
            )}
            {view === 'month' && (
              <MonthGrid
                events={events}
                month={day}
                now={now}
                selected={picked}
                onPick={setPicked}
                onDay={(d) => {
                  setDay(startOfDay(d));
                  setView('day');
                }}
              />
            )}
            {view === 'list' && (
              <div data-testid="cal-list">
                {Array.from({ length: 7 }, (_, i) => addDays(startOfDay(new Date(now)), i)).map(
                  (d) => {
                    const list = events
                      .filter((e) =>
                        e.allDay
                          ? allDayOn([e], d).length > 0
                          : dayKey(new Date(e.start)) === dayKey(d),
                      )
                      .sort((a, b) => (a.start < b.start ? -1 : 1));
                    if (!list.length) return null;
                    return (
                      <div key={dayKey(d)} className="list-day">
                        <div className="list-dh">{dayTitle(d)}</div>
                        {list.map((e) => (
                          <div
                            key={e.id}
                            className="task-row"
                            role="button"
                            tabIndex={0}
                            onClick={() => setPicked(e.id)}
                          >
                            <span className="tag">{timeRange(e)}</span>
                            <span className="ttl">{e.title}</span>
                            {e.meetUrl && (
                              <Button
                                size="sm"
                                onClick={(ev) => {
                                  ev.stopPropagation();
                                  openExternal(e.meetUrl!);
                                }}
                              >
                                Join
                              </Button>
                            )}
                          </div>
                        ))}
                      </div>
                    );
                  },
                )}
              </div>
            )}
          </div>
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 14, minWidth: 0 }}>
          {selected ? (
            <Detail e={selected} now={now} />
          ) : (
            <div className="card" data-testid="next-card">
              <div className="card-h">{t('Next', 'ถัดไป')}</div>
              <div className="card-b">
                {next ? (
                  <>
                    <div className="muted">
                      {timeRange(next)} · {until(next.start, now)}
                    </div>
                    <div className="ev-title">{next.title}</div>
                    <div className="muted">{attendeeSummary(next)}</div>
                    {next.meetUrl && (
                      <Button
                        variant="primary"
                        className="mt"
                        style={{ width: '100%', justifyContent: 'center' }}
                        onClick={() => openExternal(next.meetUrl!)}
                      >
                        Join Google Meet
                      </Button>
                    )}
                    <div className="muted mt" style={{ fontSize: 'var(--fs-sm)' }}>
                      {t('You will be reminded 5 min before it starts', 'จะแจ้งเตือนก่อนเริ่ม 5 นาที')}
                    </div>
                  </>
                ) : (
                  <p className="muted">{t('No more meetings', 'ไม่มีประชุมที่เหลือ')}</p>
                )}
              </div>
            </div>
          )}
          {selected && (
            <Button
              size="sm"
              variant="ghost"
              style={{ alignSelf: 'flex-start' }}
              onClick={() => setPicked(null)}
            >
              ← {t('Next meeting', 'ประชุมถัดไป')}
            </Button>
          )}
          <div className="card">
            <div className="card-h">{t('Next week', 'สัปดาห์หน้า')}</div>
            {nextWeek.length ? (
              nextWeek.slice(0, 8).map((e) => {
                const d = new Date(e.allDay ? `${e.start}T00:00` : e.start);
                return (
                  <div
                    key={e.id}
                    className="task-row"
                    role="button"
                    tabIndex={0}
                    onClick={() => setPicked(e.id)}
                  >
                    <Tag tone={e.allDay ? 'yellow' : 'default'}>
                      {weekdayShort(d)} {d.getDate()}
                    </Tag>
                    <span className="ttl">{e.title}</span>
                    <span className="muted">{e.allDay ? t('All day', 'ทั้งวัน') : hhmm(e.start)}</span>
                  </div>
                );
              })
            ) : (
              <div className="card-b muted">{t('Nothing scheduled yet', 'ยังไม่มีนัด')}</div>
            )}
          </div>
          <div className="row" style={{ gap: 8 }}>
            <span className="muted" style={{ fontSize: 'var(--fs-sm)' }}>
              {s.account} · sync{' '}
              {s.syncedAt ? relativeTime(Math.floor(Date.parse(s.syncedAt) / 1000)) : '–'}
            </span>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t('Sync calendar', 'sync ปฏิทิน')}
              onClick={() =>
                void api.calendar
                  .sync(true)
                  .then((st) => queryClient.setQueryData(calKey, st))
                  .catch((e) => toast(errMsg(e), 'bad'))
              }
            >
              ↻
            </Button>
            <NotifyButton />
          </div>
        </div>
      </div>
    </div>
  );
}
