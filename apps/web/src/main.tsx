import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClientProvider } from '@tanstack/react-query';
import { RouterProvider } from '@tanstack/react-router';
import './index.css';
import { router } from './router';
import { queryClient } from './lib/query';
import { bootstrapSession, setSessionToken } from './lib/session';
import { connectEvents } from './lib/ws';
import { httpDev } from './lib/transport';
import { useServerStatus } from './stores/server';
import { applyTheme, useTheme } from './stores/theme';
import { applyLang, useLang } from './stores/lang';
import { usePerson } from './stores/person';
import { api } from './lib/api';

applyTheme(useTheme.getState().theme);
applyLang(useLang.getState().lang);

// Desktop app: IPC needs no token. Dev/test builds in a browser: the token comes in the URL fragment.
const http = (import.meta.env.DEV || import.meta.env.MODE === 'perf') && httpDev();
const token = http ? bootstrapSession() : null;
setSessionToken(token);
if (!http || token) connectEvents();
else useServerStatus.getState().set('no-session');
// The core's saved language and person filter win (e.g. a fresh browser profile in dev).
if (!http || token)
  void api
    .settings()
    .then((s) => {
      useLang.getState().adopt(s.language);
      usePerson.getState().adopt(s.personFilter);
    })
    .catch(() => undefined);

/** Switching language redraws every page (text comes from `t()` at render time). Data stays in
 * the query cache, so nothing is fetched again. */
function Root() {
  const lang = useLang((s) => s.lang);
  return <RouterProvider key={lang} router={router} />;
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <Root />
    </QueryClientProvider>
  </StrictMode>,
);
