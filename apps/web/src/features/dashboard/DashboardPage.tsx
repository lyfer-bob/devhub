import { useState } from 'react';
import { count, t, type PointsResponse } from '@devhub/shared';
import { Button, Segmented, Spinner } from '@devhub/ui';
import { errMsg } from '../claude/util';
import { toast } from '../../stores/toast';
import { dayShort, usePoints } from './queries';
import { NotMapped, notMapped } from './common';
import { OverviewView } from './Overview';
import './dashboard.css';
type Tab = 'ov' | 'pts';

export default function DashboardPage() {
  const [tab, setTab] = useState<Tab>('ov');
  return (
    <div className="page" data-testid="page-dashboard">
      <div className="row between" style={{ marginBottom: 14 }}>
        <Segmented
          label={t('Dashboard view', 'มุมมอง dashboard')}
          value={tab}
          onChange={setTab}
          options={[
            { value: 'ov', label: t('Overview', 'ภาพรวม') },
            { value: 'pts', label: t('Sprint points', 'Point ของ sprint') },
          ]}
        />
        <span className="muted">
          {t(
            'Computed from Notion data + activity in the app · never written back to Notion',
            'คำนวณจากข้อมูล Notion + กิจกรรมในแอป · ไม่เขียนกลับ Notion',
          )}
        </span>
      </div>
      {tab === 'ov' ? <OverviewView /> : <PointsView />}
    </div>
  );
}

// --- Points ------------------------------------------------------------------------------

/** Plain-text summary to copy, e.g. "Sprint 101 (total 18 points)" + one line per task. */
export function pointsSummary(p: PointsResponse): string {
  const lines = p.tasks.map((x) => `${x.taskId || x.title}  ${x.points}  ${t('points', 'point')}`);
  // Break Down days earn no points; say what was done on them anyway.
  const bd = p.breakdown.map((d) => {
    const [, m, day] = d.date.split('-');
    const done = d.tasks.map((x) => x.taskId || x.title).join(', ') || t('no tasks', 'ไม่มี task');
    return `${day}/${m}: ${done}`;
  });
  const bdPart = bd.length
    ? ['', t('Break Down days (no points):', 'วัน Break Down (ไม่นับ point):'), ...bd]
    : [];
  const head = t(
    `Sprint ${p.sprint.number} (total ${p.total} points)`,
    `Sprint ${p.sprint.number} (รวม ${p.total} point)`,
  );
  return [head, '', ...lines, ...bdPart].join('\n');
}

async function copySummary(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast(t('Points summary copied', 'คัดลอกสรุป point แล้ว'), 'ok');
  } catch (e) {
    toast(errMsg(e), 'bad');
  }
}

function PointsView() {
  const [offset, setOffset] = useState(0);
  const q = usePoints(offset);
  const [open, setOpen] = useState<string | null>(null);
  if (q.isPending) return <Spinner />;
  if (q.error)
    return notMapped(q.error) ? <NotMapped /> : <p className="status-bad">{errMsg(q.error)}</p>;
  const p: PointsResponse = q.data;
  const prev = p.history.at(-2)?.points ?? 0;
  const delta = p.total - prev;
  const top = p.tasks[0];
  const cap = p.capacity;
  const hmax = Math.max(1, ...p.history.map((h) => Math.max(h.points, h.capacity)));
  const off = [
    cap.halfDays && t(`Half-day leave ${cap.halfDays}`, `ลาครึ่งวัน ${cap.halfDays}`),
    cap.leaveDays && t(`Leave ${cap.leaveDays}`, `ลา ${cap.leaveDays}`),
    cap.holidays && t(`Holiday ${cap.holidays}`, `หยุด ${cap.holidays}`),
    cap.bdDays && `BD ${cap.bdDays}`,
  ].filter(Boolean);

  return (
    <>
      <div className="row" style={{ gap: 8, marginBottom: 12 }}>
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Previous sprint', 'sprint ก่อน')}
          onClick={() => setOffset(offset - 1)}
        >
          ‹
        </Button>
        <b data-testid="sprint-title">Sprint {p.sprint.number}</b>
        <span className="muted">
          {dayShort(p.sprint.start)} – {dayShort(p.sprint.end)}
          {p.isCurrent ? t(' · current sprint', ' · sprint ปัจจุบัน') : ''}
        </span>
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Next sprint', 'sprint ถัดไป')}
          disabled={offset >= 0}
          onClick={() => setOffset(offset + 1)}
        >
          ›
        </Button>
      </div>
      <div className="grid g4">
        <div className="card stat" data-testid="pts-total">
          <div className="lbl">
            {t(`Sprint ${p.sprint.number} points`, `Point รวม Sprint ${p.sprint.number}`)}
          </div>
          <div className="val num">
            {p.total}
            <small>/ {cap.points} pt</small>
          </div>
          <div className={`hint${delta > 0 ? ' up' : ''}`}>
            {delta === 0
              ? t('Same as the previous sprint', 'เท่ากับ sprint ก่อน')
              : t(
                  `${delta > 0 ? '↑' : '↓'} ${Math.abs(delta)} pt vs the previous sprint`,
                  `${delta > 0 ? '↑' : '↓'} ${Math.abs(delta)} pt จาก sprint ก่อน`,
                )}
          </div>
        </div>
        <div className="card stat" data-testid="pts-capacity">
          <div className="lbl">{t('Sprint capacity', 'Point ที่ทำได้ใน sprint')}</div>
          <div className="val num">
            {cap.points}
            <small>pt</small>
          </div>
          <div className="hint">
            {t(count(cap.fullDays, 'day'), `${cap.fullDays} วัน`)} × {p.config.dayPoints}
            {cap.halfDays ? t(` + half day ${cap.halfDays}`, ` + ครึ่งวัน ${cap.halfDays}`) : ''}
            {cap.ot ? ` + OT ${cap.ot}` : ''}
            {off.length ? ` · ${off.join(' · ')}` : ''}
            {cap.unassigned
              ? t(
                  ` · ${cap.unassigned} pt not assigned to a task yet`,
                  ` · ยังไม่มี task รับ ${cap.unassigned} pt`,
                )
              : ''}
          </div>
        </div>
        <div className="card stat">
          <div className="lbl">{t('Tasks with points', 'Task ที่มี point')}</div>
          <div className="val num">
            {p.tasks.length}
            <small>{t(p.tasks.length === 1 ? 'task' : 'tasks', 'งาน')}</small>
          </div>
          <div className="hint">
            {t(`of ${count(p.totalTasks, 'task')}`, `จากทั้งหมด ${p.totalTasks} งาน`)}
          </div>
        </div>
        <div className="card stat">
          <div className="lbl">{t('Largest task', 'Task ใหญ่สุด')}</div>
          <div className="val num">
            {top ? top.points : '–'}
            <small>pt</small>
          </div>
          <div className="hint mono">{top?.taskId ?? '—'}</div>
        </div>
      </div>
      <div className="grid mt dash-pts">
        <div className="card">
          <div className="card-h">{t('Points, last 5 sprints', 'Point ย้อนหลัง 5 sprint')}</div>
          <div className="card-b">
            <svg
              viewBox="0 0 320 170"
              width="100%"
              role="img"
              aria-label={t('Points, last 5 sprints', 'Point ย้อนหลัง 5 sprint')}
              data-testid="pts-chart"
            >
              {p.history.map((h, i) => {
                const bh = (h.points / hmax) * 120;
                const x = 20 + i * 60;
                const cur = h.number === p.sprint.number;
                const ch = (h.capacity / hmax) * 120;
                return (
                  <g key={h.number}>
                    <rect
                      x={x - 3}
                      y={140 - ch}
                      width={42}
                      height={Math.max(ch, 1)}
                      rx={6}
                      fill="none"
                      stroke="var(--muted)"
                      strokeOpacity={0.6}
                      strokeDasharray="3 3"
                      data-cap
                    >
                      <title>{t(`Capacity ${h.capacity} pt`, `ทำได้ ${h.capacity} pt`)}</title>
                    </rect>
                    <rect
                      x={x}
                      y={140 - bh}
                      width={36}
                      height={Math.max(bh, 1)}
                      rx={5}
                      fill={cur ? 'var(--accent)' : 'var(--panel3)'}
                    />
                    <text
                      x={x + 18}
                      y={132 - Math.max(bh, ch)}
                      textAnchor="middle"
                      fontSize={9}
                      fill="var(--text)"
                      fontWeight={600}
                    >
                      {h.points}/{h.capacity}
                    </text>
                    <text x={x + 18} y={158} textAnchor="middle" fontSize={9} fill="var(--muted)">
                      S{h.number}
                    </text>
                  </g>
                );
              })}
            </svg>
          </div>
        </div>
        <div className="card">
          <div className="card-h">
            {t('Points per task', 'Point ต่อ task')}
            <span className="sub">
              {t(
                `${p.config.dayPoints} pt a day (half day ${p.config.dayPoints / 2}, OT h ÷ ${8 / p.config.dayPoints}) split by hours × difficulty · in steps of 0.25`,
                `วันละ ${p.config.dayPoints} pt (ครึ่งวัน ${p.config.dayPoints / 2}, OT ชม. ÷ ${8 / p.config.dayPoints}) แบ่งตามชั่วโมง × ความยาก · ทีละ 0.25`,
              )}
              {p.config.pointStatuses.length
                ? t(
                    ` · the current sprint counts only ${p.config.pointStatuses.join(' / ')}`,
                    ` · sprint ปัจจุบันนับเฉพาะ ${p.config.pointStatuses.join(' / ')}`,
                  )
                : ''}
              {p.difficultyProperty
                ? t(
                    ` · difficulty from "${p.difficultyProperty}"`,
                    ` · ความยากจาก "${p.difficultyProperty}"`,
                  )
                : ''}
            </span>
          </div>
          {p.tasks.length ? (
            <table className="t" data-testid="pts-table">
              <thead>
                <tr>
                  <th>Task</th>
                  <th className="right">{t('Actual h', 'ชม. จริง')}</th>
                  <th className="right">{t('Days', 'วัน')}</th>
                  <th className="right">{t('Difficulty', 'ความยาก')}</th>
                  <th className="right">Point</th>
                </tr>
              </thead>
              <tbody>
                {p.tasks.map((task) => (
                  <PointRow
                    key={task.pageId}
                    task={task}
                    open={open === task.pageId}
                    toggle={() => setOpen(open === task.pageId ? null : task.pageId)}
                  />
                ))}
              </tbody>
            </table>
          ) : (
            <div className="card-b muted">
              {t('No tasks with hours in this sprint yet', 'ยังไม่มีงานที่มีชั่วโมงใน sprint นี้')}
            </div>
          )}
        </div>
      </div>
      <div className="card mt" data-testid="pts-summary">
        <div className="card-h">
          {t('Points summary for your lead', 'สรุป point สำหรับส่งหัวหน้า')}
          <Button
            size="sm"
            variant="ghost"
            style={{ marginLeft: 'auto' }}
            disabled={!p.tasks.length}
            onClick={() => void copySummary(pointsSummary(p))}
          >
            Copy
          </Button>
        </div>
        <pre className="card-b mono pts-summary">{pointsSummary(p)}</pre>
      </div>
    </>
  );
}

function PointRow({
  task,
  open,
  toggle,
}: {
  task: PointsResponse['tasks'][number];
  open: boolean;
  toggle: () => void;
}) {
  return (
    <>
      <tr
        className="clickable"
        onClick={toggle}
        title={t('How the points were worked out', 'ดูที่มาของ point')}
      >
        <td>
          <span className="mono muted">{task.taskId}</span> {task.title}
        </td>
        <td className="right num">{task.hours}</td>
        <td className="right num">{task.days}</td>
        <td className="right num">
          {task.difficulty.value}
          {task.difficulty.source !== 'notion' && (
            <span className="muted" title={task.difficulty.why}>
              {' '}
              (
              {task.difficulty.source === 'estimated'
                ? t('estimated', 'ประเมิน')
                : t('default', 'ค่าเริ่มต้น')}
              )
            </span>
          )}
        </td>
        <td className="right">
          <span className="tag accent num" style={{ fontSize: 'var(--fs-sm)' }}>
            {task.points} pt
          </span>
        </td>
      </tr>
      {open && (
        <tr className="why-row">
          <td colSpan={5}>
            <ul data-testid="pts-why">
              {task.why.map((w) => (
                <li key={w}>{w}</li>
              ))}
            </ul>
          </td>
        </tr>
      )}
    </>
  );
}
