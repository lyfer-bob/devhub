import { lazy, Suspense, useEffect, useState } from 'react';
import { HTTP_METHODS, t, type HttpMethod } from '@devhub/shared';
import { Button, Spinner, Tag } from '@devhub/ui';
import { AuthEditor } from './AuthEditor';
import { BodyEditor } from './BodyEditor';
import { KvTable } from './KvTable';
import { VarInput } from './VarInput';
import { cancelTab, fullUrl, saveTab, sendTab, splitUrl } from './actions';
import { knownVars, pathNames, useGlobals, useTree } from './queries';
import { isDirty, useApi, type Tab } from './store';

const CodeEditor = lazy(() => import('./editor/CodeEditor'));

type Section = 'params' | 'body' | 'headers' | 'auth' | 'scripts' | 'docs';

export function RequestPanel({
  tab,
  onSaveAs,
  onCurl,
  onEnv,
}: {
  tab: Tab;
  onSaveAs: () => void;
  onCurl: () => void;
  onEnv: (collectionId: number) => void;
}) {
  const update = useApi((s) => s.update);
  const sending = useApi((s) => !!s.sending[tab.key]);
  const env = useApi((s) =>
    tab.collectionId !== null ? (s.envByCollection[tab.collectionId] ?? null) : null,
  );
  const setEnv = useApi((s) => s.setEnv);
  const tree = useTree(tab.collectionId);
  // A collection with a single environment uses it until the user picks otherwise ("None" is
  // remembered as a choice too).
  const onlyEnv = tree.data?.environments.length === 1 ? tree.data.environments[0]!.name : null;
  useEffect(() => {
    const id = tree.data?.id;
    if (id === undefined || !onlyEnv) return;
    if (!(id in useApi.getState().envByCollection)) setEnv(id, onlyEnv);
  }, [tree.data?.id, onlyEnv, setEnv]);
  const globals = useGlobals();
  const known = knownVars(tree.data, env, globals.data?.variables);
  const r = tab.draft;
  const [section, setSection] = useState<Section>(r.body.mode !== 'none' ? 'body' : 'params');
  const dirty = isDirty(tab);

  // Cmd/Ctrl+Enter sends, Cmd/Ctrl+S saves.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey)) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        void sendTab(useApi.getState().tabs.find((t) => t.key === tab.key)!);
      } else if (e.key === 's') {
        e.preventDefault();
        const cur = useApi.getState().tabs.find((t) => t.key === tab.key)!;
        if (cur.requestId) void saveTab(cur);
        else onSaveAs();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [tab.key, onSaveAs]);

  const crumbs =
    tree.data && tab.requestId
      ? [tree.data.name, ...pathNames(tree.data.children, tab.requestId).slice(0, -1)]
      : tree.data
        ? [tree.data.name]
        : [];
  const sections: { id: Section; label: string; count?: number }[] = [
    { id: 'params', label: 'Params', count: r.params.filter((p) => p.enabled).length },
    { id: 'body', label: 'Body' },
    { id: 'headers', label: 'Headers', count: r.headers.filter((h) => h.enabled).length },
    { id: 'auth', label: 'Auth' },
    { id: 'scripts', label: 'Scripts' },
    { id: 'docs', label: 'Docs' },
  ];
  const hasScripts = !!(r.scripts.preRequest || r.scripts.test);

  return (
    <div className="card req-card" data-testid="request-panel">
      <div className="row between" style={{ padding: '10px 12px 0', gap: 10 }}>
        <div className="row muted crumbs" style={{ gap: 4, minWidth: 0 }}>
          {crumbs.map((c, i) => (
            <span key={i}>{c} /</span>
          ))}
          <input
            className="name-input"
            aria-label={t('Request name', 'ชื่อ request')}
            value={r.name}
            onChange={(e) => update(tab.key, { name: e.target.value })}
          />
          {dirty && <span className="dirty-dot" title={t('Not saved', 'ยังไม่ได้บันทึก')} />}
        </div>
        <div className="row" style={{ gap: 6, flex: 'none' }}>
          {tree.data && (
            <>
              <span className="muted">Environment</span>
              <select
                className="input"
                style={{ width: 'auto', padding: '4px 8px' }}
                aria-label="Environment"
                value={env ?? ''}
                onChange={(e) => setEnv(tree.data.id, e.target.value || null)}
              >
                <option value="">{t('None', 'ไม่ใช้')}</option>
                {tree.data.environments.map((e) => (
                  <option key={e.name}>{e.name}</option>
                ))}
              </select>
              <Button
                size="sm"
                variant="ghost"
                title={t(
                  'Environment settings (endpoint, token)',
                  'ตั้งค่า environment (endpoint, token)',
                )}
                aria-label={t('Edit environment', 'แก้ไข environment')}
                onClick={() => onEnv(tree.data.id)}
              >
                {'{}'}
              </Button>
            </>
          )}
          <Button size="sm" variant="ghost" onClick={onCurl}>
            cURL
          </Button>
          <Button
            size="sm"
            onClick={() => (tab.requestId ? void saveTab(tab) : onSaveAs())}
            disabled={!dirty && !!tab.requestId}
          >
            {t('Save', 'บันทึก')}
          </Button>
        </div>
      </div>
      <div className="urlbar">
        <select
          className={`method m ${r.method}`}
          aria-label="Method"
          value={r.method}
          onChange={(e) => update(tab.key, { method: e.target.value as HttpMethod })}
        >
          {HTTP_METHODS.map((m) => (
            <option key={m}>{m}</option>
          ))}
        </select>
        <VarInput
          className="url"
          aria-label="URL"
          placeholder={t('{{baseUrl}}/path or paste cURL', '{{baseUrl}}/path หรือวาง cURL')}
          value={fullUrl(r)}
          known={known}
          onChange={(v) => update(tab.key, splitUrl(v, r.params))}
        />
        {sending ? (
          <Button
            variant="primary"
            style={{ width: 84, justifyContent: 'center' }}
            onClick={() => cancelTab(tab.key)}
            aria-label={t('Cancel', 'ยกเลิก')}
          >
            <Spinner />
          </Button>
        ) : (
          <Button
            variant="primary"
            style={{ width: 84, justifyContent: 'center' }}
            onClick={() => void sendTab(tab)}
            data-testid="send"
          >
            Send
          </Button>
        )}
      </div>
      <div className="tabs" role="tablist">
        {sections.map((s) => (
          <button
            key={s.id}
            role="tab"
            aria-selected={section === s.id}
            className={section === s.id ? 'on' : ''}
            onClick={() => setSection(s.id)}
          >
            {s.label} {s.count ? <Tag>{s.count}</Tag> : null}
            {s.id === 'scripts' && hasScripts && <Tag tone="yellow">{t('Yes', 'มี')}</Tag>}
          </button>
        ))}
      </div>
      <div className="req-body">
        {section === 'params' && (
          <KvTable
            label="Params"
            rows={r.params}
            onChange={(params) => update(tab.key, { params })}
            known={known}
          />
        )}
        {section === 'headers' && (
          <KvTable
            label="Headers"
            rows={r.headers}
            onChange={(headers) => update(tab.key, { headers })}
            known={known}
            keyPlaceholder="Header"
          />
        )}
        {section === 'body' && (
          <BodyEditor body={r.body} onChange={(body) => update(tab.key, { body })} known={known} />
        )}
        {section === 'auth' && (
          <div style={{ padding: 14 }}>
            <AuthEditor
              auth={r.auth}
              onChange={(auth) => update(tab.key, { auth })}
              known={known}
            />
          </div>
        )}
        {section === 'scripts' && (
          <div style={{ padding: 14 }}>
            <p className="hint" style={{ marginBottom: 8 }}>
              {t(
                'Scripts run on Send in a sandbox (QuickJS: no files, no network, 3-second limit). Supported: pm.test / pm.expect / pm.environment / pm.variables / pm.request.headers · values a script sets stay in memory only, and a script cannot change where the request goes',
                'script รันตอนกด Send ใน sandbox (QuickJS: ไม่มีไฟล์ ไม่มี network จำกัดเวลา 3 วินาที) รองรับ pm.test / pm.expect / pm.environment / pm.variables / pm.request.headers · ค่าที่ script ตั้งเก็บในหน่วยความจำเท่านั้น และเปลี่ยนปลายทางของ request ไม่ได้',
              )}
            </p>
            {hasScripts ? (
              <Suspense fallback={null}>
                {r.scripts.preRequest && (
                  <>
                    <div className="nav-label">Pre-request</div>
                    <CodeEditor
                      value={r.scripts.preRequest}
                      lang="javascript"
                      readOnly
                      label="Pre-request script"
                    />
                  </>
                )}
                {r.scripts.test && (
                  <>
                    <div className="nav-label">Tests</div>
                    <CodeEditor
                      value={r.scripts.test}
                      lang="javascript"
                      readOnly
                      label="Test script"
                    />
                  </>
                )}
              </Suspense>
            ) : (
              <p className="hint">{t('This request has no scripts', 'request นี้ไม่มี script')}</p>
            )}
          </div>
        )}
        {section === 'docs' && (
          <textarea
            className="input docs"
            aria-label={t('Description', 'คำอธิบาย')}
            placeholder={t('Describe this request', 'คำอธิบาย request นี้')}
            value={r.docs ?? ''}
            onChange={(e) => update(tab.key, { docs: e.target.value || undefined })}
          />
        )}
      </div>
    </div>
  );
}
