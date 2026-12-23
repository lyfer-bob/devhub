import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Button, Spinner } from '@devhub/ui';
import { count, t, type SearchField } from '@devhub/shared';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';
import { CommitList } from './CommitList';
import { graphWidth } from './graph/GraphCell';
import { useRefs } from './queries';
import { refsBySha } from './refs';
import { ALL_COLS, useGit, type CommitCols } from './store';
import type { LogState } from './useGitLog';

const FIELDS = (): { value: SearchField; label: string }[] => [
  { value: 'message', label: t('Message', 'ข้อความ') },
  { value: 'author', label: t('Author', 'ผู้เขียน') },
  { value: 'sha', label: 'SHA' },
  { value: 'path', label: t('File', 'ไฟล์') },
];

function SearchBar() {
  const search = useGit((s) => s.search);
  const setSearch = useGit((s) => s.setSearch);
  const [field, setField] = useState<SearchField>(search?.field ?? 'message');
  const [q, setQ] = useState(search?.q ?? '');
  useEffect(() => {
    if (!search) setQ('');
  }, [search]);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setSearch(q.trim() ? { field, q: q.trim() } : null);
  };
  return (
    <form className="git-search" onSubmit={submit} role="search">
      <select
        className="input"
        aria-label={t('Search in', 'ค้นหาจาก')}
        value={field}
        onChange={(e) => setField(e.target.value as SearchField)}
      >
        {FIELDS().map((f) => (
          <option key={f.value} value={f.value}>
            {f.label}
          </option>
        ))}
      </select>
      <input
        className="input"
        aria-label={t('Search commits', 'ค้นหา commit')}
        placeholder={t('Search commits on every branch…', 'ค้นหา commit ทุก branch…')}
        value={q}
        onChange={(e) => setQ(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            setQ('');
            setSearch(null);
          }
        }}
      />
      {search && (
        <Button size="sm" variant="ghost" onClick={() => setSearch(null)}>
          {t('Clear', 'ล้าง')}
        </Button>
      )}
    </form>
  );
}

const COLS = (): { key: keyof CommitCols; label: string }[] => [
  { key: 'msg', label: t('Commit message', 'ข้อความ commit') },
  { key: 'author', label: t('Author', 'ผู้เขียน') },
  { key: 'time', label: t('Time', 'เวลา') },
];

/** Dropdown of checkboxes: which commit fields the rows show. */
function ColumnsMenu() {
  const cols = useGit((s) => s.cols);
  const setCols = useGit((s) => s.setCols);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: globalThis.KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    document.addEventListener('mousedown', close);
    document.addEventListener('keydown', esc);
    return () => {
      document.removeEventListener('mousedown', close);
      document.removeEventListener('keydown', esc);
    };
  }, [open]);
  const all = COLS();
  const shown = all.filter((c) => cols[c.key]).length;
  return (
    <div className="cols-menu" ref={box}>
      <Button
        size="sm"
        variant="ghost"
        aria-haspopup="true"
        aria-expanded={open}
        title={t('Choose what each commit row shows', 'เลือกข้อมูลที่แสดงในแต่ละ commit')}
        onClick={() => setOpen(!open)}
      >
        {t('Show:', 'แสดง')}{' '}
        {shown === all.length
          ? t('all', 'ทั้งหมด')
          : shown === 0
            ? t('graph only', 'แค่ graph')
            : `${shown}/${all.length}`}{' '}
        ▾
      </Button>
      {open && (
        <div
          className="cols-pop"
          role="group"
          aria-label={t('What each commit row shows', 'ข้อมูลที่แสดงในแต่ละ commit')}
        >
          {all.map((c) => (
            <label key={c.key}>
              <input
                type="checkbox"
                checked={cols[c.key]}
                onChange={(e) => setCols({ ...cols, [c.key]: e.target.checked })}
              />
              {c.label}
            </label>
          ))}
          <div className="row">
            <Button size="sm" variant="ghost" onClick={() => setCols(ALL_COLS)}>
              {t('Show all', 'แสดงทั้งหมด')}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setCols({ msg: false, author: false, time: false })}
            >
              {t('Hide all', 'ซ่อนทั้งหมด')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

export function HistoryPanel({ repoId, log }: { repoId: number; log: LogState }) {
  const refs = useRefs(repoId);
  const bySha = useMemo(() => refsBySha(refs.data), [refs.data]);
  const { selected, select, scrollTo, search, cols } = useGit();
  const pick = (sha: string) => select(sha);
  const results = useQuery({
    queryKey: qk.git(repoId, 'search', search?.field ?? null, search?.q ?? null),
    queryFn: () => api.search(repoId, search!.field, search!.q),
    enabled: !!search,
  });

  // Select the HEAD commit the first time history appears.
  const head = refs.data?.head ?? null;
  useEffect(() => {
    if (!selected && head && log.commits.length) select(head);
  }, [selected, head, log.commits.length, select]);

  const gw = graphWidth(log.maxLanes);

  return (
    <div
      className="card git-col"
      data-testid="history"
      data-first-rows-ms={log.firstRowsMs ?? undefined}
      data-done={log.done || undefined}
    >
      <div className="card-h">
        History
        <span className="sub">
          {search
            ? results.data
              ? t(
                  `${results.data.commits.length}${results.data.truncated ? '+' : ''} commits found`,
                  `พบ ${results.data.commits.length}${results.data.truncated ? '+' : ''} commit`,
                )
              : t('Searching…', 'กำลังค้นหา…')
            : t(
                `All branches · ${log.done ? count(log.commits.length, 'commit') : `${log.commits.length.toLocaleString()}… commits`} · updates automatically`,
                `ทุก branch · ${log.commits.length.toLocaleString()}${log.done ? '' : '…'} commit · อัปเดตอัตโนมัติ`,
              )}
        </span>
        {!log.done && !search && <Spinner />}
        <ColumnsMenu />
      </div>
      <SearchBar />
      {log.error && (
        <div className="fdiff-note">
          {t('Couldn’t load history:', 'โหลด history ไม่ได้:')} {log.error}
        </div>
      )}
      {search ? (
        results.data && results.data.commits.length === 0 ? (
          <div className="fdiff-note">
            {t(`No commits match “${search.q}”`, `ไม่พบ commit ที่ตรงกับ “${search.q}”`)}
          </div>
        ) : (
          <CommitList
            label={t('Search results', 'ผลการค้นหา')}
            commits={results.data?.commits ?? []}
            graphWidth={0}
            refsBySha={bySha}
            selected={selected}
            cols={cols}
            onSelect={pick}
          />
        )
      ) : log.done && !log.commits.length && !log.error ? (
        <div className="fdiff-note">{t('This repo has no commits yet', 'repo นี้ยังไม่มี commit')}</div>
      ) : (
        <CommitList
          label="History"
          commits={log.commits}
          rows={log.rows}
          graphWidth={gw}
          refsBySha={bySha}
          selected={selected}
          scrollTo={scrollTo}
          cols={cols}
          onSelect={pick}
        />
      )}
    </div>
  );
}
