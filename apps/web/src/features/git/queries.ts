import { useQuery } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';

export const useRepos = () => useQuery({ queryKey: qk.repos, queryFn: api.repos });

export const useRefs = (repoId: number) =>
  useQuery({
    queryKey: qk.git(repoId, 'refs'),
    queryFn: () => api.refs(repoId),
    staleTime: 60_000,
  });

export const useCommit = (repoId: number, sha: string | null) =>
  useQuery({
    queryKey: qk.git(repoId, 'commit', sha),
    queryFn: () => api.commit(repoId, sha!),
    enabled: !!sha,
    staleTime: Infinity, // a commit never changes
  });
