import { useEffect, useState, type CSSProperties } from 'react';
import {
  t,
  EDITABLE_TYPES,
  propText,
  type NotionUser,
  type PropValue,
  type PropertyMeta,
  type TaskBoard,
} from '@devhub/shared';
import { Input } from '@devhub/ui';
import { notionColor } from './model';

/** Text-like field that saves on Enter or blur. */
function TextField({
  value,
  label,
  type = 'text',
  onSave,
}: {
  value: string;
  label: string;
  type?: string;
  onSave: (v: string) => void;
}) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const commit = () => v !== value && onSave(v);
  return (
    <Input
      aria-label={label}
      className="prop-input"
      placeholder="Empty"
      type={type}
      value={v}
      onChange={(e) => setV(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
        if (e.key === 'Escape') setV(value);
      }}
    />
  );
}

function Chips<T extends { id: string; name: string; color?: string }>({
  all,
  on,
  label,
  onChange,
}: {
  all: T[];
  on: T[];
  label: string;
  onChange: (next: T[]) => void;
}) {
  if (!all.length) return <span className="muted">–</span>;
  return (
    <div className="chips" role="group" aria-label={label}>
      {all.map((o) => {
        const active = on.some((x) => x.id === o.id);
        return (
          <button
            key={o.id}
            type="button"
            className={`chip${active ? ' on' : ''}`}
            aria-pressed={active}
            style={o.color ? { color: notionColor(o.color) } : undefined}
            onClick={() => onChange(active ? on.filter((x) => x.id !== o.id) : [...on, o])}
          >
            {o.name}
          </button>
        );
      })}
    </div>
  );
}

/** Big wrapping title (Notion page title); saves on Enter or blur. */
function TitleField({
  value,
  label,
  onSave,
}: {
  value: string;
  label: string;
  onSave: (v: string) => void;
}) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const grow = (el: HTMLTextAreaElement | null) => {
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  };
  return (
    <textarea
      ref={grow}
      aria-label={label}
      className="title-input"
      rows={1}
      value={v}
      onChange={(e) => {
        setV(e.target.value.replace(/\n/g, ' '));
        grow(e.target);
      }}
      onBlur={() => v.trim() && v !== value && onSave(v.trim())}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          (e.target as HTMLTextAreaElement).blur();
        }
        if (e.key === 'Escape') setV(value);
      }}
    />
  );
}

function Avatar({ name }: { name: string }) {
  return <span className="p-avatar">{name.trim().charAt(0).toUpperCase() || '?'}</span>;
}

/** People as "avatar + name" lines (like Notion); click to pick. */
function PeopleField({
  label,
  value,
  people,
  onSave,
}: {
  label: string;
  value: NotionUser[];
  people: NotionUser[];
  onSave: (v: PropValue) => void;
}) {
  const [edit, setEdit] = useState(false);
  const all = [...people];
  for (const p of value) if (!all.some((x) => x.id === p.id)) all.push(p);
  return (
    <div>
      <button
        type="button"
        className="prop-people"
        aria-label={t(`Edit ${label}`, `แก้ ${label}`)}
        aria-expanded={edit}
        onClick={() => setEdit(!edit)}
      >
        {value.length ? (
          value.map((u) => (
            <span key={u.id} className="person">
              <Avatar name={u.name} />
              {u.name}
            </span>
          ))
        ) : (
          <span className="prop-empty">Empty</span>
        )}
      </button>
      {edit && (
        <Chips
          label={label}
          all={all}
          on={value}
          onChange={(list) => onSave({ type: 'people', people: list })}
        />
      )}
    </div>
  );
}

/** Editor for one property; read-only types show text. */
export function PropEditor({
  meta,
  value,
  board,
  people,
  titles,
  onSave,
}: {
  meta: PropertyMeta;
  value: PropValue | undefined;
  board: TaskBoard;
  people: NotionUser[];
  /** Page id → title, for relation values. */
  titles?: ReadonlyMap<string, string>;
  onSave: (v: PropValue) => void;
}) {
  const label = meta.name;
  if (!value || !EDITABLE_TYPES.includes(value.type)) {
    const text = propText(value);
    return text ? (
      <span className="prop-ro">{text}</span>
    ) : (
      <span className="prop-empty">Empty</span>
    );
  }

  switch (value.type) {
    case 'title':
      return (
        <TitleField
          label={label}
          value={value.text}
          onSave={(text) => onSave({ ...value, text })}
        />
      );
    case 'rich_text':
    case 'url':
    case 'email':
    case 'phone_number':
      return (
        <TextField
          label={label}
          type={value.type === 'email' ? 'email' : value.type === 'url' ? 'url' : 'text'}
          value={value.text}
          onSave={(text) => onSave({ ...value, text })}
        />
      );
    case 'status':
    case 'select': {
      const c = value.option ? notionColor(value.option.color) : null;
      return (
        <select
          aria-label={label}
          className={`pill-select${value.type === 'status' ? ' status' : ''}${c ? '' : ' empty'}`}
          style={c ? ({ '--pill': c } as CSSProperties) : undefined}
          value={value.option?.id ?? ''}
          onChange={(e) => {
            const o = meta.options?.find((x) => x.id === e.target.value) ?? null;
            if (value.type === 'status' && !o) return; // status can't be empty in Notion
            onSave({ type: value.type, option: o });
          }}
        >
          {(value.type === 'select' || !value.option) && <option value="">Empty</option>}
          {meta.options?.map((o) => (
            <option key={o.id} value={o.id}>
              {o.name}
            </option>
          ))}
        </select>
      );
    }
    case 'multi_select':
      return (
        <Chips
          label={label}
          all={meta.options ?? []}
          on={value.options}
          onChange={(options) => onSave({ type: 'multi_select', options })}
        />
      );
    case 'people':
      return <PeopleField label={label} value={value.people} people={people} onSave={onSave} />;
    case 'date':
      return (
        <div className="row" style={{ gap: 6 }}>
          <TextField
            label={label}
            type="date"
            value={value.date?.start.slice(0, 10) ?? ''}
            onSave={(start) =>
              onSave({ type: 'date', date: start ? { start, end: value.date?.end ?? null } : null })
            }
          />
          {value.date?.end && <span className="muted">→ {value.date.end.slice(0, 10)}</span>}
        </div>
      );
    case 'number':
      return (
        <TextField
          label={label}
          type="number"
          value={value.number === null ? '' : String(value.number)}
          onSave={(s) => {
            const n = s.trim() === '' ? null : Number(s);
            if (n === null || Number.isFinite(n)) onSave({ type: 'number', number: n });
          }}
        />
      );
    case 'checkbox':
      return (
        <input
          type="checkbox"
          className="prop-check"
          aria-label={label}
          checked={value.checkbox}
          onChange={(e) => onSave({ type: 'checkbox', checkbox: e.target.checked })}
        />
      );
    case 'relation': {
      // Relations to the mapped Projects source get a picker; others show a count.
      if (meta.relationTo && meta.relationTo === board.mapping?.projects) {
        return (
          <select
            aria-label={label}
            className="pill-select link"
            value={value.ids[0] ?? ''}
            onChange={(e) =>
              onSave({ type: 'relation', ids: e.target.value ? [e.target.value] : [] })
            }
          >
            <option value="">Empty</option>
            {board.projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.title}
              </option>
            ))}
          </select>
        );
      }
      if (!value.ids.length) return <span className="prop-empty">Empty</span>;
      return (
        <span className="prop-links">
          {value.ids.map((id) => (
            <span key={id} className="prop-link">
              ↗ {titles?.get(id) ?? t('Linked page', 'หน้าที่เชื่อมไว้')}
            </span>
          ))}
        </span>
      );
    }
    default: {
      const text = propText(value);
      return text ? (
        <span className="prop-ro">{text}</span>
      ) : (
        <span className="prop-empty">Empty</span>
      );
    }
  }
}
