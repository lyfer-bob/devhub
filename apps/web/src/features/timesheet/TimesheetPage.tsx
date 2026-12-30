import { useEffect, useState } from 'react';
import {
  count,
  HALF_DAY_SUFFIX,
  dateFormat,
  getLang,
  t,
  type TimesheetResponse,
  type TsDay,
  type TsRecord,
} from '@devhub/shared';
import { Button, Spinner, Tag } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { weekdayLong } from '../calendar/model';
import {
  dayShort,
  monthKey,
  monthShort,
  monthTitle,
  saveBlob,
  shiftMonth,
  useTimesheet,
  useTimesheetTasks,
} from '../dashboard/queries';
import { NotMapped, notMapped } from '../dashboard/common';
import '../dashboard/dashboard.css';
import { TaskPicker } from './TaskPicker';

/** Names that mark the user's own leave in calendar titles ("Bob - Leave"). */
function LeaveNames({ names }: { names: string[] }) {
  const [edit, setEdit] = useState<string | null>(null);
  const save = async () => {
    try {
      await api.dashboard.setLeaveNames((edit ?? '').split(','));
      setEdit(null);
      // The names also say who the user is in the person filter.
      await queryClient.invalidateQueries({ queryKey: ['dashboard'] });
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
  };
  if (edit === null)
    return (
      <button
        className="hint leave-names"
        data-testid="leave-names"
        title={t(
          'Leave from Google Calendar: events with the word "leave" and one of these names, or that you created',
          'วันลาจาก Google Calendar: event ที่มีคำว่า leave และมีชื่อนี้ หรือที่คุณสร้างเอง',
        )}
        onClick={() => setEdit(names.join(', '))}
      >
        {t('Calendar', 'ปฏิทิน')}:{' '}
        {names.length ? names.join(', ') : t('Enter your nickname', 'ใส่ชื่อเล่นของคุณ')} ✎
      </button>
    );
  return (
    <form
      className="leave-names-edit"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <input
        autoFocus
        aria-label={t('Your name in leave events', 'ชื่อของคุณใน event วันลา')}
        placeholder={t('e.g. Bob, Alex', 'เช่น Bob, Alex')}
        value={edit}
        onChange={(e) => setEdit(e.target.value)}
        onKeyDown={(e) => e.key === 'Escape' && setEdit(null)}
      />
      <Button size="sm" type="submit">
        {t('Save', 'บันทึก')}
      </Button>
    </form>
  );
}

// --- Timesheet ---------------------------------------------------------------------------

const CELL_CLASS: Record<TsDay['kind'], string> = {
  work: 'work',
  half: 'work half',
  leave: 'leave',
  holiday: 'hol',
  bd: 'bd',
  ot: 'ot',
  off: 'off',
  empty: 'nodata',
  future: 'future',
};

function cellText(d: TsDay) {
  if (d.kind === 'bd')
    return (
      <>
        <span className="lbl-bd">Break Down</span>
      </>
    );
  if (d.kind === 'leave' || d.kind === 'holiday')
    return (
      <span className="lbl-leave" title={d.label}>
        {d.label}
      </span>
    );
  if (d.kind === 'half')
    return (
      <>
        {hours(d.total)}
        <span className="lbl-leave" title={d.label}>
          {d.label.replace(HALF_DAY_SUFFIX, ' ½')}
        </span>
      </>
    );
  if (d.kind === 'off' || d.kind === 'future') return '';
  if (d.kind === 'empty')
    return d.total ? hours(d.total) : <span className="muted">{t('No data', 'ไม่มีข้อมูล')}</span>;
  return hours(d.total);
}

/** "8 h" / "8 ชม." */
const hours = (n: number) => t(`${n} h`, `${n} ชม.`);

/** Sunday-first column heads of the heatmap. */
function heatDays(): string[] {
  if (getLang() === 'th') return ['อา', 'จ', 'อ', 'พ', 'พฤ', 'ศ', 'ส'];
  const f = dateFormat({ weekday: 'short' });
  return Array.from({ length: 7 }, (_, i) => f.format(new Date(2026, 0, 4 + i))); // 4 Jan 2026 = Sun
}

function TimesheetView() {
  const [month, setMonth] = useState(() => monthKey(new Date()));
  const q = useTimesheet(month);
  const [sel, setSel] = useState<string | null>(null);
  const today = new Date();
  const todayIso = `${monthKey(today)}-${String(today.getDate()).padStart(2, '0')}`;

  const ts = q.data;
  useEffect(() => {
    if (!ts) return;
    if (!sel || !sel.startsWith(ts.month)) {
      const pick =
        ts.days.find((d) => d.date === todayIso) ??
        [...ts.days].reverse().find((d) => d.records.length) ??
        ts.days[0];
      setSel(pick?.date ?? null);
    }
  }, [ts, sel, todayIso]);

  if (q.isPending) return <Spinner />;
  if (q.error)
    return notMapped(q.error) ? <NotMapped /> : <p className="status-bad">{errMsg(q.error)}</p>;
  const data: TimesheetResponse = q.data;
  const s = data.summary;
  const first = data.days[0]?.dow ?? 0;
  const otDays = data.days.filter((d) => d.otHours > 0);
  const pmax = Math.max(1, ...s.byProject.map((p) => p.hours));
  const day = data.days.find((d) => d.date === sel) ?? null;

  const download = async (format: 'csv' | 'xlsx') => {
    try {
      saveBlob(await api.dashboard.exportFile(month, format), `timesheet_${month}.${format}`);
      toast(t(`Exported timesheet_${month}.${format}`, `export timesheet_${month}.${format} แล้ว`));
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
  };

  return (
    <>
      <div className="grid g4">
        <div className="card stat" data-testid="ts-total">
          <div className="lbl">
            {t(`Man-hours ${monthShort(month)}`, `Man-hour รวม ${monthShort(month)}`)}
          </div>
          <div className="val num">
            {s.totalHours}
            <small>{t('h', 'ชม.')}</small>
          </div>
          <div className="hint">{t(`incl. OT ${s.otHours} h`, `รวม OT ${s.otHours} ชม.`)}</div>
        </div>
        <div className="card stat">
          <div className="lbl">{t('Work days', 'วันทำงาน')}</div>
          <div className="val num">
            {s.workDays}
            <small>{t(s.workDays === 1 ? 'day' : 'days', 'วัน')}</small>
          </div>
          <div className="hint">
            {t(`Mon–Fri ${count(s.weekdays, 'day')}`, `จันทร์–ศุกร์ ${s.weekdays} วัน`)}
            {s.holidays ? t(` · Company holidays ${s.holidays}`, ` · วันหยุดบริษัท ${s.holidays}`) : ''}
            {s.bdDays ? ` · Break Down ${s.bdDays}` : ''}
            {s.emptyDays ? t(` · No data ${s.emptyDays}`, ` · ไม่มีข้อมูล ${s.emptyDays}`) : ''}
          </div>
        </div>
        <div className="card stat" data-testid="ts-leave">
          <div className="lbl">{t('Leave', 'วันลา')}</div>
          <div className="val num">
            {s.leaveDays}
            <small>{t(s.leaveDays === 1 ? 'day' : 'days', 'วัน')}</small>
          </div>
          <div className="hint">
            {Object.entries(s.leaveByType)
              .map(([k, v]) => `${k} ${v}`)
              .join(' · ') ||
              (data.sources.leave === null
                ? t('No leave database chosen yet', 'ยังไม่ได้เลือก database ลา')
                : t('No leave', 'ไม่มีวันลา'))}
          </div>
          {data.sources.leave?.includes('Google Calendar') && (
            <LeaveNames names={data.leaveNames} />
          )}
        </div>
        <div className="card stat">
          <div className="lbl">OT</div>
          <div className="val num">
            {s.otHours}
            <small>{t('h', 'ชม.')}</small>
          </div>
          <div className="hint">
            {otDays.map((d) => dayShort(d.date)).join(', ') ||
              (data.sources.ot === null
                ? t('No OT database chosen yet', 'ยังไม่ได้เลือก database OT')
                : t('No OT', 'ไม่มี OT'))}
          </div>
        </div>
      </div>

      <div className="grid mt dash-ts">
        <div className="card">
          <div className="card-h">
            <Button
              size="sm"
              variant="ghost"
              aria-label={t('Previous month', 'เดือนก่อน')}
              onClick={() => setMonth(shiftMonth(month, -1))}
            >
              ‹
            </Button>
            <span data-testid="ts-month">{monthTitle(month)}</span>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t('Next month', 'เดือนถัดไป')}
              disabled={month >= monthKey(new Date())}
              onClick={() => setMonth(shiftMonth(month, 1))}
            >
              ›
            </Button>
            <div className="row muted legend">
              <span className="row">
                <span className="sdot" style={{ background: 'var(--accent)' }} />
                {t('Work', 'ทำงาน')}
              </span>
              <span className="row">
                <span className="sdot" style={{ background: 'var(--yellow)' }} />
                {t('Leave', 'ลา')}
              </span>
              <span className="row">
                <span className="sdot" style={{ background: 'var(--green)' }} />
                OT
              </span>
              <span className="row">
                <span className="sdot" style={{ background: 'var(--green)', opacity: 0.55 }} />
                Break Down
              </span>
            </div>
            <Button size="sm" onClick={() => void download('xlsx')}>
              Export Excel
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void download('csv')}>
              CSV
            </Button>
          </div>
          <div className="card-b">
            <div className="hm" data-testid="ts-heatmap">
              {heatDays().map((x, i) => (
                <div key={i} className="dh">
                  {x}
                </div>
              ))}
              {Array.from({ length: first }, (_, i) => (
                <div key={`pad${i}`} className="hcell empty" />
              ))}
              {data.days.map((d) => (
                <button
                  type="button"
                  key={d.date}
                  data-date={d.date}
                  data-kind={d.kind}
                  className={`hcell ${CELL_CLASS[d.kind]}${d.otHours ? ' has-ot' : ''}${sel === d.date ? ' sel' : ''}`}
                  onClick={() => setSel(d.date)}
                >
                  <span className="d">
                    {Number(d.date.slice(8))}
                    {d.overridden && <span title={t('Edited by you', 'แก้ไขเอง')}> ✎</span>}
                  </span>
                  <span className="h num">{cellText(d)}</span>
                  {d.bd && (
                    <span
                      className="bd-corner"
                      title={t('Break Down today, but on leave', 'วันนี้มี Break Down แต่ลา')}
                    >
                      BD
                    </span>
                  )}
                </button>
              ))}
            </div>
          </div>
        </div>
        <div className="dash-side">
          {day && <DayCard key={day.date} day={day} month={month} />}
          <div className="card">
            <div className="card-h">{t('Man-hours by project', 'Man-hour ตามโปรเจกต์')}</div>
            <div className="card-b">
              {s.byProject.map((p, i) => (
                <div key={`${p.name}/${p.code}`} className="bar-row">
                  <span>
                    {p.name}
                    <br />
                    <span className="muted mono" style={{ fontSize: 'var(--fs-xs)' }}>
                      {p.code}
                    </span>
                  </span>
                  <div className="bar">
                    <div
                      style={{
                        width: `${(p.hours / pmax) * 100}%`,
                        background: BAR_COLORS[i % BAR_COLORS.length],
                      }}
                    />
                  </div>
                  <b className="right num">{p.hours}</b>
                </div>
              ))}
              {!s.byProject.length && (
                <p className="muted">{t('No hours this month yet', 'ยังไม่มีชั่วโมงในเดือนนี้')}</p>
              )}
            </div>
          </div>
        </div>
      </div>
    </>
  );
}

const BAR_COLORS = ['var(--accent)', 'var(--green)', 'var(--blue)', 'var(--yellow)', 'var(--red)'];

type Draft = { task: Omit<TsRecord, 'date' | 'manHour'> | null; hours: number };

function DayCard({ day, month }: { day: TsDay; month: string }) {
  const [draft, setDraft] = useState<Draft[] | null>(null);
  const [busy, setBusy] = useState(false);
  const tasks = useTimesheetTasks(draft !== null);
  const editable = day.kind !== 'future';

  const refresh = () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: ['dashboard', 'timesheet', month] }),
      queryClient.invalidateQueries({ queryKey: ['dashboard', 'points'] }),
    ]);

  const startEdit = () =>
    setDraft(
      day.records
        // `__ot`: reported overtime, which is not a task.
        .filter((r) => r.pageId && r.pageId !== '__ot')
        .map(({ date: _, manHour, ...task }) => ({ task, hours: manHour })),
    );

  const save = async () => {
    if (!draft) return;
    const records: TsRecord[] = draft.flatMap(({ task, hours }) =>
      task && hours > 0 ? [{ ...task, date: day.date, manHour: Math.round(hours * 2) / 2 }] : [],
    );
    setBusy(true);
    try {
      await api.dashboard.setOverride(day.date, records);
      await refresh();
      setDraft(null);
      toast(
        t(
          "Saved this day's hours (kept on this machine, not sent to Notion)",
          'บันทึกชั่วโมงของวันนี้แล้ว (เก็บในเครื่อง ไม่ส่งไป Notion)',
        ),
      );
    } catch (e) {
      toast(errMsg(e), 'bad');
    } finally {
      setBusy(false);
    }
  };

  const reset = async () => {
    setBusy(true);
    try {
      await api.dashboard.clearOverride(day.date);
      await refresh();
      setDraft(null);
    } catch (e) {
      toast(errMsg(e), 'bad');
    } finally {
      setBusy(false);
    }
  };

  const draftTotal = draft?.reduce((s, x) => s + (x.hours || 0), 0) ?? 0;

  return (
    <div className="card" data-testid="ts-day">
      <div className="card-h">
        {dayShort(day.date)} {day.date.slice(0, 4)}
        <span className="sub">
          {weekdayLong(new Date(`${day.date}T12:00:00`))}
          {day.label ? ` · ${day.label}` : ''}
          {day.overridden ? t(' · edited by you', ' · แก้ไขเอง') : ''}
        </span>
        <b className="num" style={{ marginLeft: 'auto' }}>
          {hours(draft ? draftTotal : day.total)}
        </b>
        {editable && !draft && (
          <Button size="sm" variant="ghost" onClick={startEdit}>
            {t('Edit', 'แก้ไข')}
          </Button>
        )}
      </div>
      {draft ? (
        <div className="card-b ts-edit">
          {draft.map((x, i) => (
            <div key={i} className="row" style={{ gap: 8, marginBottom: 6 }}>
              <TaskPicker
                value={x.task}
                tasks={tasks.data}
                onPick={(task) => setDraft(draft.map((y, j) => (j === i ? { ...y, task } : y)))}
              />
              <input
                className="input num"
                type="number"
                aria-label={t('Hours', 'ชั่วโมง')}
                min={0}
                max={24}
                step={0.5}
                value={x.hours}
                style={{ width: 80 }}
                onChange={(e) =>
                  setDraft(
                    draft.map((y, j) => (j === i ? { ...y, hours: Number(e.target.value) } : y)),
                  )
                }
              />
              <Button
                size="sm"
                variant="ghost"
                aria-label={t('Delete row', 'ลบแถว')}
                onClick={() => setDraft(draft.filter((_, j) => j !== i))}
              >
                ×
              </Button>
            </div>
          ))}
          <div className="row" style={{ gap: 8, marginTop: 8 }}>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setDraft([...draft, { task: null, hours: 0 }])}
            >
              + {t('Add task', 'เพิ่มงาน')}
            </Button>
            <span className="muted" style={{ marginLeft: 'auto' }}>
              {day.dow >= 1 && day.dow <= 5 && draftTotal !== 8 && day.kind !== 'half'
                ? t('A work day should add up to 8 h', 'วันทำงานควรรวม 8 ชม.')
                : ''}
            </span>
            {day.overridden && (
              <Button size="sm" variant="ghost" disabled={busy} onClick={() => void reset()}>
                {t('Use automatic hours', 'ใช้ค่าอัตโนมัติ')}
              </Button>
            )}
            <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
              {t('Cancel', 'ยกเลิก')}
            </Button>
            <Button size="sm" variant="primary" disabled={busy} onClick={() => void save()}>
              {t('Save', 'บันทึก')}
            </Button>
          </div>
        </div>
      ) : day.records.length ? (
        <table className="t">
          <thead>
            <tr>
              <th>Task ID</th>
              <th>Project name</th>
              <th>Project code</th>
              <th className="right">Man-hour</th>
            </tr>
          </thead>
          <tbody>
            {day.records.map((r) => (
              <tr key={`${r.taskId}/${r.pageId}`}>
                <td className="mono" title={r.title}>
                  {r.taskId}
                </td>
                <td>{r.projectName}</td>
                <td className="mono">{r.projectCode}</td>
                <td className="right num">
                  <b>{r.manHour}</b>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <div className="card-b muted">{emptyText(day)}</div>
      )}
      {day.kind === 'empty' && !draft && (
        <div className="card-b">
          <Tag tone="yellow">
            {t(
              'No commit or changed task text found for this day · click "Edit" to enter hours yourself',
              'ไม่พบ commit หรือการแก้รายละเอียด task ในวันนี้ · กด "แก้ไข" เพื่อใส่ชั่วโมงเอง',
            )}
          </Tag>
        </div>
      )}
    </div>
  );
}

function emptyText(d: TsDay) {
  switch (d.kind) {
    case 'off':
      return t('Weekend, no OT', 'วันหยุดสุดสัปดาห์ ไม่มี OT');
    case 'leave':
      return t(`Leave (${d.label}) · 0 h`, `ลา (${d.label}) · 0 ชม.`);
    case 'holiday':
      return t(`Company holiday (${d.label}) · 0 h`, `วันหยุดบริษัท (${d.label}) · 0 ชม.`);
    case 'bd':
      return t('Break Down · in the office', 'Break Down · เข้าออฟฟิศ');
    case 'future':
      return t('This day is still ahead', 'ยังไม่ถึงวันนี้');
    default:
      return t('No data', 'ไม่มีข้อมูล');
  }
}

export default function TimesheetPage() {
  return (
    <div className="page dash-ts-page" data-testid="page-timesheet">
      <TimesheetView />
    </div>
  );
}
