import { Outlet } from '@tanstack/react-router';
import { Sidebar } from './Sidebar';
import { Topbar } from './Topbar';
import { CommandPalette } from './CommandPalette';
import { ShortcutsDialog } from './ShortcutsDialog';
import { Toaster } from './Toaster';
import { ConfirmHost } from './ConfirmHost';
import { useHotkeys } from './useHotkeys';
import { SetupWizard } from '../features/connections/SetupWizard';
import { useServerStatus } from '../stores/server';
import { t } from '@devhub/shared';
import { useMeetingReminders } from '../features/calendar/queries';

export function AppShell() {
  useHotkeys();
  useMeetingReminders();
  const status = useServerStatus((s) => s.status);

  return (
    <div className="app">
      <Sidebar />
      <main className="main">
        <Topbar />
        {/* Dev/test server only: the desktop app talks to its core directly. */}
        {status === 'no-session' && (
          <div className="banner" role="alert" data-testid="no-session">
            {t(
              'No session token · open DevHub with the link the server printed (ends in #token=…)',
              'ไม่มี session token · เปิด DevHub ผ่านลิงก์ที่ server พิมพ์ออกมา (ลงท้ายด้วย #token=…)',
            )}
          </div>
        )}
        {status === 'offline' && (
          <div className="banner" role="alert">
            {t('Cannot reach the local server · check that ', 'ต่อ local server ไม่ได้ · ตรวจว่า ')}
            <span className="mono">pnpm dev</span>
            {t(' is still running. Retrying…', ' ยังรันอยู่ กำลังลองใหม่…')}
          </div>
        )}
        <div className="content">
          <Outlet />
        </div>
      </main>
      <CommandPalette />
      <SetupWizard />
      <ShortcutsDialog />
      <Toaster />
      <ConfirmHost />
    </div>
  );
}
