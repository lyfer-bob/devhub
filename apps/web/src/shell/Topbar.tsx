import { useCurrentPage } from './useCurrentPage';
import { LangSwitch } from './LangSwitch';
import { PersonPicker } from './PersonPicker';
import { useServerStatus } from '../stores/server';
import { pageSub, t, until } from '@devhub/shared';
import { useNextMeeting, openExternal } from '../features/calendar/queries';
import { hhmm } from '../features/calendar/model';

/** "Sprint review · 14:00 · in 12 min [Join]" — only within the next 12 hours. */
function NextMeetingPill() {
  const { next, now } = useNextMeeting();
  if (!next || Date.parse(next.start) - now > 12 * 3_600_000) return null;
  return (
    <div className="meet-pill" data-testid="next-meeting" title={next.title}>
      <span className="pill-t">
        {next.title} · {hhmm(next.start)} · {until(next.start, now)}
      </span>
      {next.meetUrl && <button onClick={() => openExternal(next.meetUrl!)}>Join</button>}
    </div>
  );
}

const statusLabel = () =>
  ({
    online: t('Ready', 'พร้อมใช้งาน'),
    connecting: t('Starting…', 'กำลังเริ่ม…'),
    offline: t('Not connected', 'ไม่ได้เชื่อมต่อ'),
    'no-session': t('No session', 'ไม่มี session'),
  }) as const;

export function Topbar() {
  const page = useCurrentPage();
  const status = useServerStatus((s) => s.status);
  const dot = status === 'online' ? '' : status === 'connecting' ? ' warn' : ' bad';
  return (
    <header className="topbar">
      <h1>{page.name}</h1>
      <span className="crumb">· {pageSub(page)}</span>
      <div className="top-right">
        <PersonPicker />
        <NextMeetingPill />
        <span className="row hint" data-testid="server-status" data-status={status}>
          <span className={`dot${dot}`} />
          {statusLabel()[status]}
        </span>
        <LangSwitch />
      </div>
    </header>
  );
}
