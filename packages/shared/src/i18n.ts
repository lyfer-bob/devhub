// UI language. English is the default; Thai is the other supported language.
//
// Strings are written as pairs next to the code that uses them: `t('Save', 'บันทึก')`. With two
// languages this keeps both side by side (easy to review, nothing to look up, no missing keys).
// Text with values: template literals in both, e.g. t(`${n} files`, `${n} ไฟล์`).
// Plurals: pick in code (n === 1 ? t('1 file', '1 ไฟล์') : t(`${n} files`, `${n} ไฟล์`)).

export const LANGS = ['en', 'th'] as const;
export type Lang = (typeof LANGS)[number];
export const LANG_NAMES: Record<Lang, string> = { en: 'English', th: 'ไทย' };

let current: Lang = 'en';
const listeners = new Set<(l: Lang) => void>();

export const isLang = (v: unknown): v is Lang => v === 'en' || v === 'th';
export const getLang = (): Lang => current;

export function setLang(l: Lang): void {
  if (l === current) return;
  current = l;
  for (const f of listeners) f(l);
}

export function onLangChange(f: (l: Lang) => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

/** The text in the current language. */
export const t = (en: string, th: string): string => (current === 'th' ? th : en);

/** BCP 47 locale for Intl formatters (Gregorian calendar in Thai too, as the app always used). */
export const locale = (): string => (current === 'th' ? 'th-TH-u-ca-gregory' : 'en-GB');

const cache = new Map<string, Intl.DateTimeFormat>();
/** A cached Intl.DateTimeFormat for the current language (creating one costs ~50 µs). */
export function dateFormat(opts: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${current}|${JSON.stringify(opts)}`;
  let f = cache.get(key);
  if (!f) {
    f = new Intl.DateTimeFormat(locale(), opts);
    cache.set(key, f);
  }
  return f;
}

/** English count: `count(1, 'day')` is "1 day", `count(2, 'day')` is "2 days". */
export const count = (n: number, noun: string) =>
  `${n.toLocaleString('en-US')} ${noun}${n === 1 ? '' : 's'}`;
