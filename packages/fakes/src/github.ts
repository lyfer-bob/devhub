import type { FetchLike } from './types';

// Fake GitHub for tests and E2E (DEVHUB_GITHUB_FAKE=1): a logged-in gh and two PRs on any repo.
export const FAKE_GH_TOKEN = 'gho_fakeFAKEfake0123456789abcdef';
export const FAKE_GH_LOGIN = 'octo-dev';

export function createFakeGitHub() {
  const calls: string[] = [];
  const fetch: FetchLike = async (url, init) => {
    const path = new URL(url).pathname;
    calls.push(`${init?.method ?? 'GET'} ${path}`);
    const auth = new Headers(init?.headers).get('authorization');
    if (auth !== `Bearer ${FAKE_GH_TOKEN}`) return new Response('{}', { status: 401 });
    if (path === '/user') return Response.json({ login: FAKE_GH_LOGIN });
    if (path === '/graphql') {
      const { variables } = JSON.parse(String(init?.body)) as {
        variables: { owner: string; name: string };
      };
      const u = (n: number) => `https://github.com/${variables.owner}/${variables.name}/pull/${n}`;
      return Response.json({
        data: {
          repository: {
            pullRequests: {
              nodes: [
                {
                  number: 12,
                  title: 'Login page',
                  url: u(12),
                  state: 'OPEN',
                  isDraft: false,
                  headRefName: 'feature/login',
                  reviewDecision: 'REVIEW_REQUIRED',
                  updatedAt: '2026-12-09T10:00:00Z',
                  commits: { nodes: [{ commit: { statusCheckRollup: { state: 'FAILURE' } } }] },
                },
                {
                  number: 9,
                  title: 'Fix typo',
                  url: u(9),
                  state: 'MERGED',
                  isDraft: false,
                  headRefName: 'fix/typo',
                  reviewDecision: 'APPROVED',
                  updatedAt: '2026-12-08T10:00:00Z',
                  commits: { nodes: [{ commit: { statusCheckRollup: { state: 'SUCCESS' } } }] },
                },
              ],
            },
          },
        },
      });
    }
    return new Response('{}', { status: 404 });
  };
  return { fetch, calls, token: async () => FAKE_GH_TOKEN };
}
