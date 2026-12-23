import { memo, useEffect, useRef, type KeyboardEvent } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { dateFormat, relativeTime, type GitRef, type LogCommit } from '@devhub/shared';
import { laneColor } from './colors';
import type { CommitCols } from './store';
import { GraphCell, ROW_H } from './graph/GraphCell';
import type { GraphRow } from './graph/lanes';

const WHEN = { dateStyle: 'medium', timeStyle: 'short' } as const;

export function RefLabel({ r, color }: { r: GitRef; color: string }) {
  const c = r.kind === 'tag' ? 'var(--blue)' : color;
  const label = r.current ? `HEAD → ${r.name}` : r.kind === 'tag' ? `🏷 ${r.name}` : r.name;
  return (
    <span
      className="ref"
      style={{
        color: c,
        background: `color-mix(in srgb, ${c} ${r.kind === 'remote' ? 8 : 16}%, transparent)`,
        opacity: r.kind === 'remote' ? 0.85 : 1,
      }}
    >
      {label}
    </span>
  );
}

const Row = memo(function Row({
  c,
  row,
  gw,
  refs,
  on,
  top,
  cols,
  onSelect,
}: {
  c: LogCommit;
  cols: CommitCols;
  row: GraphRow | undefined;
  gw: number;
  refs: GitRef[] | undefined;
  on: boolean;
  top: number;
  onSelect: (sha: string) => void;
}) {
  const color = row ? laneColor(row.color) : 'var(--accent)';
  return (
    <div
      className={`commit${on ? ' on' : ''}${row ? '' : ' flat'}${cols.msg ? '' : ' no-text'}`}
      style={{ transform: `translateY(${top}px)` }}
      role="option"
      aria-selected={on}
      data-sha={c[0]}
      title={`${c[4]}\n${c[2]} · ${dateFormat(WHEN).format(c[3] * 1000)} · ${c[0].slice(0, 7)}`}
      onClick={() => onSelect(c[0])}
    >
      {row && <GraphCell row={row} width={gw} />}
      {/* Narrow column: the author gives way first, then far lanes; message and time always show. */}
      <div className="msg">
        {refs?.map((r) => (
          <RefLabel key={`${r.kind}:${r.name}`} r={r} color={color} />
        ))}
        {cols.msg && <span className="text">{c[4]}</span>}
      </div>
      {cols.author && <span className="who">{c[2]}</span>}
      {cols.time && <span className="when">{relativeTime(c[3])}</span>}
    </div>
  );
});

/**
 * Virtualised commit list. Only the rows in view (plus overscan) exist in the DOM, so 50k
 * commits scroll like 50. Rows without `rows` (search results) render flat with no graph.
 */
export function CommitList({
  commits,
  rows,
  graphWidth,
  refsBySha,
  selected,
  scrollTo,
  onSelect,
  label,
  cols,
}: {
  cols: CommitCols;
  commits: LogCommit[];
  rows?: GraphRow[];
  graphWidth: number;
  refsBySha: Map<string, GitRef[]>;
  selected: string | null;
  scrollTo?: string | null;
  onSelect: (sha: string) => void;
  label: string;
}) {
  const parent = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({
    count: commits.length,
    getScrollElement: () => parent.current,
    estimateSize: () => ROW_H,
    overscan: 12,
  });

  useEffect(() => {
    if (!scrollTo) return;
    const i = commits.findIndex((c) => c[0] === scrollTo);
    if (i >= 0) v.scrollToIndex(i, { align: 'center' });
  }, [scrollTo, commits, v]);

  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'j' && e.key !== 'k') return;
    e.preventDefault();
    const i = commits.findIndex((c) => c[0] === selected);
    const next = Math.max(
      0,
      Math.min(commits.length - 1, i + (e.key === 'ArrowDown' || e.key === 'j' ? 1 : -1)),
    );
    const c = commits[next];
    if (c) {
      onSelect(c[0]);
      v.scrollToIndex(next);
    }
  };

  return (
    <div
      ref={parent}
      className="scroll"
      tabIndex={0}
      role="listbox"
      aria-label={label}
      onKeyDown={onKey}
      data-testid="commit-list"
    >
      <div className="commits" style={{ height: v.getTotalSize(), position: 'relative' }}>
        {v.getVirtualItems().map((it) => {
          const c = commits[it.index]!;
          return (
            <Row
              key={c[0]}
              c={c}
              row={rows?.[it.index]}
              gw={graphWidth}
              refs={refsBySha.get(c[0])}
              on={c[0] === selected}
              top={it.start}
              cols={cols}
              onSelect={onSelect}
            />
          );
        })}
      </div>
    </div>
  );
}
