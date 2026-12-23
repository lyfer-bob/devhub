import { useQuery } from '@tanstack/react-query';
import { isConnected } from '@devhub/shared';
import { api } from '../lib/api';
import { qk } from '../lib/query';
import { useServerStatus } from '../stores/server';

export function useConnections() {
  const hasSession = useServerStatus((s) => s.status !== 'no-session');
  return useQuery({ queryKey: qk.connections, queryFn: api.connections, enabled: hasSession });
}

export function useConnectedCount(): number | null {
  const { data } = useConnections();
  return data ? data.filter(isConnected).length : null;
}
