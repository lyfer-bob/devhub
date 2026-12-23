import { useEffect, useRef, useState } from 'react';
import { t, type PageId, type PersonChoice, type PersonScope } from '@devhub/shared';
import { Icon, Input, Segmented } from '@devhub/ui';
import { usePeople } from '../features/dashboard/queries';
import { useDashTab } from '../features/dashboard/tab';
import { choiceOf, usePerson } from '../stores/person';
import { useCurrentPage } from './useCurrentPage';

const SCOPE_NAME: Record<PersonScope, () => string> = {
  home: () => t('Home', 'หน้าแรก'),
  tasks: () => 'Tasks',
  overview: () => t('Overview', 'ภาพรวม'),
  points: () => t('Sprint points', 'Point ของ sprint'),
};

/** Pages without tasks or points have nobody to pick. */
function useScope(): PersonScope | null {
  const page: PageId = useCurrentPage().id;
  const tab = useDashTab((s) => s.tab);
  if (page === 'dashboard') return tab === 'pts' ? 'points' : 'overview';
  return page === 'home' || page === 'tasks' ? page : null;
}

/** Top bar: whose tasks and points to show, on every page or only on this one. */
export function PersonPicker() {
  const scope = useScope();
  const people = usePeople(scope !== null);
  // Nothing to pick before Notion's tasks (and their people property) are set up.
  if (!scope || !people.data?.property) return null;
  return (
    <Picker key={scope} scope={scope} people={people.data.people} filtered={people.data.filtered} />
  );
}

function Picker({
  scope,
  people,
  filtered,
}: {
  scope: PersonScope;
  people: { id: string; name: string; me: boolean }[];
  filtered: string[];
}) {
  const filter = usePerson((s) => s.filter);
  const { pickAll, pickPage, follow } = usePerson.getState();
  const choice = choiceOf(filter, scope);
  const apart = scope in filter.pages;
  const [open, setOpen] = useState(false);
  const [here, setHere] = useState(apart);
  const [q, setQ] = useState('');
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const onKey = useRef<(e: KeyboardEvent) => void>(() => undefined);

  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    // On the document: in WebKit a clicked button takes no focus, so keys would miss the menu.
    const keys = (e: KeyboardEvent) => onKey.current(e);
    document.addEventListener('pointerdown', outside);
    document.addEventListener('keydown', keys, true);
    return () => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('keydown', keys, true);
    };
  }, [open]);

  const everyone = t('Everyone', 'ทุกคน');
  // Never chosen: say what the Tasks filter's own condition already narrows to.
  const name =
    choice === undefined
      ? filtered.length
        ? filtered.slice(0, 2).join(', ') + (filtered.length > 2 ? ` +${filtered.length - 2}` : '')
        : everyone
      : (choice?.name ?? everyone);
  const page = SCOPE_NAME[scope]();

  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  const pick = (c: PersonChoice) => {
    if (here) pickPage(scope, c);
    else pickAll(c);
    close();
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
      return;
    }
    const rows = [...(root.current?.querySelectorAll<HTMLElement>('.person-row') ?? [])];
    const i = rows.indexOf(document.activeElement as HTMLElement);
    // Enter in the search box takes the first match.
    if (e.key === 'Enter' && i < 0 && q.trim() && (e.target as HTMLElement).tagName === 'INPUT') {
      e.preventDefault();
      rows[0]?.click();
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const next = e.key === 'ArrowDown' ? i + 1 : i < 0 ? -1 : i - 1;
    rows.at(next % rows.length)?.focus();
  };

  useEffect(() => {
    onKey.current = onKeyDown;
  });

  const find = q.trim().toLowerCase();
  const shown = people.filter((p) => p.name.toLowerCase().includes(find));
  const row = (id: string, label: string, on: boolean, c: PersonChoice, note?: string) => (
    <button
      key={id}
      type="button"
      role="menuitemradio"
      aria-checked={on}
      className="person-row"
      onClick={() => pick(c)}
    >
      <span className="person-name">{label}</span>
      {note && <span className="muted">{note}</span>}
      <span className="person-check" aria-hidden>
        {on ? '✓' : ''}
      </span>
    </button>
  );

  return (
    <div className="person-picker" ref={root}>
      <button
        ref={trigger}
        type="button"
        className={`person-btn${choice ? ' on' : ''}`}
        data-testid="person-picker"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={t(`Tasks and points of: ${name}`, `Task และ point ของ: ${name}`)}
        title={t('Whose tasks and points to show', 'เลือกว่าจะดู task และ point ของใคร')}
        onClick={() => {
          setHere(apart);
          setQ('');
          setOpen(!open);
        }}
      >
        <Icon name="user" size={13} />
        <span className="person-name">{name}</span>
        {apart && <span className="person-only">{t('this page', 'หน้านี้')}</span>}
        <span className="muted" aria-hidden>
          ▾
        </span>
      </button>
      {open && (
        <div className="person-menu" data-testid="person-menu">
          <Segmented
            label={t('Where the choice applies', 'ใช้ตัวเลือกนี้กับ')}
            value={here ? 'page' : 'all'}
            onChange={(v) => setHere(v === 'page')}
            options={[
              { value: 'all', label: t('All pages', 'ทุกหน้า') },
              { value: 'page', label: t(`Only ${page}`, `เฉพาะ ${page}`) },
            ]}
          />
          <Input
            autoFocus
            className="person-find"
            aria-label={t('Find a person', 'ค้นหาคน')}
            placeholder={t('Find a person…', 'ค้นหาคน…')}
            value={q}
            onChange={(e) => setQ(e.target.value)}
          />
          <div className="person-list" role="menu" aria-label={t('Person', 'คน')}>
            {!find && row('everyone', everyone, choice === null, null)}
            {shown.map((p) =>
              row(
                p.id,
                p.name,
                choice?.id === p.id,
                { id: p.id, name: p.name },
                p.me ? t('you', 'คุณ') : undefined,
              ),
            )}
            {!shown.length && (
              <p className="muted person-none">{t('Nobody with that name', 'ไม่พบชื่อนี้')}</p>
            )}
          </div>
          {apart && (
            <button
              type="button"
              className="person-follow"
              onClick={() => {
                follow(scope);
                close();
              }}
            >
              {t('Use the same person as the other pages', 'ใช้คนเดียวกับหน้าอื่น')}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
