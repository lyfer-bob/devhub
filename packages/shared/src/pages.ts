import { t } from './i18n.ts';

/** Every page, in sidebar order. `pnpm check:release` checks that docs/demo.html has the same. */
export const PAGE_IDS = [
  'home',
  'api',
  'git',
  'claude',
  'tasks',
  'calendar',
  'timesheet',
  'dashboard',
  'telegram',
  'connections',
] as const;

export type PageId = (typeof PAGE_IDS)[number];

export type PageGroup = 'general' | 'tools' | 'work' | 'connect';

/** Sidebar heading for a page group, in the current language. */
export function pageGroupLabel(g: PageGroup): string {
  switch (g) {
    case 'general':
      return t('General', 'ทั่วไป');
    case 'tools':
      return t('Tools', 'เครื่องมือ');
    case 'work':
      return t('Work', 'งาน');
    case 'connect':
      return t('Connect', 'เชื่อมต่อ');
  }
}

export interface PageMeta {
  id: PageId;
  path: string;
  name: string;
  /** English subtitle shown in the top bar crumb and the palette. */
  sub: string;
  /** Thai subtitle (shown instead of `sub` in Thai). */
  th: string;
  group: PageGroup;
  /** Two-key shortcut after pressing G (e.g. G then A → API). */
  goKey: string;
}

export const PAGES: readonly PageMeta[] = [
  {
    id: 'home',
    path: '/',
    name: 'Home',
    sub: 'Today at a glance',
    th: 'ภาพรวมวันนี้',
    group: 'general',
    goKey: 'h',
  },
  {
    id: 'api',
    path: '/collections', // not /api: that prefix belongs to the dev test server
    name: 'API Collection',
    sub: 'Replaces Postman',
    th: 'แทน Postman',
    group: 'tools',
    goKey: 'a',
  },
  {
    id: 'git',
    path: '/git',
    name: 'Git Viewer',
    sub: 'Replaces SourceTree',
    th: 'แทน SourceTree',
    group: 'tools',
    goKey: 'g',
  },
  {
    id: 'claude',
    path: '/claude',
    name: 'Claude Code',
    sub: 'AI assistant',
    th: 'สั่งงาน AI',
    group: 'tools',
    goKey: 'c',
  },
  {
    id: 'tasks',
    path: '/tasks',
    name: 'Tasks',
    sub: 'From Notion',
    th: 'จาก Notion',
    group: 'work',
    goKey: 't',
  },
  {
    id: 'calendar',
    path: '/calendar',
    name: 'Calendar',
    sub: 'Google Calendar',
    th: 'Google Calendar',
    group: 'work',
    goKey: 'l',
  },
  {
    id: 'timesheet',
    path: '/timesheet',
    name: 'Timesheet',
    sub: 'Monthly man-hours',
    th: 'Man-hour รายเดือน',
    group: 'work',
    goKey: 'm',
  },
  {
    id: 'dashboard',
    path: '/dashboard',
    name: 'Dashboard',
    sub: 'Overview + points',
    th: 'ภาพรวม + Point',
    group: 'work',
    goKey: 'd',
  },
  {
    id: 'telegram',
    path: '/telegram',
    name: 'Telegram Bot',
    sub: 'Control from your phone',
    th: 'สั่งงานจากมือถือ',
    group: 'connect',
    goKey: 'b',
  },
  {
    id: 'connections',
    path: '/connections',
    name: 'Connections',
    sub: 'All accounts and tokens',
    th: 'บัญชีและ token ทั้งหมด',
    group: 'connect',
    goKey: 'k',
  },
];

export function pageById(id: PageId): PageMeta {
  const page = PAGES.find((p) => p.id === id);
  if (!page) throw new Error(`Unknown page ${id}`);
  return page;
}

/** A page's subtitle in the current language. */
export const pageSub = (p: PageMeta): string => t(p.sub, p.th);
