import { useQuery } from '@tanstack/react-query';
import type { CollectionTree, TreeNode } from '@devhub/shared';
import { api } from '../../lib/api';

export const apiKeys = {
  collections: ['http', 'collections'] as const,
  tree: (id: number) => ['http', 'tree', id] as const,
  globals: ['http', 'globals'] as const,
  history: ['http', 'history'] as const,
};

export const useCollections = () =>
  useQuery({ queryKey: apiKeys.collections, queryFn: api.http.collections });
export const useTree = (id: number | null) =>
  useQuery({
    queryKey: apiKeys.tree(id ?? -1),
    queryFn: () => api.http.tree(id!),
    enabled: id !== null,
  });
export const useGlobals = () => useQuery({ queryKey: apiKeys.globals, queryFn: api.http.globals });
export const useHistory = () => useQuery({ queryKey: apiKeys.history, queryFn: api.http.history });

/** Variable names visible to a request: globals, collection, folders on the path, active environment. */
export function knownVars(
  tree: CollectionTree | undefined,
  env: string | null,
  globals: { key: string }[] | undefined,
): Set<string> {
  const s = new Set<string>();
  for (const v of globals ?? []) s.add(v.key);
  for (const v of tree?.settings.variables ?? []) s.add(v.key);
  for (const v of tree?.environments.find((e) => e.name === env)?.variables ?? [])
    if (v.enabled) s.add(v.key);
  return s;
}

/** Folder names from the root to the item, for the breadcrumb. */
export function pathNames(nodes: TreeNode[], id: string): string[] {
  for (const n of nodes) {
    if (n.id === id) return [n.name];
    if (n.kind === 'folder' && id.startsWith(`${n.id}/`))
      return [n.name, ...pathNames(n.children, id)];
  }
  return [];
}

export function allFolders(
  nodes: TreeNode[],
  depth = 0,
): { id: string; name: string; depth: number }[] {
  return nodes.flatMap((n) =>
    n.kind === 'folder'
      ? [{ id: n.id, name: n.name, depth }, ...allFolders(n.children, depth + 1)]
      : [],
  );
}
