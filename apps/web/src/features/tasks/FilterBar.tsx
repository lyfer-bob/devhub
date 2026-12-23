import { useState } from 'react';
import { create } from 'zustand';
import { useQuery } from '@tanstack/react-query';
import {
  t,
  type FilterCond,
  type PropertyMeta,
  type TaskBoard,
  type TaskFilter,
} from '@devhub/shared';
import { Button, Segmented } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { knownPeople } from './model';
import { tk } from './queries';

const KIND_OF: Record<string, FilterCond['kind']> = {
  checkbox: 'checked',
  status: 'option',
  select: 'option',
  multi_select: 'option',
  people: 'person',
  relation: 'related',
};
const OPTION_TYPES = ['status', 'select', 'multi_select'];

function useTargetSchema(id: string | undefined) {
  return useQuery({
    queryKey: ['tasks', 'schema', id],
    queryFn: () => api.tasks.schema(id!),
    enabled: !!id,
    staleTime: 10 * 60_000,
  });
}

/**
 * The filter being saved. Until the latest save is done and the board is refetched, the page
 * uses this instead of the board's copy, so a refetch (ours or a server push) cannot undo a
 * newer click.
 */
export const useFilterDraft = create<{ draft: TaskFilter | null }>(() => ({ draft: null }));

/** The filter the page should apply right now. */
export function useActiveFilter(b: TaskBoard | undefined): TaskFilter | null {
  const draft = useFilterDraft((s) => s.draft);
  return draft ?? b?.filter ?? null;
}

let saving: Promise<unknown> = Promise.resolve();
let seq = 0;

function save(next: TaskFilter) {
  const my = ++seq;
  useFilterDraft.setState({ draft: next });
  // Saves go out one at a time, each as soon as the previous one is answered; the board
  // refetch runs beside them, so a slow refetch never holds back a newer save.
  saving = saving
    .then(() => api.tasks.setFilter(next))
    .catch((err) => toast(errMsg(err), 'bad', 4000))
    .then(() => {
      if (my !== seq) return;
      void queryClient.invalidateQueries({ queryKey: tk.board }).then(() => {
        if (my === seq) useFilterDraft.setState({ draft: null });
      });
    });
}

function namesOf(options: { id: string; name: string }[] | undefined, ids: string[]): string {
  if (!ids.length) return t('All', 'ทั้งหมด');
  const names = ids.map((id) => options?.find((o) => o.id === id)?.name ?? '?');
  return names.length <= 2
    ? names.join(', ')
    : `${names.slice(0, 2).join(', ')} +${names.length - 2}`;
}

function chipLabel(b: TaskBoard, c: FilterCond, target: PropertyMeta[] | undefined): string {
  const p = b.schema.find((x) => x.id === c.propId);
  const name = p?.name ?? '?';
  switch (c.kind) {
    case 'checked':
      return `${name}: ${c.value ? 'Checked' : 'Unchecked'}`;
    case 'option':
      return `${name}: ${namesOf(p?.options, c.optionIds)}`;
    case 'person':
      return `${name}: ${namesOf(knownPeople(b.tasks), c.userIds)}`;
    case 'related':
      return `${name}: ${namesOf(target?.find((x) => x.id === c.targetPropId)?.options, c.optionIds)}`;
  }
}

const replacedNote = () =>
  t(
    'Not used now: the person picked at the top comes first',
    'ตอนนี้ไม่ได้ใช้ เพราะใช้คนที่เลือกไว้ด้านบนแทน',
  );

function Chip({
  b,
  c,
  active,
  replaced,
  onClick,
}: {
  b: TaskBoard;
  c: FilterCond;
  active: boolean;
  replaced: boolean;
  onClick: () => void;
}) {
  const to = b.schema.find((x) => x.id === c.propId)?.relationTo;
  const target = useTargetSchema(c.kind === 'related' ? to : undefined);
  return (
    <button
      className={`filter-chip${active ? ' on' : ''}${replaced ? ' replaced' : ''}`}
      title={replaced ? replacedNote() : undefined}
      aria-expanded={active}
      data-testid="filter-chip"
      onClick={onClick}
    >
      {chipLabel(b, c, target.data)}
    </button>
  );
}

function Checks({
  items,
  picked,
  onChange,
  groups,
}: {
  items: { id: string; name: string }[];
  picked: string[];
  onChange: (ids: string[]) => void;
  groups?: PropertyMeta['groups'];
}) {
  const set = new Set(picked);
  const toggle = (ids: string[], on: boolean) => {
    const next = new Set(set);
    for (const id of ids) {
      if (on) next.add(id);
      else next.delete(id);
    }
    // Keep the option order of the schema.
    onChange(items.map((i) => i.id).filter((id) => next.has(id)));
  };
  const row = (i: { id: string; name: string }) => (
    <label key={i.id} className="filter-check">
      <input
        type="checkbox"
        checked={set.has(i.id)}
        onChange={(e) => toggle([i.id], e.target.checked)}
      />
      {i.name}
    </label>
  );
  const grouped = groups?.filter((g) => g.optionIds.length);
  if (!grouped?.length) return <div className="filter-checks">{items.map(row)}</div>;
  return (
    <div className="filter-checks">
      {grouped.map((g) => {
        const all = g.optionIds.every((id) => set.has(id));
        return (
          <div key={g.name}>
            <label className="filter-check group">
              <input
                type="checkbox"
                checked={all}
                onChange={(e) => toggle(g.optionIds, e.target.checked)}
              />
              {g.name}
            </label>
            {items.filter((i) => g.optionIds.includes(i.id)).map(row)}
          </div>
        );
      })}
    </div>
  );
}

function Editor({
  b,
  c,
  replaced,
  onChange,
  onRemove,
}: {
  b: TaskBoard;
  c: FilterCond;
  replaced: boolean;
  onChange: (c: FilterCond) => void;
  onRemove: () => void;
}) {
  const p = b.schema.find((x) => x.id === c.propId);
  const target = useTargetSchema(c.kind === 'related' ? p?.relationTo : undefined);
  let body;
  if (c.kind === 'checked')
    body = (
      <Segmented
        label={t('Checkbox value', 'ค่า checkbox')}
        value={c.value ? 'yes' : 'no'}
        onChange={(v) => onChange({ ...c, value: v === 'yes' })}
        options={[
          { value: 'yes', label: 'Checked' },
          { value: 'no', label: 'Unchecked' },
        ]}
      />
    );
  else if (c.kind === 'option')
    body = (
      <Checks
        items={p?.options ?? []}
        groups={p?.groups}
        picked={c.optionIds}
        onChange={(optionIds) => onChange({ ...c, optionIds })}
      />
    );
  else if (c.kind === 'person')
    body = (
      <Checks
        items={knownPeople(b.tasks)}
        picked={c.userIds}
        onChange={(userIds) => onChange({ ...c, userIds })}
      />
    );
  else {
    const props = (target.data ?? []).filter((x) => OPTION_TYPES.includes(x.type));
    const tp = props.find((x) => x.id === c.targetPropId);
    body = (
      <>
        <label className="hint row" style={{ gap: 6 }}>
          {t('Use property', 'ดูจาก property')}
          <select
            aria-label={t('Property of the linked page', 'property ของหน้าที่เชื่อม')}
            value={c.targetPropId}
            onChange={(e) => onChange({ ...c, targetPropId: e.target.value, optionIds: [] })}
          >
            {props.map((x) => (
              <option key={x.id} value={x.id}>
                {x.name}
              </option>
            ))}
          </select>
        </label>
        <Checks
          items={tp?.options ?? []}
          groups={tp?.groups}
          picked={c.optionIds}
          onChange={(optionIds) => onChange({ ...c, optionIds })}
        />
      </>
    );
  }
  return (
    <div className="card filter-editor" data-testid="filter-editor">
      <div className="row between">
        <strong>{p?.name ?? c.propId}</strong>
        <Button size="sm" variant="ghost" onClick={onRemove}>
          {t('Remove this filter', 'ลบตัวกรองนี้')}
        </Button>
      </div>
      {replaced && <p className="hint">{replacedNote()}</p>}
      {body}
    </div>
  );
}

/** Notion-style filter chips above the board; saved by the core. */
export function FilterBar({
  board: b,
  shown,
  replaced,
}: {
  board: TaskBoard;
  shown: number;
  /** The people property whose conditions the top bar's person filter takes over. */
  replaced: string | null;
}) {
  const isReplaced = (c: FilterCond) => c.kind === 'person' && c.propId === replaced;
  const f: TaskFilter = useActiveFilter(b) ?? { on: true, conds: [] };
  const [editing, setEditing] = useState<number | null>(null);
  const addable = b.schema.filter((p) => KIND_OF[p.type]);

  const setConds = (conds: FilterCond[]) => save({ ...f, conds });
  const add = async (propId: string) => {
    const p = b.schema.find((x) => x.id === propId);
    if (!p) return;
    const kind = KIND_OF[p.type]!;
    let c: FilterCond;
    if (kind === 'checked') c = { kind, propId, value: true };
    else if (kind === 'option') c = { kind, propId, optionIds: [] };
    else if (kind === 'person') c = { kind, propId, userIds: [] };
    else {
      if (!p.relationTo)
        return toast(
          t('This relation has no target database', 'relation นี้ไม่มี database ปลายทาง'),
          'bad',
        );
      const target = await queryClient
        .fetchQuery({
          queryKey: ['tasks', 'schema', p.relationTo],
          queryFn: () => api.tasks.schema(p.relationTo!),
        })
        .catch((err) => {
          toast(errMsg(err), 'bad', 4000);
          return null;
        });
      const first = target?.find((x) => OPTION_TYPES.includes(x.type));
      if (!first)
        return toast(
          t(
            'The target database has no status / select to filter by',
            'database ปลายทางไม่มี status / select ให้กรอง',
          ),
          'bad',
          4000,
        );
      c = { kind, propId, targetPropId: first.id, optionIds: [] };
    }
    setConds([...f.conds, c]);
    setEditing(f.conds.length);
  };

  return (
    <div className="filter-bar" data-testid="filter-bar">
      <div className="row" style={{ gap: 6, flexWrap: 'wrap' }}>
        <Button
          size="sm"
          variant="ghost"
          aria-pressed={f.on}
          data-testid="filter-toggle"
          onClick={() => save({ ...f, on: !f.on })}
          title={
            f.on
              ? t('Click to turn the filter off', 'กดเพื่อปิดตัวกรอง')
              : t('Click to turn the filter on', 'กดเพื่อเปิดตัวกรอง')
          }
        >
          {f.on ? t('Filter on', 'ตัวกรอง เปิด') : t('Filter off', 'ตัวกรอง ปิด')}
        </Button>
        {f.on &&
          f.conds.map((c, i) => (
            <Chip
              key={`${c.propId}-${i}`}
              b={b}
              c={c}
              active={editing === i}
              replaced={isReplaced(c)}
              onClick={() => setEditing(editing === i ? null : i)}
            />
          ))}
        {f.on && (
          <select
            className="filter-add"
            aria-label={t('Add filter', 'เพิ่มตัวกรอง')}
            value=""
            onChange={(e) => void add(e.target.value)}
          >
            <option value="">{t('+ Filter', '+ ตัวกรอง')}</option>
            {addable.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        )}
        <span className="hint num" data-testid="filter-count">
          {t(
            `Showing ${shown.toLocaleString()} of ${b.tasks.length.toLocaleString()} tasks`,
            `แสดง ${shown.toLocaleString()} จาก ${b.tasks.length.toLocaleString()} งาน`,
          )}
        </span>
      </div>
      {f.on && editing !== null && f.conds[editing] && (
        <Editor
          b={b}
          c={f.conds[editing]}
          replaced={isReplaced(f.conds[editing])}
          onChange={(c) => setConds(f.conds.map((x, i) => (i === editing ? c : x)))}
          onRemove={() => {
            setConds(f.conds.filter((_, i) => i !== editing));
            setEditing(null);
          }}
        />
      )}
    </div>
  );
}
