import { useEffect, useState } from 'react';
import { t, type Activity, type RunInfo } from '@devhub/shared';
import { api } from '../../lib/api';
import { toast } from '../../stores/toast';
import { useClaude } from './store';
import { errMsg, fmtElapsed } from './util';

/** Most calls (reads, searches) end at once: showing them would only make the bar flicker. */
export const SHOW_AFTER_MS = 1000;

/** What to list at `now`: background tasks, and calls of this turn that take a while. */
export const visibleActivity = (list: Activity[], now: number) =>
  list.filter((a) => a.background || now - a.startedAt >= SHOW_AFTER_MS);

function Row({ runId, item, now }: { runId: string; item: Activity; now: number }) {
  const [stopping, setStopping] = useState(false);
  const title = item.description || item.detail || item.name;
  const stop = async () => {
    setStopping(true);
    try {
      // The row goes away once Claude Code reports that it stopped.
      if (item.background) await api.claude.stopTask(runId, item.id);
      else await api.claude.interrupt(runId);
    } catch (e) {
      toast(errMsg(e), 'bad');
      setStopping(false);
    }
  };
  const stopLabel = item.background
    ? t(`Stop ${title}`, `หยุด ${title}`)
    : t(`Stop ${title} and Claude's turn`, `หยุด ${title} และหยุด Claude รอบนี้`);
  return (
    <li className="run-row" data-testid="running-row">
      <span className="live-dot" />
      <span className="run-text" title={item.detail || title}>
        <span className="run-title">{title}</span>
        {item.detail && item.detail !== title && (
          <span className="run-detail mono">{item.detail}</span>
        )}
      </span>
      <span className="run-kind">
        {item.name}
        {item.background && ` · ${t('background', 'เบื้องหลัง')}`}
      </span>
      <span className="run-time num">{fmtElapsed(now - item.startedAt)}</span>
      <button
        type="button"
        className="run-stop"
        title={stopLabel}
        aria-label={stopLabel}
        disabled={stopping}
        onClick={() => void stop()}
      >
        <span aria-hidden="true" />
      </button>
    </li>
  );
}

/** What Claude is running in this session, like Claude Code: name, elapsed time and Stop. */
export function RunningBar({ run }: { run: RunInfo }) {
  const open = useClaude((s) => s.showRunning);
  const [now, setNow] = useState(() => Date.now());
  const some = run.activity.length > 0;
  useEffect(() => {
    if (!some) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [some]);
  const shown = visibleActivity(run.activity, now);
  if (!shown.length) return null;
  const oldest = Math.min(...shown.map((a) => a.startedAt));
  return (
    <section className="running" aria-label={t('Running now', 'กำลังรันอยู่')} data-testid="running">
      <button
        type="button"
        className="run-toggle"
        aria-expanded={open}
        onClick={() => useClaude.setState({ showRunning: !open })}
      >
        <span className="live-dot" />
        {t(`${shown.length} running`, `กำลังรัน ${shown.length} รายการ`)}
        {!open && <span className="muted num">{fmtElapsed(now - oldest)}</span>}
        <span className="run-chev" aria-hidden="true">
          {open ? '▾' : '▸'}
        </span>
      </button>
      {open && (
        <ul className="run-list">
          {shown.map((a) => (
            <Row key={a.id} runId={run.id} item={a} now={now} />
          ))}
        </ul>
      )}
    </section>
  );
}
