import { useNavigate } from '@tanstack/react-router';
import { create } from 'zustand';
import { PAGES, t, type PageId } from '@devhub/shared';
import { api } from './api';
import { useApi } from '../features/api/store';
import { useClaude } from '../features/claude/store';
import { useGit } from '../features/git/store';
import { toast } from '../stores/toast';

/** Cross-page intents that a page reads when it mounts (e.g. which task drawer to open). */
export const useNav = create<{ openTask: string | null; setOpenTask: (id: string | null) => void }>(
  (set) => ({ openTask: null, setOpenTask: (openTask) => set({ openTask }) }),
);

const pathOf = (id: PageId) => PAGES.find((p) => p.id === id)!.path;

/**
 * Jumps used by the command palette and the cross-links (task ↔ branch ↔ session ↔ request).
 * Each one sets the target page's own store, then navigates.
 */
export function useGoto() {
  const navigate = useNavigate();
  const go = (id: PageId) => void navigate({ to: pathOf(id) });
  return {
    page: go,
    task(pageId: string) {
      useNav.getState().setOpenTask(pageId);
      go('tasks');
    },
    session(projectId: number, sessionId: string) {
      const s = useClaude.getState();
      if (s.projectId !== projectId) s.openProject(projectId);
      useClaude.getState().openSession(sessionId);
      go('claude');
    },
    repo(repoId: number) {
      if (useGit.getState().repoId !== repoId) useGit.getState().setRepo(repoId);
      go('git');
    },
    /** Opens the git repo whose folder is `path` (a Claude project folder), if it was added. */
    async repoAt(path: string) {
      const repos = await api.repos().catch(() => []);
      const r = repos.find((x) => x.path === path);
      if (r) this.repo(r.id);
      else {
        toast(
          t(
            'This repo has not been added to the Git Viewer yet',
            'ยังไม่ได้เพิ่ม repo นี้ในหน้า Git Viewer',
          ),
          'warn',
        );
        go('git');
      }
    },
    async request(collectionId: number, requestId: string) {
      go('api');
      try {
        const s = useApi.getState();
        const tab = s.tabs.find(
          (t) => t.collectionId === collectionId && t.requestId === requestId,
        );
        if (s.collectionId !== collectionId) s.setCollection(collectionId);
        if (tab) s.focus(tab.key);
        else s.open(collectionId, requestId, await api.http.request(collectionId, requestId));
      } catch {
        toast(t('Could not open the request', 'เปิด request ไม่ได้'), 'bad');
      }
    },
    meeting(url: string | null) {
      if (url) window.open(url, '_blank', 'noopener,noreferrer');
      else go('calendar');
    },
  };
}
