/**
 * Writes to the same resource leave in order: the next starts only when the previous one is
 * answered. The core handles requests in parallel, so two quick saves of a whole value (a
 * filter, settings) could otherwise land out of order and the older one would win.
 */
const chains = new Map<string, Promise<unknown>>();

export function ordered<T>(key: string, run: () => Promise<T>): Promise<T> {
  const prev = chains.get(key) ?? Promise.resolve();
  const next = prev.then(run, run);
  chains.set(key, next);
  const clear = () => {
    if (chains.get(key) === next) chains.delete(key);
  };
  next.then(clear, clear);
  return next;
}
