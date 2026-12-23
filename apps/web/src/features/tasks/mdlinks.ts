/**
 * The file a markdown link points to, or null when it is something else (`#anchor`, `mailto:`,
 * `javascript:`…). The core decides what opening it does (`claude/open.rs`).
 */
export function filePath(url: string): string | null {
  if (/^file:\/\//i.test(url) || /^[a-z]:[\\/]/i.test(url)) return url;
  const base = url.replace(/#L\d+(-L?\d+)?$/, '').replace(/:\d+([:-]\d+)?$/, '');
  return !base || /[:#?]/.test(base) || base.startsWith('//') ? null : url;
}

const FILE_NAME =
  /^[\w@.-]+\.(md|txt|json|jsonc|ya?ml|toml|lock|tsx?|jsx?|mjs|cjs|css|scss|html?|vue|svelte|py|rs|go|rb|php|java|kts?|gradle|swift|dart|cs|cpp|cc|c|h|sh|ps1|sql|xml|csv|xlsx|docx|pptx|pdf|png|jpe?g|gif|webp|svg|log|ini|cfg)(:\d+([:-]\d+)?)?$/i;

/**
 * Text in backticks that is surely a file: a name with a well-known extension (`TASK.md`), or a
 * path with a folder and any extension. No spaces.
 */
export function looksLikePath(s: string): boolean {
  if (FILE_NAME.test(s)) return true;
  return /^(~|\.{1,2}|[a-z]:)?[\\/]?([\w@.()[\]-]+[\\/])+[\w@.()[\]-]*\.[a-z][a-z0-9]{0,7}(:\d+([:-]\d+)?)?$/i.test(
    s,
  );
}

/** The page id (as in the tasks cache) in a link to Notion, or null. */
export function notionPageId(url: string): string | null {
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  if (!/(^|\.)notion\.(so|site|com)$/.test(u.hostname)) return null;
  // `?p=` is the page open on top of a database view.
  const last = u.pathname.split('/').pop() ?? '';
  const hex = [u.searchParams.get('p') ?? '', last]
    .map((s) => /([0-9a-f]{32})$/i.exec(s.replace(/-/g, ''))?.[1])
    .find(Boolean);
  return hex
    ? hex.toLowerCase().replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5')
    : null;
}
