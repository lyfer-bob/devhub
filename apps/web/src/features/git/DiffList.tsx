import { lazy, Suspense, useEffect, useMemo, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Button, Spinner, Tag, type TagTone } from '@devhub/ui';
import { t, type FileChange } from '@devhub/shared';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';
import { useGit } from './store';

const FileDiff = lazy(() => import('./diff/FileDiff'));

/** Files with more changed lines than this wait for a click ("Large file · Load"). */
const AUTO_LOAD_LINES = 3000;

export const STATUS_TONE: Record<string, TagTone> = {
  A: 'green',
  M: 'yellow',
  D: 'red',
  R: 'blue',
  C: 'blue',
  T: 'yellow',
};

export function FileStat({ f }: { f: FileChange }) {
  if (f.added === null) return <span className="muted">bin</span>;
  return (
    <span className="num" style={{ whiteSpace: 'nowrap' }}>
      {f.added > 0 && <span className="plus">+{f.added}</span>}{' '}
      {f.deleted! > 0 && <span className="minus">−{f.deleted}</span>}
    </span>
  );
}

export function FileList({
  files,
  onPick,
  selected = null,
}: {
  files: FileChange[];
  onPick: (path: string) => void;
  /** The file shown on its own, if any. */
  selected?: string | null;
}) {
  return (
    <div className="filelist" style={{ padding: '6px 0', borderBottom: '1px solid var(--border)' }}>
      {files.map((f) => (
        <button
          key={f.path}
          className={selected === f.path ? 'on' : undefined}
          aria-pressed={selected === f.path}
          data-testid="file-pick"
          onClick={() => onPick(f.path)}
          title={f.oldPath ? `${f.oldPath} → ${f.path}` : f.path}
        >
          <Tag tone={STATUS_TONE[f.status] ?? 'default'}>{f.status}</Tag>
          <span className="mono p">
            <bdi>{f.path}</bdi>
          </span>
          <FileStat f={f} />
        </button>
      ))}
    </div>
  );
}

/** Mount children only while near the viewport; keep the last height as a placeholder. */
function useNearViewport(root: HTMLElement | null) {
  const ref = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setNear(!!e?.isIntersecting), {
      root,
      rootMargin: '600px 0px',
    });
    io.observe(el);
    return () => io.disconnect();
  }, [root]);
  return { ref, near };
}

function FileSection({
  repoId,
  from,
  to,
  f,
  root,
}: {
  repoId: number;
  from: string | null;
  to: string;
  f: FileChange;
  root: HTMLElement | null;
}) {
  const { ref, near } = useNearViewport(root);
  const mode = useGit((s) => s.diffMode);
  const openFile = useGit((s) => s.openFile);
  const big = (f.added ?? 0) + (f.deleted ?? 0) > AUTO_LOAD_LINES;
  const [force, setForce] = useState(false);
  const [height, setHeight] = useState(
    Math.min(600, 60 + 20 * Math.min(30, (f.added ?? 0) + (f.deleted ?? 0))),
  );
  const want = near && (!big || force) && f.added !== null;
  const pair = useQuery({
    queryKey: qk.git(repoId, 'pair', from, to, f.path),
    queryFn: () => api.filePair(repoId, { from, to, path: f.path, oldPath: f.oldPath }),
    enabled: want,
    staleTime: Infinity,
  });
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!near && body.current) setHeight(body.current.offsetHeight);
  }, [near]);

  let content;
  if (f.added === null)
    content = (
      <div className="fdiff-note">
        {t('Binary file · no diff shown', 'ไฟล์ binary · ไม่แสดง diff')}
      </div>
    );
  else if (big && !force)
    content = (
      <div className="fdiff-note">
        {t(
          `Large file (${((f.added ?? 0) + (f.deleted ?? 0)).toLocaleString()} changed lines)`,
          `ไฟล์ใหญ่ (${((f.added ?? 0) + (f.deleted ?? 0)).toLocaleString()} บรรทัดที่เปลี่ยน)`,
        )}{' '}
        <Button size="sm" onClick={() => setForce(true)}>
          {t('Load', 'กดเพื่อโหลด')}
        </Button>
      </div>
    );
  else if (!near) content = <div style={{ height }} />;
  else if (pair.isError)
    content = <div className="fdiff-note">{t('Couldn’t load the file', 'โหลดไฟล์ไม่ได้')}</div>;
  else if (!pair.data)
    content = (
      <div className="fdiff-note wait" style={{ height }}>
        <Spinner /> {t('Loading…', 'กำลังโหลด…')}
      </div>
    );
  else if (pair.data.old.tooLarge || pair.data.new.tooLarge)
    content = (
      <div className="fdiff-note">
        {t(
          'File is over 1.5 MB · open it in an editor instead',
          'ไฟล์ใหญ่เกิน 1.5 MB · เปิดดูใน editor แทน',
        )}
      </div>
    );
  else if (pair.data.old.binary || pair.data.new.binary)
    content = (
      <div className="fdiff-note">
        {t('Binary file · no diff shown', 'ไฟล์ binary · ไม่แสดง diff')}
      </div>
    );
  else
    content = (
      <Suspense fallback={<div className="fdiff-note" style={{ height }} />}>
        <FileDiff
          path={f.path}
          oldText={pair.data.old.text ?? ''}
          newText={pair.data.new.text ?? ''}
          mode={mode}
        />
      </Suspense>
    );

  return (
    <section className="fdiff" ref={ref} data-path={f.path} data-testid="file-diff">
      <div className="fdiff-h">
        <Tag tone={STATUS_TONE[f.status] ?? 'default'}>{f.status}</Tag>
        <span className="mono p" title={f.path}>
          {f.oldPath ? `${f.oldPath} → ` : ''}
          {f.path}
        </span>
        <FileStat f={f} />
        {f.status !== 'D' && (
          <>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => openFile({ path: f.path, rev: to, tab: 'history' })}
            >
              History
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => openFile({ path: f.path, rev: to, tab: 'blame' })}
            >
              Blame
            </Button>
          </>
        )}
      </div>
      <div ref={body}>{content}</div>
    </section>
  );
}

/** All file diffs of a commit or comparison. Editors are lazy-mounted per file, so 200+ files never freeze. */
export function DiffList({
  repoId,
  from,
  to,
  files,
  root,
}: {
  repoId: number;
  from: string | null;
  to: string;
  files: FileChange[];
  root: HTMLElement | null;
}) {
  return (
    <div>
      {files.map((f) => (
        <FileSection
          key={`${to}:${f.path}`}
          repoId={repoId}
          from={from}
          to={to}
          f={f}
          root={root}
        />
      ))}
    </div>
  );
}

/**
 * Click a file in the list → only that file's diff is shown (like SourceTree). Click it again,
 * or "All files", to see every file. Resets when the commit / comparison changes.
 */
export function useFilePick(files: FileChange[], resetKey: string, scroller: HTMLElement | null) {
  const [picked, setPicked] = useState<{ key: string; path: string } | null>(null);
  const only =
    picked?.key === resetKey && files.some((f) => f.path === picked.path) ? picked.path : null;
  const shown = useMemo(() => (only ? files.filter((f) => f.path === only) : files), [files, only]);
  const index = only ? files.findIndex((f) => f.path === only) : -1;
  const show = (path: string | null) => {
    setPicked(path ? { key: resetKey, path } : null);
    // Bring the diff into view right under the toolbar.
    requestAnimationFrame(() =>
      scroller
        ?.querySelector<HTMLElement>('[data-diff-toolbar]')
        ?.scrollIntoView({ block: 'start' }),
    );
  };
  return {
    only,
    shown,
    index,
    pick: (path: string) => show(only === path ? null : path),
    all: () => show(null),
    step: (d: 1 | -1) => {
      const next = files[index + d];
      if (next) show(next.path);
    },
  };
}
