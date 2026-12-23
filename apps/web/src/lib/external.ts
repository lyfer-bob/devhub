import type { MouseEvent } from 'react';

/**
 * Open a link in the system browser. In the desktop app an `<a target="_blank">` click is not
 * handed to the browser by WKWebView, but `window.open` is (the shell sends it to the system
 * browser), so links go through here. The href stays on the element for copy / middle-click.
 */
export function openExternal(e: MouseEvent, url: string) {
  e.preventDefault();
  window.open(url, '_blank', 'noopener,noreferrer');
}
