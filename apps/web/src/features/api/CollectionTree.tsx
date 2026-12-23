import { useDeferredValue, useMemo, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { relativeTime, t, type CollectionTree as Tree, type TreeNode } from '@devhub/shared';
import { Button, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { download, errMsg } from './actions';
import { apiKeys, useCollections, useHistory, useTree } from './queries';
import { blankRequest, useApi } from './store';
import { ask, askText, confirmAction } from '../../stores/confirm';
import { highlight, search, searchIndex } from './search';

const SHORT: Record<string, string> = { DELETE: 'DEL', OPTIONS: 'OPT' };

function Method({ m }: { m: string }) {
  return <span className={`m ${m}`}>{SHORT[m] ?? m}</span>;
}

/** Open a saved request (focus its tab if it is already open). */
async function openRequest(collectionId: number, id: string) {
  const s = useApi.getState();
  const existing = s.tabs.find(
    (t) => t.collectionId === collectionId && t.requestId === id && t.draft,
  );
  if (existing) return s.focus(existing.key);
  try {
    s.open(collectionId, id, await api.http.request(collectionId, id));
  } catch (e) {
    toast(errMsg(e), 'bad');
  }
}

/** Most search hits drawn per collection; the rest are counted (keeps typing smooth). */
const MAX_HITS = 200;

function Hl({ text, q }: { text: string; q: string }) {
  return <>{highlight(text, q).map((p, i) => (p.hit ? <mark key={i}>{p.t}</mark> : p.t))}</>;
}

/** Search results of one collection: a flat list, best match first. */
function SearchHits({ tree, q }: { tree: Tree; q: string }) {
  const active = useApi((s) => s.tabs.find((t) => t.key === s.active));
  const index = useMemo(() => searchIndex(tree), [tree]);
  const hits = useMemo(() => search(index, q), [index, q]);
  if (!hits.length)
    return (
      <div className="hint search-none">
        {t(`Nothing found in ${tree.name}`, `ไม่พบใน ${tree.name}`)}
      </div>
    );
  return (
    <>
      {hits.slice(0, MAX_HITS).map((h) => (
        <div
          key={h.id}
          className={`req search-hit${active?.collectionId === tree.id && active.requestId === h.id ? ' on' : ''}`}
          role="treeitem"
          tabIndex={0}
          title={[...h.path, h.name].join(' / ') + (h.url ? `\n${h.url}` : '')}
          onClick={() => void openRequest(tree.id, h.id)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') void openRequest(tree.id, h.id);
            const all = [...document.querySelectorAll<HTMLElement>('.search-hit')];
            const at = all.indexOf(e.currentTarget);
            if (e.key === 'ArrowDown') {
              e.preventDefault();
              all[at + 1]?.focus();
            }
            if (e.key === 'ArrowUp') {
              e.preventDefault();
              (all[at - 1] ?? document.querySelector<HTMLElement>('.tree-search input'))?.focus();
            }
          }}
        >
          <Method m={h.method} />
          <span className="hit-text">
            <span className="nm">
              <Hl text={h.name} q={q} />
            </span>
            <span className="hit-url">
              {h.path.length ? `${h.path.join(' / ')} · ` : ''}
              <Hl text={h.url.replace(/^\{\{baseUrl\}\}/, '')} q={q} />
            </span>
          </span>
        </div>
      ))}
      {hits.length > MAX_HITS && (
        <div className="hint search-none">
          {t(
            `Showing ${MAX_HITS} of ${hits.length} · type more to narrow down`,
            `แสดง ${MAX_HITS} จาก ${hits.length} รายการ · พิมพ์เพิ่มให้แคบลง`,
          )}
        </div>
      )}
    </>
  );
}

/** Tree item actions (plain functions, no hooks). */
function treeActions(tree: Tree) {
  const refresh = () => queryClient.invalidateQueries({ queryKey: apiKeys.tree(tree.id) });
  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    try {
      await fn();
      await refresh();
      if (ok) toast(ok);
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
  };
  return {
    newRequest: (parent: string) =>
      run(async () => {
        const req = blankRequest();
        const { id } = await api.http.createRequest(tree.id, parent, req);
        useApi.getState().open(tree.id, id, req);
      }),
    newFolder: async (parent: string) => {
      const name = await askText({
        title: t('New folder', 'folder ใหม่'),
        input: t('New folder name', 'ชื่อ folder ใหม่'),
        ok: t('Create', 'สร้าง'),
      });
      if (name) await run(() => api.http.createFolder(tree.id, parent, name));
    },
    duplicate: (id: string) =>
      run(async () => {
        const { id: copy } = await api.http.duplicate(tree.id, id);
        useApi.getState().open(tree.id, copy, await api.http.request(tree.id, copy));
      }),
    remove: async (n: TreeNode) => {
      const ok = await confirmAction({
        title:
          n.kind === 'folder'
            ? t(
                `Delete folder “${n.name}” and every request in it?`,
                `ลบ folder “${n.name}” และทุก request ข้างใน?`,
              )
            : t(`Delete “${n.name}”?`, `ลบ “${n.name}”?`),
        body: t(
          'Its file in the collection folder is deleted too.',
          'ไฟล์ในโฟลเดอร์ collection จะถูกลบด้วย',
        ),
        ok: t('Delete', 'ลบ'),
        danger: true,
      });
      if (!ok) return;
      void run(
        async () => {
          await api.http.remove(tree.id, n.id);
          useApi.getState().retarget(tree.id, n.id, null);
        },
        t('Deleted', 'ลบแล้ว'),
      );
    },
  };
}

function Node({
  n,
  tree,
  depth,
  open,
  toggle,
  onFolder,
}: {
  n: TreeNode;
  tree: Tree;
  depth: number;
  open: Set<string>;
  toggle: (id: string) => void;
  onFolder: (collectionId: number, folderId: string) => void;
}) {
  const active = useApi((s) => s.tabs.find((t) => t.key === s.active));
  const a = treeActions(tree);
  const pad = { paddingLeft: 8 + depth * 16 };
  if (n.kind === 'request')
    return (
      <div
        className={`req${active?.collectionId === tree.id && active.requestId === n.id ? ' on' : ''}`}
        style={pad}
        role="treeitem"
        aria-selected={active?.requestId === n.id}
        tabIndex={0}
        onClick={() => void openRequest(tree.id, n.id)}
      >
        <Method m={n.method} />
        <span className="nm">{n.name}</span>
        <span className="acts">
          <button
            className="btn ghost sm"
            title={t('Duplicate', 'ทำสำเนา')}
            aria-label={t(`Duplicate ${n.name}`, `ทำสำเนา ${n.name}`)}
            onClick={(e) => (e.stopPropagation(), void a.duplicate(n.id))}
          >
            ⧉
          </button>
          <button
            className="btn ghost sm"
            title={t('Delete', 'ลบ')}
            aria-label={t(`Delete ${n.name}`, `ลบ ${n.name}`)}
            onClick={(e) => (e.stopPropagation(), void a.remove(n))}
          >
            ✕
          </button>
        </span>
      </div>
    );
  const isOpen = open.has(n.id);
  return (
    <>
      <div
        className="folder"
        style={pad}
        role="treeitem"
        aria-expanded={isOpen}
        tabIndex={0}
        onClick={() => toggle(n.id)}
      >
        {isOpen ? '▾' : '▸'} <span className="nm">{n.name}</span>
        <span className="acts">
          <button
            className="btn ghost sm"
            title={t('New request', 'request ใหม่')}
            aria-label={t(`New request in ${n.name}`, `request ใหม่ใน ${n.name}`)}
            onClick={(e) => (e.stopPropagation(), void a.newRequest(n.id))}
          >
            +
          </button>
          <button
            className="btn ghost sm"
            title={t('Folder settings', 'ตั้งค่า folder')}
            aria-label={t(`Settings for ${n.name}`, `ตั้งค่า ${n.name}`)}
            onClick={(e) => (e.stopPropagation(), onFolder(tree.id, n.id))}
          >
            ⚙
          </button>
          <button
            className="btn ghost sm"
            title={t('Delete', 'ลบ')}
            aria-label={t(`Delete ${n.name}`, `ลบ ${n.name}`)}
            onClick={(e) => (e.stopPropagation(), void a.remove(n))}
          >
            ✕
          </button>
        </span>
      </div>
      {isOpen &&
        n.children.map((c) => (
          <Node
            key={c.id}
            n={c}
            tree={tree}
            depth={depth + 1}
            open={open}
            toggle={toggle}
            onFolder={onFolder}
          />
        ))}
    </>
  );
}

function CollectionBlock({
  id,
  q,
  onFolder,
  onEnv,
}: {
  id: number;
  /** Search text; while set, the block lists matching requests instead of the tree. */
  q: string;
  onFolder: (c: number, f: string) => void;
  onEnv: (c: number) => void;
}) {
  const tree = useTree(id);
  const [open, setOpen] = useState<Set<string>>(() => new Set(['']));
  const toggle = (k: string) =>
    setOpen((s) => (s.has(k) ? new Set([...s].filter((x) => x !== k)) : new Set([...s, k])));
  const summary = useCollections().data?.find((c) => c.id === id);
  const remove = useMutation({
    mutationFn: (files: boolean) => api.http.removeCollection(id, files),
    onSuccess: (list, files) => {
      queryClient.setQueryData(apiKeys.collections, list);
      queryClient.removeQueries({ queryKey: apiKeys.tree(id) });
      toast(
        files
          ? t(
              'Collection deleted and its files moved to the Trash',
              'ลบ collection และย้ายไฟล์ไปถังขยะแล้ว',
            )
          : t('Collection removed from the list', 'เอา collection ออกจากรายการแล้ว'),
      );
    },
    onError: (e) => toast(errMsg(e), 'bad'),
  });
  if (tree.isError)
    return (
      <div className="folder" title={errMsg(tree.error)}>
        ⚠ {t('Couldn’t load the collection', 'โหลด collection ไม่ได้')}
        <button className="btn ghost sm" onClick={() => remove.mutate(false)}>
          {t('Remove', 'เอาออก')}
        </button>
      </div>
    );
  if (!tree.data)
    return (
      <div className="folder">
        <Spinner />
      </div>
    );
  const col = tree.data;
  const a = treeActions(col);
  const isOpen = open.has('') || !!q;
  return (
    <div data-testid={`collection-${col.name}`}>
      <div
        className="folder root"
        role="treeitem"
        aria-expanded={isOpen}
        tabIndex={0}
        onClick={() => toggle('')}
      >
        {isOpen ? '▾' : '▸'} <span className="nm">{col.name}</span>
        <span className="acts">
          <button
            className="btn ghost sm"
            title={t('New request', 'request ใหม่')}
            aria-label={t(`New request in ${col.name}`, `request ใหม่ใน ${col.name}`)}
            onClick={(e) => (e.stopPropagation(), void a.newRequest(''))}
          >
            +
          </button>
          <button
            className="btn ghost sm"
            title={t('New folder', 'folder ใหม่')}
            aria-label={t(`New folder in ${col.name}`, `folder ใหม่ใน ${col.name}`)}
            onClick={(e) => (e.stopPropagation(), a.newFolder(''))}
          >
            ▤
          </button>
          <button
            className="btn ghost sm"
            title="Environments"
            aria-label={t(`Environments of ${col.name}`, `Environments ของ ${col.name}`)}
            onClick={(e) => (e.stopPropagation(), onEnv(col.id))}
          >
            {'{}'}
          </button>
          <button
            className="btn ghost sm"
            title={t('Collection settings', 'ตั้งค่า collection')}
            aria-label={t(`Settings for ${col.name}`, `ตั้งค่า ${col.name}`)}
            onClick={(e) => (e.stopPropagation(), onFolder(col.id, ''))}
          >
            ⚙
          </button>
          <button
            className="btn ghost sm"
            title={t('Export as Postman v2.1', 'Export เป็น Postman v2.1')}
            aria-label={`Export ${col.name}`}
            onClick={async (e) => {
              e.stopPropagation();
              try {
                download(
                  `${col.name}.postman_collection.json`,
                  await api.http.exportPostman(col.id),
                );
              } catch (err) {
                toast(errMsg(err), 'bad');
              }
            }}
          >
            ⇩
          </button>
          <button
            className="btn ghost sm"
            title={t('Delete collection', 'ลบ collection')}
            aria-label={t(`Delete collection ${col.name}`, `ลบ collection ${col.name}`)}
            onClick={async (e) => {
              e.stopPropagation();
              const managed = !!summary?.managed;
              const r = await ask({
                title: t(`Delete collection “${col.name}”?`, `ลบ collection “${col.name}”?`),
                body: managed
                  ? t(
                      'Removes it from the list. If you also delete the files, the collection folder is moved to the Trash and the environments’ secret values in the Keychain are deleted.',
                      'เอาออกจากรายการ ถ้าเลือกลบไฟล์ด้วย โฟลเดอร์ collection จะถูกย้ายไปถังขยะ และค่าลับของ environment ใน Keychain จะถูกลบ',
                    )
                  : t(
                      `Only removes it from the list. The folder ${col.path} was opened from outside, so it is not touched.`,
                      `เอาออกจากรายการเท่านั้น โฟลเดอร์ ${col.path} เปิดมาจากภายนอก จึงไม่ถูกแตะ`,
                    ),
                ok: t('Delete', 'ลบ'),
                danger: true,
                ...(managed
                  ? { check: t('Delete the files too (move to Trash)', 'ลบไฟล์ด้วย (ย้ายไปถังขยะ)') }
                  : {}),
              });
              if (!r.ok) return;
              remove.mutate(r.checked);
            }}
          >
            🗑
          </button>
        </span>
      </div>
      {q && <SearchHits tree={col} q={q} />}
      {isOpen &&
        !q &&
        col.children.map((c) => (
          <Node
            key={c.id}
            n={c}
            tree={col}
            depth={1}
            open={open}
            toggle={toggle}
            onFolder={onFolder}
          />
        ))}
      {isOpen && !q && !col.children.length && (
        <div className="hint" style={{ padding: '2px 0 6px 26px' }}>
          {t('No requests yet', 'ยังไม่มี request')}
        </div>
      )}
    </div>
  );
}

export function CollectionSidebar({
  onImport,
  onFolder,
  onEnv,
}: {
  onImport: () => void;
  onFolder: (c: number, f: string) => void;
  onEnv: (c: number) => void;
}) {
  const cols = useCollections();
  const history = useHistory();
  const open = useApi((s) => s.open);
  const [query, setQuery] = useState('');
  // Typing stays instant; the result list renders at lower priority.
  const q = useDeferredValue(query.trim());
  return (
    <div className="card tree" role="tree" aria-label="Collections">
      <div className="row between" style={{ padding: '4px 6px 8px' }}>
        <b>Collections</b>
        <div className="row" style={{ gap: 4 }}>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => open(useApi.getState().collectionId, null, blankRequest(), false)}
          >
            {t('+ New', '+ ใหม่')}
          </Button>
          <Button size="sm" variant="ghost" onClick={onImport}>
            Import
          </Button>
        </div>
      </div>
      {!!cols.data?.length && (
        <div className="tree-search">
          <input
            className="input"
            type="search"
            aria-label={t('Search requests', 'ค้นหา request')}
            placeholder={t(
              'Search requests · name, path, method',
              'ค้นหา request · ชื่อ, path, method',
            )}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') setQuery('');
              if (e.key === 'ArrowDown' || e.key === 'Enter') {
                e.preventDefault();
                const first = document.querySelector<HTMLElement>('.search-hit');
                if (e.key === 'Enter') first?.click();
                else first?.focus();
              }
            }}
          />
        </div>
      )}
      {cols.data?.map((c) => (
        <CollectionBlock key={c.id} id={c.id} q={q} onFolder={onFolder} onEnv={onEnv} />
      ))}
      {cols.data && !cols.data.length && (
        <p className="hint" style={{ padding: '0 8px' }}>
          {t(
            'No collections yet · press Import to bring one in from Postman or create a new one',
            'ยังไม่มี collection · กด Import เพื่อนำเข้าจาก Postman หรือสร้างใหม่',
          )}
        </p>
      )}
      <div className="row between folder" style={{ marginTop: 8 }}>
        <span>History</span>
        {!!history.data?.length && (
          <button
            className="btn ghost sm"
            onClick={async () => {
              if (
                !(await confirmAction({
                  title: t('Clear all history?', 'ล้าง history ทั้งหมด?'),
                  ok: t('Clear', 'ล้าง'),
                  danger: true,
                }))
              )
                return;
              await api.http.clearHistory();
              void queryClient.invalidateQueries({ queryKey: apiKeys.history });
            }}
          >
            {t('Clear', 'ล้าง')}
          </button>
        )}
      </div>
      <div data-testid="history">
        {history.data?.slice(0, 50).map((h) => (
          <div
            key={h.id}
            className="req"
            role="treeitem"
            tabIndex={0}
            title={h.error ?? h.url}
            onClick={async () => {
              try {
                const d = await api.http.historyItem(h.id);
                open(
                  d.collectionId,
                  null,
                  { ...d.request, name: `${d.request.name} (history)` },
                  false,
                );
                if (JSON.stringify(d.request).includes('••••••'))
                  toast(
                    t(
                      'Secret values are hidden in history · fill them in again before sending',
                      'ค่าลับใน history ถูกซ่อนไว้ ต้องใส่ใหม่ก่อนส่ง',
                    ),
                  );
              } catch (e) {
                toast(errMsg(e), 'bad');
              }
            }}
          >
            <Method m={h.method} />
            <span className="nm muted">
              {h.url.replace(/^(\{\{[^}]+\}\}|https?:\/\/[^/]+)/, '') || h.url} ·{' '}
              {h.status ?? 'ERR'} · {relativeTime(Math.floor(Date.parse(h.at) / 1000))}
            </span>
          </div>
        ))}
        {history.data && !history.data.length && (
          <p className="hint" style={{ padding: '0 8px' }}>
            {t('No requests sent yet', 'ยังไม่มี request ที่ส่ง')}
          </p>
        )}
      </div>
    </div>
  );
}
