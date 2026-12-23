import { useEffect, useMemo, useRef } from 'react';
import { create } from 'zustand';
import { t, type ChatItem, type OpenedFile, type TaskBoard } from '@devhub/shared';
import { api } from '../../lib/api';
import { openExternal } from '../../lib/external';
import { useGoto } from '../../lib/goto';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import type { LinkHandlers } from '../tasks/markdown';
import { notionPageId } from '../tasks/mdlinks';
import { tk } from '../tasks/queries';
import { errMsg } from './util';

/** The file shown on top of the chat. */
export const useFileView = create<{ projectId: number; file: OpenedFile | null }>(() => ({
  projectId: 0,
  file: null,
}));

export async function openFile(projectId: number, path: string, reveal = false) {
  try {
    const file = await api.claude.openFile(projectId, path, reveal);
    if (file.action === 'view') useFileView.setState({ projectId, file });
  } catch (e) {
    toast(errMsg(e), 'bad');
  }
}

/**
 * Claude often names a file it just worked on without its folder: `TASK.md` for
 * `docs/2026/TASK.md`. The last tool call on a file of that name says which one it is.
 */
export function fullPath(path: string, items: ChatItem[]): string {
  if (/[\\/]/.test(path)) return path;
  const [, name = path, line = ''] = /^(.*?)((?::\d+.*)?)$/.exec(path) ?? [];
  const used = items.findLast(
    (i) =>
      i.kind === 'tool' &&
      typeof i.input.file_path === 'string' &&
      i.input.file_path.split(/[\\/]/).pop() === name,
  );
  return used?.kind === 'tool' ? `${used.input.file_path as string}${line}` : path;
}

const LOCAL = /^(localhost|127\.0\.0\.1|\[::1\])$/;

/** Links in Claude's answers: tasks open in DevHub, files here or in their app, sites outside. */
export function useLinkHandlers(projectId: number, items: ChatItem[]): LinkHandlers {
  const goto = useGoto();
  const latest = useRef(items);
  useEffect(() => {
    latest.current = items;
  });
  return useMemo(
    () => ({
      web(e, url) {
        const id = notionPageId(url);
        const board = queryClient.getQueryData<TaskBoard>(tk.board);
        if (id && board?.tasks.some((x) => x.id === id)) {
          e.preventDefault();
          goto.task(id);
          return;
        }
        const u = new URL(url);
        if (u.protocol === 'http:' && !LOCAL.test(u.hostname)) {
          // The desktop app hands only https links (and this machine's own) to the browser.
          e.preventDefault();
          void navigator.clipboard.writeText(url).catch(() => {});
          toast(
            t(
              'Not a secure (https) link: the address was copied instead',
              'ลิงก์นี้ไม่ใช่ https จึงคัดลอกที่อยู่ให้แทน',
            ),
            'warn',
          );
          return;
        }
        openExternal(e, url);
      },
      file: (path) => void openFile(projectId, fullPath(path, latest.current)),
    }),
    // `goto` is new on every render but only wraps `navigate`, which is stable.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [projectId],
  );
}
