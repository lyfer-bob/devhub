import { useEffect, useSyncExternalStore } from 'react';
import type { LogCommit } from '@devhub/shared';
import { ApiFailure, api } from '../../lib/api';
import { onGitChanged } from '../../lib/ws';
import type { GraphRow } from './graph/lanes';
import type { LaneRequest, LaneResponse } from './graph/lanes.worker';
import { LANE_COLORS } from './colors';

const FIRST_PAGE = 300;
const NEXT_PAGE = 5000;

export interface LogState {
  commits: LogCommit[];
  rows: GraphRow[];
  maxLanes: number;
  done: boolean;
  error: string | null;
  /** ms from start of load to first rows ready (for the perf budget). */
  firstRowsMs: number | null;
  indexOf: Map<string, number>;
}

const EMPTY: LogState = {
  commits: [],
  rows: [],
  maxLanes: 1,
  done: false,
  error: null,
  firstRowsMs: null,
  indexOf: new Map(),
};

/**
 * Loads the whole log page by page (small first page for a fast first paint, then big pages),
 * and computes lanes in a Web Worker as pages arrive. Reloads when the repo changes on disk.
 */
class LogLoader {
  state: LogState = EMPTY;
  private listeners = new Set<() => void>();
  private worker: Worker | null = null;
  private run = 0;
  private pending = new Map<number, LogCommit[]>();
  private seq = 0;

  constructor(readonly repoId: number) {}

  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };
  private emit(patch: Partial<LogState>) {
    this.state = { ...this.state, ...patch };
    for (const l of this.listeners) l();
  }

  private ensureWorker() {
    if (this.worker) return this.worker;
    const w = new Worker(new URL('./graph/lanes.worker.ts', import.meta.url), { type: 'module' });
    w.onmessage = (e: MessageEvent<LaneResponse>) => {
      const commits = this.pending.get(e.data.seq);
      this.pending.delete(e.data.seq);
      if (!commits) return; // from a cancelled run
      const indexOf = this.state.indexOf;
      const base = this.state.commits.length;
      commits.forEach((c, i) => indexOf.set(c[0], base + i));
      this.emit({
        commits: this.state.commits.concat(commits),
        rows: this.state.rows.concat(e.data.rows),
        maxLanes: e.data.maxLanes,
        firstRowsMs: this.state.firstRowsMs ?? Math.round(performance.now() - this.startedAt),
        // `done` means every row is laid out, not just fetched.
        done: this.fetched && this.pending.size === 0,
      });
    };
    this.worker = w;
    return w;
  }

  private startedAt = 0;
  /** All pages fetched for the current run (rows may still be in the worker). */
  private fetched = false;

  async load() {
    const run = ++this.run;
    this.startedAt = performance.now();
    performance.mark('devhub:git-log:start');
    this.pending.clear();
    this.fetched = false;
    this.state = { ...EMPTY, indexOf: new Map() };
    const w = this.ensureWorker();
    w.postMessage({ type: 'reset', paletteSize: LANE_COLORS.length } satisfies LaneRequest);
    this.emit({});
    let skip = 0;
    let gen: number | undefined;
    try {
      for (;;) {
        const page = await api.log(this.repoId, skip, skip === 0 ? FIRST_PAGE : NEXT_PAGE, gen);
        if (run !== this.run) return;
        if (skip === 0) performance.mark('devhub:git-log:first-page');
        gen = page.gen;
        const seq = ++this.seq;
        this.pending.set(seq, page.commits);
        w.postMessage({
          type: 'push',
          seq,
          commits: page.commits.map((c) => ({ sha: c[0], parents: c[1] })),
        } satisfies LaneRequest);
        skip += page.commits.length;
        if (page.done) break;
      }
      this.fetched = true;
      if (this.pending.size === 0) this.emit({ done: true });
    } catch (err) {
      if (run !== this.run) return;
      if (err instanceof ApiFailure && err.status === 409) return void this.load(); // history moved
      this.emit({ error: err instanceof Error ? err.message : 'load failed', done: true });
    }
  }

  dispose() {
    this.run++;
    this.worker?.terminate();
    this.listeners.clear();
  }
}

const loaders = new Map<number, LogLoader>();

function loaderFor(repoId: number) {
  let l = loaders.get(repoId);
  if (!l) {
    l = new LogLoader(repoId);
    loaders.set(repoId, l);
    void l.load();
  }
  return l;
}

onGitChanged((repoId) => void loaders.get(repoId)?.load());

export function useGitLog(repoId: number): LogState & { reload: () => void } {
  const loader = loaderFor(repoId);
  const state = useSyncExternalStore(loader.subscribe, () => loader.state);
  useEffect(() => {
    // Keep at most the current repo's history in memory.
    for (const [id, l] of loaders) {
      if (id !== repoId) {
        l.dispose();
        loaders.delete(id);
      }
    }
  }, [repoId]);
  return { ...state, reload: () => void loader.load() };
}
