import { create } from 'zustand';
import { persist } from 'zustand/middleware';

/** "system" follows the OS (macOS appearance) and switches live. */
export type Theme = 'dark' | 'light' | 'system';

const media = () =>
  typeof window !== 'undefined' && window.matchMedia
    ? window.matchMedia('(prefers-color-scheme: light)')
    : null;

export const resolveTheme = (t: Theme): 'dark' | 'light' =>
  t === 'system' ? (media()?.matches ? 'light' : 'dark') : t;

let current: Theme = 'dark';
export const applyTheme = (t: Theme) => {
  current = t;
  document.documentElement.dataset.theme = resolveTheme(t);
};
// Follow OS changes while on "system".
media()?.addEventListener?.('change', () => {
  if (current === 'system') applyTheme('system');
});

/** Only the theme name is persisted (no secrets in localStorage, rule 1). */
export const useTheme = create<{
  theme: Theme;
  setTheme: (t: Theme) => void;
  toggle: () => void;
}>()(
  persist(
    (set, get) => ({
      theme: 'dark',
      setTheme: (theme) => {
        applyTheme(theme);
        set({ theme });
      },
      // Cmd+K toggle: flip what is on screen now.
      toggle: () => get().setTheme(resolveTheme(get().theme) === 'dark' ? 'light' : 'dark'),
    }),
    {
      name: 'devhub.theme',
      onRehydrateStorage: () => (state) => {
        if (state) applyTheme(state.theme);
      },
    },
  ),
);
