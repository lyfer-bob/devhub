import { useEffect } from 'react';
import { useQuery } from '@tanstack/react-query';
import { t, type PropValue, type TaskBoard } from '@devhub/shared';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { withProp, withTask } from './model';

export const tk = { board: ['tasks', 'board'] as const };

/** Board from the core's SQLite cache: shows instantly, sync happens in the background. */
export function useBoard(staleTime = 5_000) {
  return useQuery({
    queryKey: tk.board,
    queryFn: api.tasks.board,
    staleTime,
    // Comparing ten thousand tasks one by one costs more than drawing the few on screen; an
    // unchanged list is already the same object (see api.ts).
    structuralSharing: false,
  });
}

const POLL_MS = 45_000;

/** Pull changes now and every 45 s while the page is open and visible (Notion has no local webhooks). */
export function usePolling(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    let stopped = false;
    const run = () => {
      if (document.visibilityState !== 'visible') return;
      api.tasks
        .sync()
        .then((b) => !stopped && queryClient.setQueryData(tk.board, b))
        .catch(() => void queryClient.invalidateQueries({ queryKey: tk.board }));
    };
    run();
    const id = setInterval(run, POLL_MS);
    const onVis = () => document.visibilityState === 'visible' && run();
    document.addEventListener('visibilitychange', onVis);
    return () => {
      stopped = true;
      clearInterval(id);
      document.removeEventListener('visibilitychange', onVis);
    };
  }, [enabled]);
}

export async function syncNow(full = false) {
  try {
    queryClient.setQueryData(tk.board, await api.tasks.sync(full));
  } catch (e) {
    toast(errMsg(e), 'bad', 4000);
  }
}

/** Optimistic edit: the UI changes first, rolls back if Notion refuses. */
export async function editProp(pageId: string, propId: string, value: PropValue) {
  await queryClient.cancelQueries({ queryKey: tk.board });
  const before = queryClient.getQueryData<TaskBoard>(tk.board);
  if (before) queryClient.setQueryData(tk.board, withProp(before, pageId, propId, value));
  try {
    const task = await api.tasks.update(pageId, propId, value);
    const cur = queryClient.getQueryData<TaskBoard>(tk.board);
    if (cur) queryClient.setQueryData(tk.board, withTask(cur, task));
    return true;
  } catch (e) {
    if (before) queryClient.setQueryData(tk.board, before);
    toast(t(`Save failed: ${errMsg(e)}`, `บันทึกไม่สำเร็จ: ${errMsg(e)}`), 'bad', 4000);
    return false;
  }
}
