import { t, type KV, type MultipartField } from '@devhub/shared';
import { VarInput } from './VarInput';

type Row = KV | MultipartField;

/** Key/value rows with enable checkbox; an empty last row adds a new one as you type. */
export function KvTable<T extends Row>({
  rows,
  onChange,
  known,
  label,
  files = false,
  keyPlaceholder = 'key',
}: {
  rows: T[];
  onChange: (rows: T[]) => void;
  known: Set<string>;
  label: string;
  /** Multipart: each row can be text or file. */
  files?: boolean;
  keyPlaceholder?: string;
}) {
  const all = [
    ...rows,
    { key: '', value: '', enabled: true, ...(files ? { type: 'text' } : {}) } as T,
  ];
  const set = (i: number, patch: Partial<Row>) => {
    const next = all.map((r, j) => (j === i ? ({ ...r, ...patch } as T) : r));
    onChange(
      next.filter((r, j) => j < next.length - 1 || r.key || r.value || ('src' in r && r.src)),
    );
  };
  return (
    <div className="kv-table" role="table" aria-label={label}>
      {all.map((r, i) => {
        const last = i === all.length - 1;
        const isFile = files && (r as MultipartField).type === 'file';
        return (
          <div className={`kv-row${files ? ' files' : ''}`} role="row" key={i}>
            <input
              type="checkbox"
              aria-label={t('Enabled', 'ใช้งาน')}
              checked={r.enabled}
              disabled={last}
              onChange={(e) => set(i, { enabled: e.target.checked })}
            />
            <VarInput
              value={r.key}
              onChange={(v) => set(i, { key: v })}
              known={known}
              placeholder={keyPlaceholder}
              aria-label={`${label} key ${i + 1}`}
            />
            {files && (
              <select
                className="kv-type"
                aria-label={t('Type', 'ชนิด')}
                value={(r as MultipartField).type ?? 'text'}
                onChange={(e) =>
                  set(i, { type: e.target.value as 'text' | 'file' } as Partial<MultipartField>)
                }
              >
                <option value="text">text</option>
                <option value="file">file</option>
              </select>
            )}
            {isFile ? (
              <input
                className="mono"
                placeholder="/path/to/file"
                aria-label={`${label} file ${i + 1}`}
                value={(r as MultipartField).src ?? ''}
                onChange={(e) => set(i, { src: e.target.value } as Partial<MultipartField>)}
              />
            ) : (
              <VarInput
                value={r.value}
                onChange={(v) => set(i, { value: v })}
                known={known}
                placeholder="value"
                aria-label={`${label} value ${i + 1}`}
              />
            )}
            <button
              className="btn ghost sm"
              aria-label={t('Delete row', 'ลบแถว')}
              disabled={last}
              onClick={() => onChange(rows.filter((_, j) => j !== i))}
            >
              ✕
            </button>
          </div>
        );
      })}
    </div>
  );
}
