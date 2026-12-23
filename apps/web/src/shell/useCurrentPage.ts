import { useRouterState } from '@tanstack/react-router';
import { PAGES, type PageMeta } from '@devhub/shared';

export function pageForPath(pathname: string): PageMeta {
  const clean = pathname.replace(/\/+$/, '') || '/';
  return PAGES.find((p) => p.path === clean) ?? PAGES[0]!;
}

export function useCurrentPage(): PageMeta {
  const pathname = useRouterState({ select: (s) => s.location.pathname });
  return pageForPath(pathname);
}
