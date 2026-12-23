import { LANGS, LANG_NAMES, t } from '@devhub/shared';
import { useLang } from '../stores/lang';

/** EN | ไทย toggle in the top bar. */
export function LangSwitch() {
  const lang = useLang((s) => s.lang);
  const setLanguage = useLang((s) => s.setLanguage);
  return (
    <div
      className="lang-switch"
      role="group"
      aria-label={t('Language', 'ภาษา')}
      data-testid="lang-switch"
    >
      {LANGS.map((l) => (
        <button
          key={l}
          type="button"
          lang={l}
          aria-pressed={lang === l}
          className={lang === l ? 'on' : undefined}
          onClick={() => setLanguage(l)}
        >
          {l === 'en' ? 'EN' : LANG_NAMES.th}
        </button>
      ))}
    </div>
  );
}
