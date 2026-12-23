import { lazy, Suspense } from 'react';
import { t, type Body } from '@devhub/shared';
import { Segmented } from '@devhub/ui';
import { KvTable } from './KvTable';

const CodeEditor = lazy(() => import('./editor/CodeEditor'));

const MODES: { value: Body['mode']; label: string }[] = [
  { value: 'none', label: 'none' },
  { value: 'json', label: 'JSON' },
  { value: 'form', label: 'form-urlencoded' },
  { value: 'multipart', label: 'multipart' },
  { value: 'raw', label: 'raw' },
];

function convert(b: Body, mode: Body['mode']): Body {
  const text = b.mode === 'json' || b.mode === 'raw' ? b.text : '';
  switch (mode) {
    case 'none':
      return { mode };
    case 'json':
      return { mode, text: text || '{\n  \n}' };
    case 'raw':
      return { mode, text, contentType: 'text/plain' };
    case 'form':
      return {
        mode,
        fields:
          b.mode === 'multipart'
            ? b.fields.filter((f) => f.type !== 'file').map(({ type: _t, src: _s, ...f }) => f)
            : b.mode === 'form'
              ? b.fields
              : [],
      };
    case 'multipart':
      return {
        mode,
        fields:
          b.mode === 'form'
            ? b.fields.map((f) => ({ ...f, type: 'text' as const }))
            : b.mode === 'multipart'
              ? b.fields
              : [],
      };
  }
}

export function BodyEditor({
  body,
  onChange,
  known,
}: {
  body: Body;
  onChange: (b: Body) => void;
  known: Set<string>;
}) {
  const jsonError = (() => {
    if (body.mode !== 'json' || !body.text.trim()) return null;
    try {
      // {{vars}} inside strings are valid JSON; bare {{num}} is replaced by 0 just for this check.
      JSON.parse(body.text.replace(/(?<!")\{\{[^{}]+\}\}(?!")/g, '0'));
      return null;
    } catch (e) {
      return (e as Error).message;
    }
  })();
  return (
    <div className="body-editor">
      <div className="row" style={{ padding: '8px 12px', gap: 10, flexWrap: 'wrap' }}>
        <Segmented
          label={t('Body type', 'ชนิด body')}
          value={body.mode}
          onChange={(m) => onChange(convert(body, m))}
          options={MODES}
        />
        {body.mode === 'raw' && (
          <select
            className="input"
            style={{ width: 'auto' }}
            aria-label="Content-Type"
            value={body.contentType ?? 'text/plain'}
            onChange={(e) => onChange({ ...body, contentType: e.target.value })}
          >
            {[
              'text/plain',
              'application/xml',
              'text/html',
              'application/javascript',
              'application/x-ndjson',
            ].map((t) => (
              <option key={t}>{t}</option>
            ))}
          </select>
        )}
        {body.mode === 'json' && (
          <button
            className="btn ghost sm"
            disabled={!!jsonError}
            onClick={() => {
              try {
                onChange({ ...body, text: JSON.stringify(JSON.parse(body.text), null, 2) });
              } catch {
                /* has {{vars}} outside strings */
              }
            }}
          >
            {t('Format', 'จัดรูปแบบ')}
          </button>
        )}
        {jsonError && (
          <span className="hint" style={{ color: 'var(--red)' }}>
            {t('Invalid JSON:', 'JSON ไม่ถูกต้อง:')} {jsonError}
          </span>
        )}
      </div>
      {(body.mode === 'json' || body.mode === 'raw') && (
        <Suspense fallback={<div className="code" style={{ minHeight: 160 }} />}>
          <CodeEditor
            label="Request body"
            value={body.text}
            onChange={(text) => onChange({ ...body, text })}
            lang={
              body.mode === 'json'
                ? 'json'
                : body.contentType?.includes('xml')
                  ? 'xml'
                  : body.contentType?.includes('html')
                    ? 'html'
                    : body.contentType?.includes('javascript')
                      ? 'javascript'
                      : 'text'
            }
            minHeight={160}
          />
        </Suspense>
      )}
      {body.mode === 'form' && (
        <KvTable
          label="Form"
          rows={body.fields}
          onChange={(fields) => onChange({ ...body, fields })}
          known={known}
        />
      )}
      {body.mode === 'multipart' && (
        <KvTable
          label="Multipart"
          files
          rows={body.fields}
          onChange={(fields) => onChange({ ...body, fields })}
          known={known}
        />
      )}
      {body.mode === 'none' && (
        <p className="hint" style={{ padding: '4px 14px 14px' }}>
          {t('This request has no body', 'request นี้ไม่มี body')}
        </p>
      )}
    </div>
  );
}
