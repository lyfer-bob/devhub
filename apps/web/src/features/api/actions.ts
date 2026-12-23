import { t } from '@devhub/shared';
import { api, ApiFailure } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { apiKeys } from './queries';
import { useApi, type Tab } from './store';

export { fullUrl, splitUrl } from './url';

const errMsg = (e: unknown) =>
  e instanceof ApiFailure && e.message !== e.code
    ? e.message
    : e instanceof Error
      ? e.message
      : t('Something went wrong', 'ผิดพลาด');

export async function sendTab(tab: Tab) {
  const s = useApi.getState();
  s.sending[tab.key]?.abort();
  const ctrl = new AbortController();
  s.setSending(tab.key, ctrl);
  try {
    const res = await api.http.send(
      {
        collectionId: tab.collectionId,
        requestId: tab.requestId,
        environment:
          tab.collectionId !== null ? (s.envByCollection[tab.collectionId] ?? null) : null,
        request: tab.draft,
      },
      ctrl.signal,
    );
    useApi.getState().setResponse(tab.key, res);
    void queryClient.invalidateQueries({ queryKey: apiKeys.history });
  } catch (e) {
    if (ctrl.signal.aborted) return;
    toast(t(`Send failed: ${errMsg(e)}`, `ส่งไม่สำเร็จ: ${errMsg(e)}`), 'bad');
  } finally {
    if (useApi.getState().sending[tab.key] === ctrl) useApi.getState().setSending(tab.key, null);
  }
}

export function cancelTab(key: string) {
  const s = useApi.getState();
  s.sending[key]?.abort();
  s.setSending(key, null);
}

export async function saveTab(tab: Tab): Promise<boolean> {
  if (tab.collectionId === null || !tab.requestId) return false;
  try {
    await api.http.saveRequest(tab.collectionId, tab.requestId, tab.draft);
    useApi.getState().markSaved(tab.key, tab.requestId, tab.collectionId);
    void queryClient.invalidateQueries({ queryKey: apiKeys.tree(tab.collectionId) });
    toast(t('Saved', 'บันทึกแล้ว'));
    return true;
  } catch (e) {
    toast(t(`Couldn’t save: ${errMsg(e)}`, `บันทึกไม่ได้: ${errMsg(e)}`), 'bad');
    return false;
  }
}

export async function saveTabAs(tab: Tab, collectionId: number, parent: string, name: string) {
  try {
    const draft = { ...tab.draft, name };
    const { id } = await api.http.createRequest(collectionId, parent, draft);
    useApi.getState().update(tab.key, { name });
    useApi.getState().markSaved(tab.key, id, collectionId);
    void queryClient.invalidateQueries({ queryKey: apiKeys.tree(collectionId) });
    toast(t('Saved', 'บันทึกแล้ว'));
    return true;
  } catch (e) {
    toast(t(`Couldn’t save: ${errMsg(e)}`, `บันทึกไม่ได้: ${errMsg(e)}`), 'bad');
    return false;
  }
}

export async function curlFor(tab: Tab): Promise<string | null> {
  const s = useApi.getState();
  try {
    const r = await api.http.curl({
      collectionId: tab.collectionId,
      requestId: tab.requestId,
      environment: tab.collectionId !== null ? (s.envByCollection[tab.collectionId] ?? null) : null,
      request: tab.draft,
    });
    return r.curl;
  } catch (e) {
    toast(t(`Couldn’t build cURL: ${errMsg(e)}`, `สร้าง cURL ไม่ได้: ${errMsg(e)}`), 'bad');
    return null;
  }
}

export function download(name: string, data: unknown) {
  const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export { errMsg };
