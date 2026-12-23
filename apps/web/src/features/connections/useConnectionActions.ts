import { useMutation } from '@tanstack/react-query';
import { t, type ClaudeMode, type ConnectionId, type ConnectionStatus } from '@devhub/shared';
import { ApiFailure, api } from '../../lib/api';
import { queryClient, qk } from '../../lib/query';
import { toast } from '../../stores/toast';
import { connMeta } from './meta';

const store = (list: ConnectionStatus[]) => queryClient.setQueryData(qk.connections, list);
const fail = (err: unknown) =>
  toast(
    err instanceof ApiFailure && err.message !== err.code
      ? err.message
      : t('Action failed', 'ทำรายการไม่สำเร็จ'),
    'bad',
  );

export function useConnectionActions() {
  const saveToken = useMutation({
    mutationFn: ({ id, token }: { id: ConnectionId; token: string }) => api.saveToken(id, token),
    onSuccess: (list, { id }) => {
      store(list);
      toast(
        t(
          `${connMeta()[id].name} token saved to the keychain`,
          `บันทึก token ของ ${connMeta()[id].name} ลง Keychain แล้ว`,
        ),
      );
    },
    onError: fail,
  });
  const disconnect = useMutation({
    mutationFn: (id: ConnectionId) => api.disconnect(id),
    onSuccess: (list, id) => {
      store(list);
      toast(
        t(
          `Disconnected ${connMeta()[id].name} and removed its token from the keychain`,
          `ยกเลิกการเชื่อมต่อ ${connMeta()[id].name} และลบ token ออกจาก Keychain แล้ว`,
        ),
      );
    },
    onError: fail,
  });
  const setClaudeMode = useMutation({
    mutationFn: (mode: ClaudeMode) => api.setClaudeMode(mode),
    onSuccess: store,
    onError: fail,
  });
  const test = useMutation({
    mutationFn: (id: ConnectionId) => api.testConnection(id),
    onSuccess: ({ detail, ms }, id) => {
      const { name } = connMeta()[id];
      toast(
        t(
          `${name}: connection OK · ${detail} · replied in ${ms} ms`,
          `${name}: เชื่อมต่อได้ · ${detail} · ตอบใน ${ms} ms`,
        ),
      );
    },
    onError: (err, id) => {
      const why = err instanceof ApiFailure ? err.message : t('no answer', 'ไม่มีคำตอบ');
      toast(
        t(
          `${connMeta()[id].name}: test failed · ${why}`,
          `${connMeta()[id].name}: ทดสอบไม่ผ่าน · ${why}`,
        ),
        'bad',
        6000,
      );
    },
    onSettled: () => void queryClient.invalidateQueries({ queryKey: qk.connections }),
  });
  return { test, saveToken, disconnect, setClaudeMode };
}
