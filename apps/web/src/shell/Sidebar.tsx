import { Link } from '@tanstack/react-router';
import { Icon, Kbd } from '@devhub/ui';
import { CONNECTION_IDS, PAGES, pageGroupLabel, t } from '@devhub/shared';
import { PAGE_ICON } from '../pages/meta';
import { useCurrentPage } from './useCurrentPage';
import { useAppVersion } from './useAppVersion';
import { useConnectedCount, useConnections } from './useConnections';
import { useUi } from '../stores/ui';
import { useTheme } from '../stores/theme';

const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
export const MOD_KEY = isMac ? '⌘' : 'Ctrl+';

export function Sidebar() {
  const current = useCurrentPage();
  const count = useConnectedCount();
  const setPalette = useUi((s) => s.setPalette);
  const { data: conns } = useConnections();
  const tg = conns?.find((c) => c.id === 'telegram');
  const { theme, setTheme } = useTheme();

  const version = useAppVersion();

  let group = '';
  return (
    <aside className="sidebar">
      <div className="brand">
        <div className="logo">D</div>
        <div>
          <b>DevHub</b>
          <small
            className="num"
            data-testid="app-version"
            title={version ? t(`DevHub version ${version}`, `DevHub เวอร์ชัน ${version}`) : undefined}
          >
            {version ? `v${version} · local` : 'local'}
          </small>
        </div>
      </div>
      <button
        className="search-btn"
        onClick={() => setPalette(true)}
        aria-label={t('Open command palette', 'เปิด command palette')}
      >
        <Icon name="search" size={14} />
        {t('Search or run…', 'ค้นหา หรือสั่งงาน')}
        <Kbd>{MOD_KEY}K</Kbd>
      </button>
      <nav className="nav" aria-label={t('Main', 'หน้าหลัก')}>
        {PAGES.map((p) => {
          const label =
            p.group !== group
              ? ((group = p.group), (<div className="nav-label">{pageGroupLabel(p.group)}</div>))
              : null;
          return (
            <div key={p.id}>
              {label}
              <Link
                to={p.path}
                className={p.id === current.id ? 'active' : undefined}
                data-testid={`nav-${p.id}`}
              >
                <Icon name={PAGE_ICON[p.id]} />
                {p.name}
                {p.id === 'connections' && count !== null && (
                  <span className={`badge num${count < CONNECTION_IDS.length ? ' warn' : ''}`}>
                    {count}/{CONNECTION_IDS.length}
                  </span>
                )}
              </Link>
            </div>
          );
        })}
      </nav>
      <div className="sidebar-foot">
        <div className="bot-status">
          {tg?.state === 'on' ? (
            <>
              <span className="dot" />
              {t('Telegram bot connected', 'Telegram bot เชื่อมต่ออยู่')}
            </>
          ) : (
            <>
              <span className="dot off" />
              {t('Telegram bot not connected', 'Telegram bot ยังไม่เชื่อมต่อ')}
            </>
          )}
        </div>
        <div className="theme-toggle" role="radiogroup" aria-label={t('Theme', 'ธีม')}>
          {(['dark', 'light', 'system'] as const).map((th) => (
            <button
              key={th}
              role="radio"
              aria-checked={theme === th}
              className={theme === th ? 'on' : undefined}
              onClick={() => setTheme(th)}
            >
              {th === 'dark'
                ? t('Dark', 'มืด')
                : th === 'light'
                  ? t('Light', 'สว่าง')
                  : t('System', 'ตามระบบ')}
            </button>
          ))}
        </div>
      </div>
    </aside>
  );
}
