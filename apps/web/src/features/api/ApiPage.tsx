import { useCallback, useEffect, useState } from 'react';
import { t } from '@devhub/shared';
import { EmptyState, Icon } from '@devhub/ui';
import { api } from '../../lib/api';
import './api.css';
import { CollectionSidebar } from './CollectionTree';
import { CurlDialog, EnvDialog, FolderDialog, ImportDialog, SaveDialog } from './Dialogs';
import { RequestPanel } from './RequestPanel';
import { ResponsePanel } from './ResponsePanel';
import { curlFor } from './actions';
import { blankRequest, isDirty, useApi, type Tab } from './store';
import { confirmAction } from '../../stores/confirm';

/** Tabs restored from the last session hold only a file reference; load their content from disk. */
function useRestoreTabs() {
  useEffect(() => {
    const s = useApi.getState();
    for (const t of s.tabs.filter((x) => !x.draft)) {
      if (t.collectionId === null || !t.requestId) {
        s.close(t.key);
        continue;
      }
      api.http.request(t.collectionId, t.requestId).then(
        (req) =>
          useApi.setState((st) => ({
            tabs: st.tabs.map((x) =>
              x.key === t.key ? { ...x, draft: req, saved: JSON.stringify(req) } : x,
            ),
          })),
        () => useApi.getState().close(t.key),
      );
    }
  }, []);
}

function TabBar({ onNew }: { onNew: () => void }) {
  const tabs = useApi((s) => s.tabs);
  const active = useApi((s) => s.active);
  const { focus, close } = useApi.getState();
  return (
    <div className="req-tabs" role="tablist" aria-label={t('Open requests', 'request ที่เปิดอยู่')}>
      {tabs
        .filter((x) => x.draft)
        .map((tb) => (
          <div
            key={tb.key}
            role="tab"
            aria-selected={tb.key === active}
            className={`req-tab${tb.key === active ? ' on' : ''}`}
            onClick={() => focus(tb.key)}
          >
            <span className={`m ${tb.draft.method}`}>
              {tb.draft.method === 'DELETE' ? 'DEL' : tb.draft.method}
            </span>
            <span className="nm">{tb.draft.name}</span>
            {isDirty(tb) && <span className="dirty-dot" />}
            <button
              className="x"
              aria-label={t(`Close ${tb.draft.name}`, `ปิด ${tb.draft.name}`)}
              onClick={async (e) => {
                e.stopPropagation();
                if (
                  isDirty(tb) &&
                  tb.draft.url &&
                  !(await confirmAction({
                    title: t(
                      `Close “${tb.draft.name}” without saving?`,
                      `ปิด “${tb.draft.name}” โดยไม่บันทึก?`,
                    ),
                    body: t('Unsaved changes will be lost.', 'การแก้ไขที่ยังไม่ได้บันทึกจะหายไป'),
                    ok: t('Close without saving', 'ปิดโดยไม่บันทึก'),
                    danger: true,
                  }))
                )
                  return;
                close(tb.key);
              }}
            >
              ×
            </button>
          </div>
        ))}
      <button className="req-tab add" aria-label={t('New request', 'request ใหม่')} onClick={onNew}>
        +
      </button>
    </div>
  );
}

export default function ApiPage() {
  useRestoreTabs();
  const tab = useApi((s) => s.tabs.find((t) => t.key === s.active && t.draft)) as Tab | undefined;
  const [importing, setImporting] = useState(false);
  const [folder, setFolder] = useState<{ collectionId: number; folderId: string } | null>(null);
  const [envFor, setEnvFor] = useState<number | null>(null);
  const [saving, setSaving] = useState<Tab | null>(null);
  const [curl, setCurl] = useState<string | null>(null);
  const newTab = () =>
    useApi.getState().open(useApi.getState().collectionId, null, blankRequest(), false);
  const onSaveAs = useCallback(
    () => setSaving(useApi.getState().tabs.find((t) => t.key === useApi.getState().active) ?? null),
    [],
  );

  return (
    <div className="page" data-testid="page-api">
      <div className="split api">
        <CollectionSidebar
          onImport={() => setImporting(true)}
          onFolder={(collectionId, folderId) => setFolder({ collectionId, folderId })}
          onEnv={(id) => {
            useApi.getState().setCollection(id);
            setEnvFor(id);
          }}
        />
        <div className="api-main">
          <TabBar onNew={newTab} />
          {tab ? (
            <div className="api-work">
              <RequestPanel
                key={tab.key}
                tab={tab}
                onSaveAs={onSaveAs}
                onCurl={async () => setCurl(await curlFor(tab))}
                onEnv={setEnvFor}
              />
              <ResponsePanel tabKey={tab.key} />
            </div>
          ) : (
            <div className="card" style={{ flex: 1 }}>
              <EmptyState
                icon={<Icon name="api" />}
                title={t('No request open', 'ยังไม่ได้เปิด request')}
              >
                <p>
                  {t(
                    'Pick a request on the left, press + to create one, or Import from Postman / cURL',
                    'เลือก request จากแถบซ้าย, กด + เพื่อสร้างใหม่ หรือ Import จาก Postman / cURL',
                  )}
                </p>
                <div className="row" style={{ gap: 8, justifyContent: 'center' }}>
                  <button className="btn primary" onClick={newTab}>
                    {t('New request', 'request ใหม่')}
                  </button>
                  <button className="btn" onClick={() => setImporting(true)}>
                    Import
                  </button>
                </div>
              </EmptyState>
            </div>
          )}
        </div>
      </div>
      <ImportDialog open={importing} onClose={() => setImporting(false)} />
      <FolderDialog target={folder} onClose={() => setFolder(null)} />
      <EnvDialog collectionId={envFor} onClose={() => setEnvFor(null)} />
      <SaveDialog tab={saving} onClose={() => setSaving(null)} />
      <CurlDialog text={curl} onClose={() => setCurl(null)} />
    </div>
  );
}
