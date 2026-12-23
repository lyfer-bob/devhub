import { useQuery } from '@tanstack/react-query';
import { api } from '../lib/api';
import { useServerStatus } from '../stores/server';

/** Version of the running app, from the core: the number of the release it was built from. */
export function useAppVersion(): string | undefined {
  const hasSession = useServerStatus((s) => s.status !== 'no-session');
  return useQuery({
    queryKey: ['version'],
    queryFn: async () => (await api.health()).version,
    enabled: hasSession,
    staleTime: Infinity, // it cannot change while the app runs
  }).data;
}
