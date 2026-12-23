import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { ApiRequest, SendResponse } from '@devhub/shared';

export interface Tab {
  key: string;
  collectionId: number | null;
  /** Saved request this tab edits; null for an unsaved draft. */
  requestId: string | null;
  draft: ApiRequest;
  /** JSON of the last saved version, for the "unsaved" dot. */
  saved: string | null;
}

export const blankRequest = (): ApiRequest => ({
  name: 'New request',
  method: 'GET',
  url: '',
  params: [],
  headers: [],
  body: { mode: 'none' },
  auth: { type: 'inherit' },
  scripts: {},
});

let seq = 0;
const newKey = () => `t${Date.now().toString(36)}${(seq++).toString(36)}`;

interface ApiState {
  collectionId: number | null;
  envByCollection: Record<number, string | null>;
  tabs: Tab[];
  active: string | null;
  responses: Record<string, SendResponse>;
  sending: Record<string, AbortController>;
  setCollection: (id: number | null) => void;
  setEnv: (collectionId: number, name: string | null) => void;
  open: (
    collectionId: number | null,
    requestId: string | null,
    req: ApiRequest,
    saved?: boolean,
  ) => string;
  focus: (key: string) => void;
  close: (key: string) => void;
  update: (key: string, patch: Partial<ApiRequest>) => void;
  markSaved: (key: string, requestId: string, collectionId: number) => void;
  /** Rename/move/delete in the tree: keep tabs pointing at the right file. */
  retarget: (collectionId: number, from: string, to: string | null) => void;
  setResponse: (key: string, r: SendResponse | null) => void;
  setSending: (key: string, c: AbortController | null) => void;
}

/**
 * Only references to saved requests persist (collection + file id). Drafts and responses stay in
 * memory: a draft may hold a token the user typed, and secrets never go to localStorage.
 */
export const useApi = create<ApiState>()(
  persist(
    (set, get) => ({
      collectionId: null,
      envByCollection: {},
      tabs: [],
      active: null,
      responses: {},
      sending: {},
      setCollection: (collectionId) => set({ collectionId }),
      setEnv: (id, name) => set((s) => ({ envByCollection: { ...s.envByCollection, [id]: name } })),
      open: (collectionId, requestId, req, saved = !!requestId) => {
        const existing = requestId
          ? get().tabs.find((t) => t.collectionId === collectionId && t.requestId === requestId)
          : null;
        if (existing) {
          set({ active: existing.key });
          return existing.key;
        }
        const tab: Tab = {
          key: newKey(),
          collectionId,
          requestId,
          draft: req,
          saved: saved ? JSON.stringify(req) : null,
        };
        set((s) => ({ tabs: [...s.tabs, tab], active: tab.key }));
        return tab.key;
      },
      focus: (active) => set({ active }),
      close: (key) =>
        set((s) => {
          get().sending[key]?.abort();
          const i = s.tabs.findIndex((t) => t.key === key);
          const tabs = s.tabs.filter((t) => t.key !== key);
          const { [key]: _r, ...responses } = s.responses;
          return {
            tabs,
            responses,
            active: s.active === key ? (tabs[Math.max(0, i - 1)]?.key ?? null) : s.active,
          };
        }),
      update: (key, patch) =>
        set((s) => ({
          tabs: s.tabs.map((t) => (t.key === key ? { ...t, draft: { ...t.draft, ...patch } } : t)),
        })),
      markSaved: (key, requestId, collectionId) =>
        set((s) => ({
          tabs: s.tabs.map((t) =>
            t.key === key ? { ...t, requestId, collectionId, saved: JSON.stringify(t.draft) } : t,
          ),
        })),
      retarget: (collectionId, from, to) =>
        set((s) => ({
          tabs: s.tabs.map((t) => {
            if (t.collectionId !== collectionId || !t.requestId) return t;
            if (t.requestId === from || t.requestId.startsWith(`${from}/`))
              return to === null
                ? { ...t, requestId: null, saved: null }
                : { ...t, requestId: to + t.requestId.slice(from.length) };
            return t;
          }),
        })),
      setResponse: (key, r) =>
        set((s) => {
          const { [key]: _old, ...rest } = s.responses;
          return { responses: r ? { ...rest, [key]: r } : rest };
        }),
      setSending: (key, c) =>
        set((s) => {
          const { [key]: _old, ...rest } = s.sending;
          return { sending: c ? { ...rest, [key]: c } : rest };
        }),
    }),
    {
      name: 'devhub.api',
      partialize: (s) => ({
        collectionId: s.collectionId,
        envByCollection: s.envByCollection,
        active: s.active,
        // Saved requests only, without their content (reloaded from disk on start).
        tabs: s.tabs
          .filter((t) => t.requestId)
          .map((t) => ({
            key: t.key,
            collectionId: t.collectionId,
            requestId: t.requestId,
            draft: null,
            saved: null,
          })),
      }),
      merge: (persisted, current) => {
        const p = persisted as Partial<ApiState> & {
          tabs?: (Omit<Tab, 'draft'> & { draft: null })[];
        };
        return {
          ...current,
          ...p,
          tabs: (p.tabs ?? []).map((t) => ({
            ...t,
            draft: null as unknown as ApiRequest,
            saved: null,
          })),
        };
      },
    },
  ),
);

export const isDirty = (t: Tab) => t.saved === null || t.saved !== JSON.stringify(t.draft);
