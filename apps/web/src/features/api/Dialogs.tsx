import { useEffect, useState, type ReactNode } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { t, type EnvVar, type Environment, type FolderSettings } from '@devhub/shared';
import { Button, Input, Segmented, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { FolderButton } from '../../lib/FolderButton';
import { toast } from '../../stores/toast';
import { AuthEditor } from './AuthEditor';
import { KvTable } from './KvTable';
import { download, errMsg, saveTabAs } from './actions';
import { allFolders, apiKeys, knownVars, useCollections, useGlobals, useTree } from './queries';
import { useApi, type Tab } from './store';
import { confirmAction } from '../../stores/confirm';

function Shell({
  open,
  onClose,
  title,
  wide,
  children,
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  wide?: boolean;
  children: ReactNode;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content
          className={wide ? 'dialog-wide dialog-pad' : 'dialog-sm'}
          aria-describedby={undefined}
        >
          <div className="row between">
            <Dialog.Title style={{ fontSize: 'var(--fs-md)' }}>{title}</Dialog.Title>
            <Dialog.Close className="btn ghost sm" aria-label={t('Close', 'ปิด')}>
              ✕
            </Dialog.Close>
          </div>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

// --- Import ---------------------------------------------------------------------------

type ImportTab = 'postman' | 'openapi' | 'curl' | 'new' | 'open';

export function ImportDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [tab, setTab] = useState<ImportTab>('postman');
  const [busy, setBusy] = useState(false);
  const [curl, setCurl] = useState('');
  const [name, setName] = useState('');
  const [path, setPath] = useState('');
  const [specUrl, setSpecUrl] = useState('');
  const [warnings, setWarnings] = useState<string[]>([]);
  const cols = useCollections();
  const selected = useApi((s) => s.collectionId);
  const done = async (collectionId?: number) => {
    await queryClient.invalidateQueries({ queryKey: apiKeys.collections });
    if (collectionId !== undefined) {
      useApi.getState().setCollection(collectionId);
      await queryClient.invalidateQueries({ queryKey: apiKeys.tree(collectionId) });
    }
  };
  const guard = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
    } catch (e) {
      toast(errMsg(e), 'bad');
    } finally {
      setBusy(false);
    }
  };

  const onFiles = (files: FileList | null) =>
    guard(async () => {
      if (!files?.length) return;
      const parsed = await Promise.all(
        [...files].map(async (f) => {
          try {
            return { name: f.name, json: JSON.parse(await f.text()) as Record<string, unknown> };
          } catch {
            throw new Error(t(`${f.name} is not JSON`, `${f.name} ไม่ใช่ JSON`));
          }
        }),
      );
      const collections = parsed.filter((p) => p.json.info && p.json.item);
      const envs = parsed.filter((p) => Array.isArray(p.json.values)).map((p) => p.json);
      const unknown = parsed.filter((p) => !collections.includes(p) && !envs.includes(p.json));
      if (unknown.length)
        throw new Error(
          t(
            `Unknown file: ${unknown.map((u) => u.name).join(', ')}`,
            `ไม่รู้จักไฟล์: ${unknown.map((u) => u.name).join(', ')}`,
          ),
        );
      const w: string[] = [];
      let last: number | undefined;
      for (const c of collections) {
        const r = await api.http.importPostman(c.json, collections.length === 1 ? envs : []);
        w.push(...r.warnings);
        last = r.collection.id;
      }
      if (!collections.length) {
        if (selected === null)
          throw new Error(
            t(
              'Select a collection before importing an environment',
              'เลือก collection ก่อนนำเข้า environment',
            ),
          );
        for (const e of envs) await api.http.importEnvironment(selected, e);
        last = selected;
      }
      await done(last);
      setWarnings(w);
      toast(
        collections.length
          ? t(
              `Imported ${collections.length} collection${collections.length === 1 ? '' : 's'}`,
              `นำเข้า ${collections.length} collection แล้ว`,
            )
          : t(
              `Imported ${envs.length} environment${envs.length === 1 ? '' : 's'}`,
              `นำเข้า ${envs.length} environment แล้ว`,
            ),
      );
      if (!w.length) onClose();
    });

  return (
    <Shell
      open={open}
      onClose={onClose}
      title={t('Import / new collection', 'Import / สร้าง collection')}
    >
      <Segmented
        label={t('Import method', 'วิธีนำเข้า')}
        value={tab}
        onChange={(v) => {
          setTab(v);
          setWarnings([]);
        }}
        options={[
          { value: 'postman', label: 'Postman' },
          { value: 'openapi', label: 'OpenAPI' },
          { value: 'curl', label: 'cURL' },
          { value: 'new', label: t('New', 'สร้างใหม่') },
          { value: 'open', label: t('Open folder', 'เปิดโฟลเดอร์') },
        ]}
      />
      {tab === 'postman' && (
        <>
          <p className="hint">
            {t(
              'Choose a Collection v2.1 file (environment files can go along with it) · environments on their own are imported into the selected collection · secret values are kept in the Keychain',
              'เลือกไฟล์ Collection v2.1 (และไฟล์ environment ได้พร้อมกัน) · ถ้าเลือกแค่ environment จะนำเข้าไปที่ collection ที่เลือกอยู่ · ค่าแบบ secret จะเก็บใน Keychain',
            )}
          </p>
          <input
            type="file"
            accept=".json,application/json"
            multiple
            aria-label={t('Postman file', 'ไฟล์ Postman')}
            disabled={busy}
            onChange={(e) => void onFiles(e.target.files)}
          />
        </>
      )}
      {tab === 'openapi' && (
        <>
          <p className="hint">
            {t(
              'Enter the URL of the backend’s OpenAPI/Swagger JSON (NestJS: ',
              'ใส่ URL ของ OpenAPI/Swagger JSON ของ backend (NestJS: ',
            )}
            <code>https://host/api-json</code>
            {t(
              ') or choose a .json/.yaml file · you get a folder per tag, a request for every endpoint and an environment with ',
              ') หรือเลือกไฟล์ .json/.yaml · จะได้ folder ตาม tag, request ทุก endpoint และ environment ที่มี ',
            )}
            <code>baseUrl</code> {t('and', 'กับ')} <code>access_token</code>{' '}
            {t(
              '(kept in the Keychain) · fill in the token and press Send',
              '(เก็บใน Keychain) ให้ใส่ token แล้วกด Send ได้เลย',
            )}
          </p>
          <form
            className="row"
            onSubmit={(e) => {
              e.preventDefault();
              void guard(async () => {
                const r = await api.http.importOpenApi({ url: specUrl.trim() });
                await done(r.collection.id);
                setWarnings(r.warnings);
                setSpecUrl('');
                toast(
                  t(
                    `Imported ${r.operations} endpoints · set access_token in the environment before sending`,
                    `นำเข้า ${r.operations} endpoint แล้ว · ใส่ access_token ใน environment ก่อนส่ง`,
                  ),
                );
                if (!r.warnings.length) onClose();
              });
            }}
          >
            <Input
              className="mono"
              aria-label={t('OpenAPI URL', 'URL ของ OpenAPI')}
              placeholder="https://host/api-json"
              value={specUrl}
              onChange={(e) => setSpecUrl(e.target.value)}
            />
            <Button type="submit" variant="primary" disabled={busy || !specUrl.trim()}>
              {t('Import', 'นำเข้า')}
            </Button>
          </form>
          <input
            type="file"
            accept=".json,.yaml,.yml,application/json,application/yaml"
            aria-label={t('OpenAPI file', 'ไฟล์ OpenAPI')}
            disabled={busy}
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (!f) return;
              void guard(async () => {
                const r = await api.http.importOpenApi({ text: await f.text() });
                await done(r.collection.id);
                setWarnings(r.warnings);
                toast(
                  t(
                    `Imported ${r.operations} endpoints · set access_token in the environment before sending`,
                    `นำเข้า ${r.operations} endpoint แล้ว · ใส่ access_token ใน environment ก่อนส่ง`,
                  ),
                );
                if (!r.warnings.length) onClose();
              });
            }}
          />
        </>
      )}
      {tab === 'curl' && (
        <>
          <textarea
            className="input mono"
            rows={8}
            aria-label={t('cURL command', 'คำสั่ง cURL')}
            placeholder="curl 'https://api.example.com' -H 'Accept: application/json'"
            value={curl}
            onChange={(e) => setCurl(e.target.value)}
          />
          <div className="row" style={{ justifyContent: 'flex-end' }}>
            <Button
              variant="primary"
              disabled={busy || !curl.trim()}
              onClick={() =>
                guard(async () => {
                  const req = await api.http.importCurl(curl);
                  useApi.getState().open(selected, null, req, false);
                  setCurl('');
                  onClose();
                })
              }
            >
              {t('Open as new request', 'เปิดเป็น request ใหม่')}
            </Button>
          </div>
        </>
      )}
      {tab === 'new' && (
        <form
          className="row"
          onSubmit={(e) => {
            e.preventDefault();
            void guard(async () => {
              const c = await api.http.createCollection(name.trim());
              await done(c.id);
              setName('');
              onClose();
            });
          }}
        >
          <Input
            aria-label={t('Collection name', 'ชื่อ collection')}
            placeholder={t('Collection name', 'ชื่อ collection')}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <Button type="submit" variant="primary" disabled={busy || !name.trim()}>
            {t('Create', 'สร้าง')}
          </Button>
        </form>
      )}
      {tab === 'open' && (
        <form
          className="row"
          onSubmit={(e) => {
            e.preventDefault();
            void guard(async () => {
              const c = await api.http.openCollection(path.trim());
              await done(c.id);
              setPath('');
              onClose();
            });
          }}
        >
          <FolderButton disabled={busy} onPick={setPath} />
          <Input
            className="mono"
            aria-label={t('Collection folder path', 'path ของโฟลเดอร์ collection')}
            placeholder={t('or paste its path', 'หรือวาง path')}
            value={path}
            onChange={(e) => setPath(e.target.value)}
          />
          <Button type="submit" variant="primary" disabled={busy || !path.trim()}>
            {t('Open', 'เปิด')}
          </Button>
        </form>
      )}
      {tab === 'open' && (
        <p className="hint">
          {t(
            'A folder with collection.yaml, e.g. in the project’s git repo · new collections are kept in the app data folder',
            'โฟลเดอร์ที่มี collection.yaml เช่นใน git repo ของโปรเจกต์ · เก็บใหม่ทั้งหมดอยู่ที่โฟลเดอร์ข้อมูลของแอป',
          )}
        </p>
      )}
      {busy && <Spinner />}
      {warnings.length > 0 && (
        <div className="notice" data-testid="import-warnings">
          <b>{t('Imported, with notes:', 'นำเข้าแล้ว มีข้อสังเกต:')}</b>
          <ul>
            {warnings.map((w, i) => (
              <li key={i}>{w}</li>
            ))}
          </ul>
        </div>
      )}
      {cols.data && tab === 'postman' && selected !== null && (
        <p className="hint">
          {t('Selected collection:', 'collection ที่เลือกอยู่:')}{' '}
          {cols.data.find((c) => c.id === selected)?.name ?? '—'}
        </p>
      )}
    </Shell>
  );
}

// --- Environments & globals -------------------------------------------------------------

function VarsTable({ vars, onChange }: { vars: EnvVar[]; onChange: (v: EnvVar[]) => void }) {
  const all = [...vars, { key: '', value: '', enabled: true, secret: false }];
  const set = (i: number, p: Partial<EnvVar>) => {
    const next = all.map((v, j) => (j === i ? { ...v, ...p } : v));
    onChange(next.filter((v, j) => j < next.length - 1 || v.key || v.value));
  };
  return (
    <div className="kv-table" role="table" aria-label={t('Variables', 'ตัวแปร')}>
      <div className="kv-row env head" role="row">
        <span />
        <span>{t('Name', 'ชื่อ')}</span>
        <span>{t('Value', 'ค่า')}</span>
        <span>{t('Secret', 'ลับ')}</span>
        <span />
      </div>
      {all.map((v, i) => {
        const last = i === all.length - 1;
        return (
          <div className="kv-row env" role="row" key={i}>
            <input
              type="checkbox"
              aria-label={t('Enabled', 'ใช้งาน')}
              checked={v.enabled}
              disabled={last}
              onChange={(e) => set(i, { enabled: e.target.checked })}
            />
            <input
              className="mono"
              aria-label={t(`Variable name ${i + 1}`, `ชื่อตัวแปร ${i + 1}`)}
              placeholder="baseUrl"
              value={v.key}
              onChange={(e) => set(i, { key: e.target.value })}
            />
            <input
              className="mono"
              aria-label={t(`Variable value ${i + 1}`, `ค่าตัวแปร ${i + 1}`)}
              type={v.secret ? 'password' : 'text'}
              autoComplete="off"
              placeholder={
                v.secret && v.isSet
                  ? t(
                      'Set (in the Keychain) · type to change',
                      'ตั้งค่าแล้ว (อยู่ใน Keychain) · พิมพ์เพื่อเปลี่ยน',
                    )
                  : v.secret
                    ? t('Secret, kept in the Keychain', 'ค่าลับ เก็บใน Keychain')
                    : ''
              }
              value={v.value}
              onChange={(e) => set(i, { value: e.target.value })}
            />
            <input
              type="checkbox"
              aria-label={t(`Secret variable ${i + 1}`, `ตัวแปรลับ ${i + 1}`)}
              checked={v.secret}
              disabled={last}
              onChange={(e) => set(i, { secret: e.target.checked, value: '' })}
            />
            <button
              className="btn ghost sm"
              aria-label={t('Delete variable', 'ลบตัวแปร')}
              disabled={last}
              onClick={() => onChange(vars.filter((_, j) => j !== i))}
            >
              ✕
            </button>
          </div>
        );
      })}
    </div>
  );
}

export function EnvDialog({
  collectionId,
  onClose,
}: {
  collectionId: number | null;
  onClose: () => void;
}) {
  const tree = useTree(collectionId);
  const globals = useGlobals();
  const [sel, setSel] = useState<string>('__globals');
  const [draft, setDraft] = useState<Environment | null>(null);
  const [busy, setBusy] = useState(false);
  const envs = tree.data?.environments ?? [];
  // Open on the environment the request uses (else the first one), not on Globals.
  const firstEnv = tree.data?.environments[0]?.name;
  useEffect(() => {
    if (collectionId === null) return;
    const chosen = useApi.getState().envByCollection[collectionId];
    setSel(chosen ?? firstEnv ?? '__globals');
  }, [collectionId, firstEnv]);
  useEffect(() => {
    if (sel === '__globals')
      setDraft(globals.data ? { name: 'Globals', variables: globals.data.variables } : null);
    else if (sel === '__new') setDraft({ name: '', variables: [] });
    else setDraft(envs.find((e) => e.name === sel) ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sel, globals.data, tree.data]);

  const save = async () => {
    if (!draft) return;
    setBusy(true);
    try {
      if (sel === '__globals') {
        await api.http.saveGlobals(draft.variables);
        await queryClient.invalidateQueries({ queryKey: apiKeys.globals });
      } else {
        if (!draft.name.trim()) throw new Error(t('Name the environment', 'ตั้งชื่อ environment'));
        const saved = await api.http.saveEnvironment(
          collectionId!,
          { ...draft, name: draft.name.trim() },
          sel === '__new' ? undefined : sel,
        );
        queryClient.setQueryData(apiKeys.tree(collectionId!), saved);
        setSel(draft.name.trim());
      }
      toast(t('Saved', 'บันทึกแล้ว'));
    } catch (e) {
      toast(errMsg(e), 'bad');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Shell
      open={collectionId !== null}
      onClose={onClose}
      title={`Environments · ${tree.data?.name ?? ''}`}
      wide
    >
      <div className="env-layout">
        <div className="env-list" role="listbox" aria-label="environments">
          <button className={sel === '__globals' ? 'on' : ''} onClick={() => setSel('__globals')}>
            Globals
          </button>
          {envs.map((e) => (
            <button
              key={e.name}
              className={sel === e.name ? 'on' : ''}
              onClick={() => setSel(e.name)}
            >
              {e.name}
            </button>
          ))}
          <button className={sel === '__new' ? 'on' : ''} onClick={() => setSel('__new')}>
            {t('+ New environment', '+ environment ใหม่')}
          </button>
        </div>
        <div className="env-edit">
          {draft && (
            <>
              {sel !== '__globals' && (
                <div className="row" style={{ gap: 8 }}>
                  <Input
                    aria-label={t('Environment name', 'ชื่อ environment')}
                    placeholder={t('e.g. Staging', 'เช่น Staging')}
                    value={draft.name}
                    onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                  />
                  {sel !== '__new' && (
                    <>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={async () =>
                          download(
                            `${sel}.postman_environment.json`,
                            await api.http.exportEnvironment(collectionId!, sel),
                          )
                        }
                      >
                        Export
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={async () => {
                          const ok = await confirmAction({
                            title: t(`Delete environment ${sel}?`, `ลบ environment ${sel}?`),
                            body: t(
                              'Its secret values in the Keychain are deleted too.',
                              'ค่าลับใน Keychain ของ environment นี้จะถูกลบด้วย',
                            ),
                            ok: t('Delete', 'ลบ'),
                            danger: true,
                          });
                          if (!ok) return;
                          queryClient.setQueryData(
                            apiKeys.tree(collectionId!),
                            await api.http.deleteEnvironment(collectionId!, sel),
                          );
                          setSel('__globals');
                        }}
                      >
                        {t('Delete', 'ลบ')}
                      </Button>
                    </>
                  )}
                </div>
              )}
              <p className="hint">
                {sel === '__globals'
                  ? t('Used by every collection · ', 'ใช้ได้ทุก collection · ')
                  : t(
                      'Files environments/*.yaml in the collection folder (can be committed to git) · ',
                      'ไฟล์ environments/*.yaml ในโฟลเดอร์ collection (commit เข้า git ได้) · ',
                    )}
                {t(
                  'Tick “Secret” to keep a value in the Keychain instead of the file · precedence: Globals < Collection < Folder < Environment',
                  'ติ๊ก “ลับ” เพื่อเก็บค่าใน Keychain แทนไฟล์ · ลำดับความสำคัญ: Globals < Collection < Folder < Environment',
                )}
              </p>
              <VarsTable
                vars={draft.variables}
                onChange={(variables) => setDraft({ ...draft, variables })}
              />
              <div className="row" style={{ justifyContent: 'flex-end' }}>
                <Button variant="primary" onClick={() => void save()} disabled={busy}>
                  {t('Save', 'บันทึก')}
                </Button>
              </div>
            </>
          )}
        </div>
      </div>
    </Shell>
  );
}

// --- Folder / collection settings -------------------------------------------------------

export function FolderDialog({
  target,
  onClose,
}: {
  target: { collectionId: number; folderId: string } | null;
  onClose: () => void;
}) {
  const [s, setS] = useState<FolderSettings | null>(null);
  const tree = useTree(target?.collectionId ?? null);
  const globals = useGlobals();
  useEffect(() => {
    setS(null);
    if (target)
      void api.http
        .folder(target.collectionId, target.folderId)
        .then(setS, (e) => toast(errMsg(e), 'bad'));
  }, [target]);
  const isRoot = target?.folderId === '';
  const known = knownVars(tree.data, null, globals.data?.variables);
  return (
    <Shell
      open={!!target}
      onClose={onClose}
      title={
        isRoot ? t('Collection settings', 'ตั้งค่า collection') : t('Folder settings', 'ตั้งค่า folder')
      }
      wide
    >
      {s && target && (
        <div className="scroll-y" style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
          <div className="form-grid">
            <label>{t('Name', 'ชื่อ')}</label>
            <Input
              aria-label={t('Name', 'ชื่อ')}
              value={s.name}
              onChange={(e) => setS({ ...s, name: e.target.value })}
            />
          </div>
          <div className="nav-label">
            {t(
              'Auth (requests inside set to “Inherit” use this)',
              'Auth (request ข้างในที่ตั้งเป็น “สืบทอด” จะใช้ค่านี้)',
            )}
          </div>
          <AuthEditor
            auth={s.auth}
            onChange={(auth) => setS({ ...s, auth })}
            known={known}
            allowInherit={!isRoot}
          />
          <div className="nav-label">
            {isRoot
              ? t(
                  'Collection variables (not secret · kept in the file)',
                  'ตัวแปร ของ collection (ไม่ลับ · เก็บในไฟล์)',
                )
              : t(
                  'Folder variables (not secret · kept in the file)',
                  'ตัวแปร ของ folder (ไม่ลับ · เก็บในไฟล์)',
                )}
          </div>
          <KvTable
            label={t('Variables', 'ตัวแปร')}
            rows={s.variables}
            onChange={(variables) => setS({ ...s, variables })}
            known={known}
            keyPlaceholder="name"
          />
          <div className="row" style={{ justifyContent: 'flex-end', gap: 8 }}>
            <Button onClick={onClose}>{t('Cancel', 'ยกเลิก')}</Button>
            <Button
              variant="primary"
              onClick={async () => {
                try {
                  await api.http.saveFolder(target.collectionId, target.folderId, s);
                  await queryClient.invalidateQueries({
                    queryKey: apiKeys.tree(target.collectionId),
                  });
                  toast(t('Saved', 'บันทึกแล้ว'));
                  onClose();
                } catch (e) {
                  toast(errMsg(e), 'bad');
                }
              }}
            >
              {t('Save', 'บันทึก')}
            </Button>
          </div>
        </div>
      )}
    </Shell>
  );
}

// --- Save as ----------------------------------------------------------------------------

export function SaveDialog({ tab, onClose }: { tab: Tab | null; onClose: () => void }) {
  const cols = useCollections();
  const [col, setCol] = useState<number | null>(null);
  const [parent, setParent] = useState('');
  const [name, setName] = useState('');
  useEffect(() => {
    if (!tab) return;
    setCol(tab.collectionId ?? useApi.getState().collectionId ?? cols.data?.[0]?.id ?? null);
    setParent('');
    setName(tab.draft.name);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab?.key]);
  const tree = useTree(col);
  return (
    <Shell open={!!tab} onClose={onClose} title={t('Save request', 'บันทึก request')}>
      {cols.data && !cols.data.length ? (
        <p className="hint">
          {t(
            'No collections yet · create one with Import → New',
            'ยังไม่มี collection · สร้างก่อนจากปุ่ม Import → สร้างใหม่',
          )}
        </p>
      ) : (
        <form
          style={{ display: 'flex', flexDirection: 'column', gap: 10 }}
          onSubmit={async (e) => {
            e.preventDefault();
            if (
              tab &&
              col !== null &&
              name.trim() &&
              (await saveTabAs(tab, col, parent, name.trim()))
            )
              onClose();
          }}
        >
          <div className="form-grid">
            <label>{t('Name', 'ชื่อ')}</label>
            <Input
              aria-label={t('Request name', 'ชื่อ request')}
              value={name}
              onChange={(e) => setName(e.target.value)}
              autoFocus
            />
            <label>Collection</label>
            <select
              className="input"
              aria-label="Collection"
              value={col ?? ''}
              onChange={(e) => (setCol(Number(e.target.value)), setParent(''))}
            >
              {cols.data?.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </select>
            <label>Folder</label>
            <select
              className="input"
              aria-label="Folder"
              value={parent}
              onChange={(e) => setParent(e.target.value)}
            >
              <option value="">{t('(root)', '(ราก)')}</option>
              {allFolders(tree.data?.children ?? []).map((f) => (
                <option key={f.id} value={f.id}>
                  {'  '.repeat(f.depth)}
                  {f.name}
                </option>
              ))}
            </select>
          </div>
          <div className="row" style={{ justifyContent: 'flex-end' }}>
            <Button type="submit" variant="primary" disabled={col === null || !name.trim()}>
              {t('Save', 'บันทึก')}
            </Button>
          </div>
        </form>
      )}
    </Shell>
  );
}

// --- cURL -------------------------------------------------------------------------------

export function CurlDialog({ text, onClose }: { text: string | null; onClose: () => void }) {
  return (
    <Shell open={text !== null} onClose={onClose} title="cURL" wide>
      <p className="hint">
        {t(
          'Secret variables stay as {{name}} so it is safe to share',
          'ตัวแปรลับยังเป็น {{ชื่อ}} อยู่ เพื่อให้ส่งต่อได้อย่างปลอดภัย',
        )}
      </p>
      <pre className="code curl-out" data-testid="curl-output">
        {text}
      </pre>
      <div className="row" style={{ justifyContent: 'flex-end' }}>
        <Button
          variant="primary"
          onClick={() => {
            void navigator.clipboard?.writeText(text ?? '');
            toast(t('Copied', 'คัดลอกแล้ว'));
          }}
        >
          {t('Copy', 'คัดลอก')}
        </Button>
      </div>
    </Shell>
  );
}
