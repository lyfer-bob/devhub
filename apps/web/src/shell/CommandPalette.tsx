import { useMemo, useState } from 'react';
import { Command } from 'cmdk';
import { useNavigate } from '@tanstack/react-router';
import { Icon, Kbd, type IconName } from '@devhub/ui';
import { PAGES, pageSub, t } from '@devhub/shared';
import { PAGE_ICON } from '../pages/meta';
import { useUi } from '../stores/ui';
import { useTheme } from '../stores/theme';
import { useLang } from '../stores/lang';
import { toast } from '../stores/toast';
import { api } from '../lib/api';
import { useGoto } from '../lib/goto';
import { usePaletteIndex, type IndexItem } from './paletteIndex';

type Group = 'page' | 'command' | 'task' | 'request' | 'session' | 'meeting' | 'repo';

/** Group heading in the current language. */
function groupLabel(g: Group): string {
  switch (g) {
    case 'page':
      return t('Go to page', 'ไปที่หน้า');
    case 'command':
      return t('Commands', 'คำสั่ง');
    case 'task':
      return 'Task';
    case 'request':
      return 'API request';
    case 'session':
      return 'Claude session';
    case 'meeting':
      return t('Meetings', 'ประชุม');
    case 'repo':
      return 'Repo';
  }
}

interface PaletteCommand {
  id: string;
  group: Group;
  title: string;
  sub: string;
  icon: IconName;
  keywords?: string[];
  run: () => void;
}

export function useCommands(): PaletteCommand[] {
  const navigate = useNavigate();
  const toggleTheme = useTheme((s) => s.toggle);
  const setWizard = useUi((s) => s.setWizard);
  const lang = useLang((s) => s.lang);
  const setLanguage = useLang((s) => s.setLanguage);
  return [
    ...PAGES.map<PaletteCommand>((p) => ({
      id: `go:${p.id}`,
      group: 'page',
      title: p.name,
      sub: pageSub(p),
      icon: PAGE_ICON[p.id],
      keywords: [p.id, `g ${p.goKey}`],
      run: () => void navigate({ to: p.path }),
    })),
    {
      id: 'cmd:theme',
      group: 'command',
      title: t('Toggle dark / light theme', 'สลับธีม มืด / สว่าง'),
      sub: 'Theme',
      icon: 'sun',
      keywords: ['theme', 'dark', 'light'],
      run: toggleTheme,
    },
    {
      id: 'cmd:lang',
      group: 'command',
      title: lang === 'th' ? 'Switch to English' : 'เปลี่ยนเป็นภาษาไทย',
      sub: 'Language / ภาษา',
      icon: 'globe',
      keywords: ['language', 'lang', 'english', 'thai', 'ภาษา', 'ไทย'],
      run: () => setLanguage(lang === 'th' ? 'en' : 'th'),
    },
    {
      id: 'cmd:wizard',
      group: 'command',
      title: t('Open setup wizard', 'เปิด Setup wizard'),
      sub: 'Connections',
      icon: 'wand',
      keywords: ['setup', 'wizard', 'connect'],
      run: () => setWizard(true),
    },
    {
      id: 'cmd:shortcuts',
      group: 'command',
      title: t('All keyboard shortcuts', 'คีย์ลัดทั้งหมด'),
      sub: '?',
      icon: 'search',
      keywords: ['shortcut', 'keyboard', 'hotkey', 'คีย์ลัด'],
      run: () => useUi.getState().setShortcuts(true),
    },
    {
      id: 'cmd:sync-notion',
      group: 'command',
      title: t('Sync tasks from Notion now', 'ซิงก์ task จาก Notion ตอนนี้'),
      sub: 'Tasks',
      icon: 'tasks',
      keywords: ['sync', 'notion', 'refresh'],
      run: () =>
        void api.tasks.sync().then(
          () => toast(t('Notion synced', 'ซิงก์ Notion แล้ว')),
          () => toast(t('Notion sync failed', 'ซิงก์ Notion ไม่สำเร็จ'), 'bad'),
        ),
    },
    {
      id: 'cmd:sync-calendar',
      group: 'command',
      title: t('Sync Google Calendar now', 'ซิงก์ Google Calendar ตอนนี้'),
      sub: 'Calendar',
      icon: 'cal',
      keywords: ['sync', 'calendar', 'google', 'meet'],
      run: () =>
        void api.calendar.sync().then(
          () => toast(t('Calendar synced', 'ซิงก์ปฏิทินแล้ว')),
          () => toast(t('Calendar sync failed', 'ซิงก์ปฏิทินไม่สำเร็จ'), 'bad'),
        ),
    },
    {
      id: 'cmd:tg-off',
      group: 'command',
      title: t('Turn off Telegram bot now', 'ปิด Telegram bot ทันที'),
      sub: 'Kill switch',
      icon: 'tg',
      keywords: ['telegram', 'bot', 'kill', 'stop', 'off'],
      run: () =>
        void api.telegram.setEnabled(false).then(
          () => toast(t('Telegram bot turned off', 'ปิด Telegram bot แล้ว')),
          () => toast(t('Could not turn off the bot', 'ปิด bot ไม่สำเร็จ'), 'bad'),
        ),
    },
  ];
}

const KIND: Record<IndexItem['kind'], { group: Group; icon: IconName }> = {
  task: { group: 'task', icon: 'tasks' },
  request: { group: 'request', icon: 'api' },
  session: { group: 'session', icon: 'claude' },
  meeting: { group: 'meeting', icon: 'cal' },
  repo: { group: 'repo', icon: 'git' },
};
/** Per group: keeps the list short so the palette stays instant with thousands of items. */
const MAX_PER_GROUP = 8;
const GROUPS: Group[] = ['page', 'command', 'task', 'request', 'session', 'meeting', 'repo'];

function itemKey(i: IndexItem) {
  return i.kind === 'request' ? `${i.kind}:${i.collectionId}:${i.id}` : `${i.kind}:${i.id}`;
}

/** Simple, fast pre-filter: every word must appear in the title or subtitle. */
export function searchIndex(items: IndexItem[], q: string): IndexItem[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const count: Partial<Record<IndexItem['kind'], number>> = {};
  const out: IndexItem[] = [];
  for (const i of items) {
    if ((count[i.kind] ?? 0) >= MAX_PER_GROUP) continue;
    const hay = `${i.title} ${i.sub}`.toLowerCase();
    if (words.every((w) => hay.includes(w))) {
      out.push(i);
      count[i.kind] = (count[i.kind] ?? 0) + 1;
    }
  }
  return out;
}

export function CommandPalette() {
  const open = useUi((s) => s.paletteOpen);
  const setOpen = useUi((s) => s.setPalette);
  const commands = useCommands();
  const goto = useGoto();
  const [search, setSearch] = useState('');
  const index = usePaletteIndex(open);

  const found = useMemo(
    () => (search.trim().length >= 2 ? searchIndex(index.data ?? [], search) : []),
    [index.data, search],
  );

  const entries: PaletteCommand[] = [
    ...commands,
    ...found.map<PaletteCommand>((i) => ({
      id: itemKey(i),
      group: KIND[i.kind].group,
      title: i.kind === 'request' ? `${i.method} ${i.title}` : i.title,
      sub: i.sub,
      icon: KIND[i.kind].icon,
      // Already matched by searchIndex: make sure cmdk keeps it.
      keywords: [search],
      run: () => {
        if (i.kind === 'task') goto.task(i.id);
        else if (i.kind === 'request') void goto.request(i.collectionId, i.id);
        else if (i.kind === 'session') goto.session(i.projectId, i.id);
        else if (i.kind === 'meeting') goto.meeting(i.url);
        else goto.repo(i.id);
      },
    })),
  ];

  return (
    <Command.Dialog
      open={open}
      onOpenChange={(o) => {
        setOpen(o);
        if (!o) setSearch('');
      }}
      label="Command palette"
      overlayClassName="overlay"
      contentClassName="palette"
      loop
    >
      <Command.Input
        placeholder={t(
          'Type a page, task, request or command…',
          'พิมพ์ชื่อหน้า, task, request หรือคำสั่ง…',
        )}
        autoFocus
        value={search}
        onValueChange={setSearch}
      />
      <Command.List>
        <Command.Empty>
          {index.isFetching && search.trim().length >= 2
            ? t('Searching…', 'กำลังค้นหา…')
            : t('No results', 'ไม่พบผลลัพธ์')}
        </Command.Empty>
        {GROUPS.map((g) => {
          const list = entries.filter((c) => c.group === g);
          if (!list.length) return null;
          return (
            <Command.Group key={g} heading={groupLabel(g)}>
              {list.map((c) => (
                <Command.Item
                  key={c.id}
                  value={`${c.id} ${c.title} ${c.sub}`}
                  keywords={c.keywords}
                  onSelect={() => {
                    setOpen(false);
                    setSearch('');
                    c.run();
                  }}
                >
                  <Icon name={c.icon} />
                  <span className="pal-title">{c.title}</span>
                  <span className="muted pal-sub" style={{ fontSize: 'var(--fs-sm)' }}>
                    {c.sub}
                  </span>
                  <Kbd>↵</Kbd>
                </Command.Item>
              ))}
            </Command.Group>
          );
        })}
      </Command.List>
    </Command.Dialog>
  );
}
