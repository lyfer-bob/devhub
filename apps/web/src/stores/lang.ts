import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { isLang, setLang, type Lang } from '@devhub/shared';
import { api } from '../lib/api';

/** Makes `l` the language every `t()` call returns, and tells the browser (fonts, screen readers). */
export const applyLang = (l: Lang) => {
  setLang(l);
  document.documentElement.lang = l;
};

/**
 * UI language. The core keeps the real value (its own messages, the Telegram bot and the tray
 * follow it); this copy in localStorage only makes the first screen right before the core answers.
 */
export const useLang = create<{
  lang: Lang;
  /** The user picked a language: switch now and save it in the core. */
  setLanguage: (l: Lang) => void;
  /** The core's saved value at start (wins over the local copy). */
  adopt: (l: unknown) => void;
}>()(
  persist(
    (set, get) => ({
      lang: 'en',
      setLanguage: (lang) => {
        applyLang(lang);
        set({ lang });
        void api.patchSettings({ language: lang }).catch(() => undefined);
      },
      adopt: (l) => {
        if (isLang(l) && l !== get().lang) {
          applyLang(l);
          set({ lang: l });
        }
      },
    }),
    {
      name: 'devhub.lang',
      onRehydrateStorage: () => (state) => {
        if (state) applyLang(state.lang);
      },
    },
  ),
);
