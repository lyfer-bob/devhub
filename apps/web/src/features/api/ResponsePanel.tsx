import { lazy, Suspense, useMemo, useRef, useState } from 'react';
import { t, type SendResponse, type SendResult, type Timing } from '@devhub/shared';
import { Button, Segmented, Spinner } from '@devhub/ui';
import { useApi } from './store';

const CodeEditor = lazy(() => import('./editor/CodeEditor'));

type View = 'body' | 'headers' | 'cookies' | 'timing' | 'tests';

export function formatBytes(n: number) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
const ms = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(2)} s` : `${Math.round(n)} ms`);

const PHASES: { key: keyof Timing; label: string; color: string }[] = [
  { key: 'dns', label: 'DNS', color: 'var(--blue)' },
  { key: 'connect', label: 'Connect', color: 'var(--pink)' },
  { key: 'tls', label: 'TLS', color: 'var(--yellow)' },
  { key: 'ttfb', label: 'Waiting (TTFB)', color: 'var(--accent)' },
  { key: 'download', label: 'Download', color: 'var(--green)' },
];

export function TimingBar({ t: tm }: { t: Timing }) {
  const sum = PHASES.reduce((a, p) => a + tm[p.key], 0) || 1;
  return (
    <div data-testid="timing">
      <div className="timing">
        {PHASES.filter((p) => tm[p.key] > 0).map((p) => (
          <span
            key={p.key}
            style={{ width: `${Math.max(1, (tm[p.key] / sum) * 100)}%`, background: p.color }}
          />
        ))}
      </div>
      <div className="legend num">
        {PHASES.map((p) => (
          <span key={p.key}>
            <i style={{ background: p.color }} />
            {p.label} {ms(tm[p.key])}
          </span>
        ))}
        <span>
          {t('Total', 'รวม')} {ms(tm.total)}
        </span>
      </div>
    </div>
  );
}

function kind(r: SendResult): 'json' | 'xml' | 'html' | 'image' | 'text' | 'binary' {
  const ct = r.contentType.toLowerCase();
  if (r.text === null) return ct.startsWith('image/') ? 'image' : 'binary';
  if (ct.includes('json')) return 'json';
  if (ct.includes('html')) return 'html';
  if (ct.includes('xml')) return 'xml';
  const t = r.text.trimStart();
  if (t.startsWith('{') || t.startsWith('[')) return 'json';
  if (t.startsWith('<')) return 'xml';
  return 'text';
}

function BodyView({ r }: { r: SendResult }) {
  const k = kind(r);
  const [mode, setMode] = useState<'pretty' | 'raw' | 'preview'>(
    k === 'html' ? 'preview' : 'pretty',
  );
  const openSearch = useRef<() => void>(() => {});
  const pretty = useMemo(() => {
    if (r.text === null) return '';
    if (k === 'json')
      try {
        return JSON.stringify(JSON.parse(r.text), null, 2);
      } catch {
        return r.text;
      }
    return r.text;
  }, [r.text, k]);

  if (k === 'image')
    return (
      <div className="resp-pad">
        <img
          alt="response"
          className="resp-img"
          src={`data:${r.contentType.split(';')[0]};base64,${r.base64}`}
        />
      </div>
    );
  if (k === 'binary')
    return (
      <div className="resp-pad hint">
        {t('Binary file', 'ไฟล์ binary')} ({r.contentType || t('unknown type', 'ไม่ระบุชนิด')},{' '}
        {formatBytes(r.size)}){' '}
        <Button
          size="sm"
          onClick={() => {
            const bytes = Uint8Array.from(atob(r.base64 ?? ''), (c) => c.charCodeAt(0));
            const url = URL.createObjectURL(new Blob([bytes], { type: r.contentType }));
            const a = document.createElement('a');
            a.href = url;
            a.download = 'response';
            a.click();
            setTimeout(() => URL.revokeObjectURL(url), 1000);
          }}
        >
          {t('Download', 'ดาวน์โหลด')}
        </Button>
      </div>
    );
  return (
    <div className="resp-body">
      <div className="row" style={{ padding: '8px 12px', gap: 8 }}>
        <Segmented
          label={t('Format', 'รูปแบบ')}
          value={mode}
          onChange={setMode}
          options={[
            { value: 'pretty', label: 'Pretty' },
            { value: 'raw', label: 'Raw' },
            ...(k === 'html' ? [{ value: 'preview' as const, label: 'Preview' }] : []),
          ]}
        />
        {mode !== 'preview' && (
          <Button size="sm" variant="ghost" onClick={() => openSearch.current()}>
            {t('Search', 'ค้นหา')}
          </Button>
        )}
        {r.truncated && (
          <span className="hint">
            {t(
              `Showing the first ${formatBytes(r.size)} only`,
              `แสดงแค่ ${formatBytes(r.size)} แรก`,
            )}
          </span>
        )}
      </div>
      {mode === 'preview' ? (
        // Untrusted HTML: sandboxed iframe with no scripts, no same-origin, no forms (security rule 5).
        <iframe
          className="resp-frame"
          title="HTML preview"
          sandbox=""
          referrerPolicy="no-referrer"
          srcDoc={r.text ?? ''}
        />
      ) : (
        <Suspense fallback={<div className="code" />}>
          <CodeEditor
            key={mode}
            label="Response body"
            value={mode === 'pretty' ? pretty : (r.text ?? '')}
            lang={
              mode === 'raw'
                ? 'text'
                : k === 'json'
                  ? 'json'
                  : k === 'html'
                    ? 'html'
                    : k === 'xml'
                      ? 'xml'
                      : 'text'
            }
            readOnly
            searchRef={(fn) => (openSearch.current = fn)}
          />
        </Suspense>
      )}
    </div>
  );
}

/** Results of the Postman scripts that ran in the sandbox for this send. */
function ScriptResults({ r }: { r: SendResponse }) {
  const tests = r.tests ?? [];
  const logs = r.logs ?? [];
  const errors = r.scriptErrors ?? [];
  if (!r.tests && !r.logs && !r.scriptErrors) return null;
  return (
    <div className="resp-pad script-results" data-testid="script-results">
      {errors.map((e, i) => (
        <p key={`e${i}`} className="status-bad mono" role="alert">
          {e}
        </p>
      ))}
      {tests.length > 0 ? (
        <ul className="test-list">
          {tests.map((t, i) => (
            <li key={i} data-testid="test-result" data-passed={t.passed}>
              <span className={t.skipped ? 'muted' : t.passed ? 'status-ok' : 'status-bad'}>
                {t.skipped ? 'SKIP' : t.passed ? 'PASS' : 'FAIL'}
              </span>{' '}
              {t.name}
              {t.error && <div className="muted mono">{t.error}</div>}
            </li>
          ))}
        </ul>
      ) : (
        !errors.length && (
          <p className="hint">{t('The script did not call pm.test', 'script ไม่ได้เรียก pm.test')}</p>
        )
      )}
      {logs.length > 0 && (
        <>
          <div className="nav-label">Console</div>
          <pre className="mono script-logs">{logs.join('\n')}</pre>
        </>
      )}
    </div>
  );
}

export function ResponsePanel({ tabKey }: { tabKey: string }) {
  const res = useApi((s) => s.responses[tabKey]) as SendResponse | undefined;
  const sending = useApi((s) => !!s.sending[tabKey]);
  const [view, setView] = useState<View>('body');

  return (
    <div className="card resp-card" data-testid="response-panel">
      <div className="row resp-meta">
        <b>Response</b>
        {sending && (
          <span className="muted row" style={{ gap: 6 }}>
            <Spinner /> {t('Sending…', 'กำลังส่ง…')}
          </span>
        )}
        {!sending && !res && (
          <span className="muted">{t('Press Send to see the response', 'กด Send เพื่อดูผลลัพธ์')}</span>
        )}
        {!sending && res && !res.ok && (
          <span className="status-bad" data-testid="resp-error">
            {res.error}
          </span>
        )}
        {!sending && res?.ok && (
          <>
            <span
              className={
                res.status < 300 ? 'status-ok' : res.status < 400 ? 'status-warn' : 'status-bad'
              }
              data-testid="resp-status"
            >
              {res.status} {res.statusText}
            </span>
            <span className="muted num">{ms(res.timing.total)}</span>
            <span className="muted num">{formatBytes(res.size)}</span>
            {res.redirects > 0 && (
              <span className="muted">
                {res.redirects === 1
                  ? t('1 redirect', `redirect ${res.redirects} ครั้ง`)
                  : t(`${res.redirects} redirects`, `redirect ${res.redirects} ครั้ง`)}
              </span>
            )}
            <div style={{ marginLeft: 'auto' }}>
              <Segmented
                label={t('Response part', 'ส่วนของ response')}
                value={view}
                onChange={setView}
                options={[
                  { value: 'body', label: 'Body' },
                  { value: 'headers', label: `Headers ${res.headers.length}` },
                  { value: 'cookies', label: `Cookies ${res.cookies.length}` },
                  { value: 'timing', label: 'Timing' },
                  ...(res.tests || res.scriptErrors
                    ? [
                        {
                          value: 'tests' as const,
                          label: `Tests ${(res.tests ?? []).filter((t) => t.passed).length}/${(res.tests ?? []).length}`,
                        },
                      ]
                    : []),
                ]}
              />
            </div>
          </>
        )}
      </div>
      {!sending && res && !res.ok && res.timing && (
        <div className="resp-pad">
          <TimingBar t={res.timing} />
        </div>
      )}
      {!sending && res && !res.ok && <ScriptResults r={res} />}
      {!sending && res?.ok && (
        <div className="resp-scroll">
          {view === 'body' && (
            <>
              <div className="resp-pad" style={{ borderBottom: '1px solid var(--border)' }}>
                <TimingBar t={res.timing} />
              </div>
              <BodyView key={res.historyId ?? 0} r={res} />
            </>
          )}
          {view === 'headers' && (
            <table className="kv-view">
              <tbody>
                {res.headers.map(([k, v], i) => (
                  <tr key={i}>
                    <th>{k}</th>
                    <td>{v}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {view === 'cookies' &&
            (res.cookies.length ? (
              <table className="kv-view">
                <thead>
                  <tr>
                    <th>Name</th>
                    <td>Value</td>
                    <td>Domain / Path</td>
                    <td>Expires</td>
                    <td>Flags</td>
                  </tr>
                </thead>
                <tbody>
                  {res.cookies.map((c, i) => (
                    <tr key={i}>
                      <th>{c.name}</th>
                      <td>{c.value}</td>
                      <td>
                        {c.domain ?? ''}
                        {c.path ?? ''}
                      </td>
                      <td>{c.expires ?? 'session'}</td>
                      <td>
                        {[
                          c.httpOnly && 'HttpOnly',
                          c.secure && 'Secure',
                          c.sameSite && `SameSite=${c.sameSite}`,
                        ]
                          .filter(Boolean)
                          .join(' · ')}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="resp-pad hint">{t('No cookies', 'ไม่มี cookie')}</p>
            ))}
          {view === 'tests' && <ScriptResults r={res} />}
          {view === 'timing' && (
            <div className="resp-pad">
              <TimingBar t={res.timing} />
              <p className="hint" style={{ marginTop: 10 }}>
                {t(
                  'Measured locally on a fresh connection each time · final URL',
                  'วัดในเครื่องบน connection ใหม่ทุกครั้ง · URL สุดท้าย',
                )}{' '}
                <span className="mono">{res.url}</span>
              </p>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
