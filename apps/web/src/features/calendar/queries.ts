import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { t, upcoming } from '@devhub/shared';
import { api } from '../../lib/api';
import { toast } from '../../stores/toast';
import { useServerStatus } from '../../stores/server';
import { dueForReminder, hhmm } from './model';

export const calKey = ['calendar', 'state'] as const;

/** Cached events from the core (it syncs every 5 minutes and pushes `calendar.changed`). */
export function useCalendar() {
  const hasSession = useServerStatus((s) => s.status !== 'no-session');
  return useQuery({
    queryKey: calKey,
    queryFn: api.calendar.state,
    staleTime: 60_000,
    enabled: hasSession,
  });
}

/** Re-render every `ms` so "in 12 minutes" stays current. */
export function useNow(ms = 30_000) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(id);
  }, [ms]);
  return now;
}

export function useNextMeeting() {
  const q = useCalendar();
  const now = useNow();
  const next = q.data?.connected ? (upcoming(q.data.events, now)[0] ?? null) : null;
  return { next, now };
}

/** Opens Meet / Calendar links in a new browser tab (system browser in the desktop app). */
export function openExternal(url: string) {
  if (!/^https:\/\//.test(url)) return;
  window.open(url, '_blank', 'noopener,noreferrer');
}

const fired = new Set<string>();

/** Toast (and a system notification, if allowed) 5 minutes before each meeting. */
export function useMeetingReminders() {
  const q = useCalendar();
  const now = useNow(20_000);
  useEffect(() => {
    if (!q.data?.connected) return;
    for (const e of dueForReminder(q.data.events, now, fired)) {
      fired.add(e.id);
      const msg = t(
        `${e.title} starts at ${hhmm(e.start)} (in 5 min)`,
        `${e.title} เริ่ม ${hhmm(e.start)} (อีก 5 นาที)`,
      );
      toast(msg, 'warn', 15_000);
      if (typeof Notification !== 'undefined' && Notification.permission === 'granted')
        new Notification(t('Meeting starting soon', 'ประชุมกำลังจะเริ่ม'), { body: msg, tag: e.id });
    }
  }, [q.data, now]);
}
