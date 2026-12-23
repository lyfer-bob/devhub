import {
  createRootRoute,
  createRoute,
  createRouter,
  lazyRouteComponent,
} from '@tanstack/react-router';
import { PAGES, type PageId } from '@devhub/shared';
import { AppShell } from './shell/AppShell';

// Each page is its own chunk so the initial bundle stays small (budget: < 300 KB gzip). Pointing at
// a link in the sidebar already loads its page (`defaultPreload: 'intent'`).
const Connections = lazyRouteComponent(() => import('./features/connections/ConnectionsPage'));
const Git = lazyRouteComponent(() => import('./features/git/GitPage'));
const Api = lazyRouteComponent(() => import('./features/api/ApiPage'));
const Claude = lazyRouteComponent(() => import('./features/claude/ClaudePage'));
const Tasks = lazyRouteComponent(() => import('./features/tasks/TasksPage'));
const Calendar = lazyRouteComponent(() => import('./features/calendar/CalendarPage'));
const Home = lazyRouteComponent(() => import('./features/home/HomePage'));
const Timesheet = lazyRouteComponent(() => import('./features/timesheet/TimesheetPage'));
const Dashboard = lazyRouteComponent(() => import('./features/dashboard/DashboardPage'));
const Telegram = lazyRouteComponent(() => import('./features/telegram/TelegramPage'));

const PAGE_COMPONENT: Record<PageId, ReturnType<typeof lazyRouteComponent>> = {
  api: Api,
  claude: Claude,
  tasks: Tasks,
  calendar: Calendar,
  timesheet: Timesheet,
  dashboard: Dashboard,
  telegram: Telegram,
  home: Home,
  git: Git,
  connections: Connections,
};

const rootRoute = createRootRoute({ component: AppShell });

const pageRoutes = PAGES.map((p) => {
  return createRoute({
    getParentRoute: () => rootRoute,
    path: p.path,
    component: PAGE_COMPONENT[p.id],
  });
});

export const router = createRouter({
  routeTree: rootRoute.addChildren(pageRoutes),
  defaultPreload: 'intent',
});

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router;
  }
}
