import { dateFormat, t } from './i18n.ts';

/** Relative time, matching docs/demo.html ("10 min", "2 h", "yesterday", "3 days"). */
export function relativeTime(unixSeconds: number, now: number = Date.now()): string {
  const diff = Math.max(0, Math.floor(now / 1000 - unixSeconds));
  if (diff < 60) return t('just now', 'เมื่อสักครู่');
  if (diff < 3600) return t(`${Math.floor(diff / 60)} min`, `${Math.floor(diff / 60)} นาที`);
  if (diff < 86_400) return t(`${Math.floor(diff / 3600)} h`, `${Math.floor(diff / 3600)} ชม.`);
  const days = Math.floor(diff / 86_400);
  if (days === 1) return t('yesterday', 'เมื่อวาน');
  if (days < 30) return t(`${days} days`, `${days} วัน`);
  // One cached formatter: thousands of rows on the Git page call this.
  return dateFormat({ day: 'numeric', month: 'short', year: '2-digit' }).format(unixSeconds * 1000);
}
