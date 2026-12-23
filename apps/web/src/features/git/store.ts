import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { SearchField } from '@devhub/shared';

export interface FileViewTarget {
  path: string;
  rev: string;
  tab: 'history' | 'blame';
}

/** Which commit fields the history rows show (the graph and branch labels always show). */
export interface CommitCols {
  msg: boolean;
  author: boolean;
  time: boolean;
}
export const ALL_COLS: CommitCols = { msg: true, author: true, time: true };

/** Widths (px) of the branch list and the commit detail; History takes the rest. */
export interface Panes {
  left: number;
  right: number;
}
export const DEFAULT_PANES: Panes = { left: 220, right: 420 };

interface GitState {
  repoId: number | null;
  selected: string | null;
  /** Middle column: full history or a compare result. */
  compare: { base: string; head: string } | null;
  search: { field: SearchField; q: string } | null;
  diffMode: 'split' | 'unified';
  wide: boolean;
  fileView: FileViewTarget | null;
  /** Ask the history list to scroll to this sha. */
  scrollTo: string | null;
  /** Branch/tag the user is on in the list (`kind:name`); null = the checked-out branch. */
  activeRef: string | null;
  cols: CommitCols;
  panes: Panes;
  setPanes: (p: Panes) => void;
  setActiveRef: (key: string | null) => void;
  setCols: (c: CommitCols) => void;
  setRepo: (id: number | null) => void;
  select: (sha: string | null, scroll?: boolean) => void;
  setCompare: (c: { base: string; head: string } | null) => void;
  setSearch: (s: { field: SearchField; q: string } | null) => void;
  setDiffMode: (m: 'split' | 'unified') => void;
  toggleWide: () => void;
  openFile: (f: FileViewTarget | null) => void;
}

/** Only the chosen repo and view preferences persist (no repo data in localStorage). */
export const useGit = create<GitState>()(
  persist(
    (set) => ({
      repoId: null,
      selected: null,
      compare: null,
      search: null,
      diffMode: 'unified',
      wide: false,
      fileView: null,
      scrollTo: null,
      activeRef: null,
      cols: ALL_COLS,
      panes: DEFAULT_PANES,
      setPanes: (panes) => set({ panes, wide: false }),
      setActiveRef: (activeRef) => set({ activeRef }),
      setCols: (cols) => set({ cols }),
      setRepo: (repoId) =>
        set({
          repoId,
          selected: null,
          compare: null,
          search: null,
          fileView: null,
          activeRef: null,
        }),
      select: (selected, scroll = false) => set({ selected, scrollTo: scroll ? selected : null }),
      setCompare: (compare) => set({ compare, search: null, selected: null }),
      setSearch: (search) => set({ search, compare: null }),
      setDiffMode: (diffMode) => set({ diffMode }),
      toggleWide: () => set((s) => ({ wide: !s.wide })),
      openFile: (fileView) => set({ fileView }),
    }),
    {
      name: 'devhub.git',
      partialize: (s) => ({
        repoId: s.repoId,
        diffMode: s.diffMode,
        wide: s.wide,
        cols: s.cols,
        panes: s.panes,
      }),
    },
  ),
);
