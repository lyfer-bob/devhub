import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { dateFormat } from '@devhub/shared';
import { api } from '../../lib/api';

export const monthKey = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;

const parts = (ym: string) => ym.split('-').map(Number) as [number, number, number?];
const firstOf = (ym: string) => {
  const [y, m] = parts(ym);
  return new Date(y, m - 1, 1);
};

/** "November 2026" / "พฤศจิกายน 2026" */
export const monthTitle = (ym: string) =>
  dateFormat({ month: 'long', year: 'numeric' }).format(firstOf(ym));
/** "Nov 2026" / "พ.ย. 2026" */
export const monthShort = (ym: string) => {
  const d = firstOf(ym);
  return `${dateFormat({ month: 'short' }).format(d)} ${d.getFullYear()}`;
};
/** "21 Nov" / "21 พ.ย." from YYYY-MM-DD */
export const dayShort = (iso: string) => {
  const [y, m, d] = parts(iso);
  return `${d} ${dateFormat({ month: 'short' }).format(new Date(y, m - 1, d ?? 1))}`;
};

export function shiftMonth(ym: string, n: number) {
  const [y, m] = parts(ym);
  return monthKey(new Date(y, m - 1 + n, 1));
}

export function useTimesheet(month: string, enabled = true) {
  return useQuery({
    queryKey: ['dashboard', 'timesheet', month],
    queryFn: () => api.dashboard.timesheet(month),
    staleTime: 60_000,
    retry: false,
    enabled,
  });
}

/** Every task, for picking one by hand (a day being edited). */
export function useTimesheetTasks(enabled: boolean) {
  return useQuery({
    queryKey: ['dashboard', 'timesheet-tasks'],
    queryFn: api.dashboard.timesheetTasks,
    staleTime: 60_000,
    enabled,
  });
}

/** Everyone the person filter can pick. */
export function usePeople(enabled = true) {
  return useQuery({
    queryKey: ['dashboard', 'people'],
    queryFn: api.dashboard.people,
    staleTime: 60_000,
    retry: false,
    enabled,
  });
}

// `person` is a value of `personParam`. While another person's numbers are on their way the last
// ones stay on screen (`isPlaceholderData`, dimmed), so switching never flashes an empty page.

export function useOverview(person = '') {
  return useQuery({
    queryKey: ['dashboard', 'overview', person],
    queryFn: () => api.dashboard.overview(person),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
    retry: false,
  });
}

export function usePoints(offset: number, person = '', enabled = true) {
  return useQuery({
    queryKey: ['dashboard', 'points', offset, person],
    queryFn: () => api.dashboard.points(offset, person),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
    retry: false,
    enabled,
  });
}

/** Saves a Blob as a file. */
export function saveBlob(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}
