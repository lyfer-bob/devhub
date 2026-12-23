import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { PersonChoice, PersonFilter, PersonScope } from '@devhub/shared';
import { api } from '../lib/api';

/** The choice a page follows: its own, else the one for every page (undefined: never chosen). */
export const choiceOf = (f: PersonFilter, scope: PersonScope): PersonChoice | undefined =>
  scope in f.pages ? f.pages[scope] : f.all;

/** `?person=` of the dashboard routes: a Notion user id, "everyone", or "" when never chosen. */
export const personParam = (c: PersonChoice | undefined): string =>
  c === undefined ? '' : (c?.id ?? 'everyone');

/**
 * Whose tasks and points the pages show. Like the language, the core keeps the real value; the
 * copy in localStorage only makes the first screen right before the core answers.
 */
export const usePerson = create<{
  filter: PersonFilter;
  /** One person for every page (pages with their own choice follow again). */
  pickAll: (c: PersonChoice) => void;
  /** Another person on one page only. */
  pickPage: (scope: PersonScope, c: PersonChoice) => void;
  /** The page follows the choice for every page again. */
  follow: (scope: PersonScope) => void;
  /** "This is me": the core then knows whose commits and hours are on this computer. */
  setMe: (id: string) => Promise<void>;
  /** The core's saved value at start. */
  adopt: (f: PersonFilter) => void;
}>()(
  persist(
    (set, get) => {
      let touched = false;
      const save = (filter: PersonFilter) => {
        touched = true;
        set({ filter });
        // Saves of one setting leave in order (see `request`).
        return api.patchSettings({ personFilter: filter }).then(
          () => undefined,
          () => undefined,
        );
      };
      return {
        filter: { pages: {} },
        pickAll: (all) => void save({ ...get().filter, all, pages: {} }),
        setMe: (me) => save({ ...get().filter, me }),
        pickPage: (scope, c) => {
          const { filter } = get();
          void save({ ...filter, pages: { ...filter.pages, [scope]: c } });
        },
        follow: (scope) => {
          const { [scope]: _, ...pages } = get().filter.pages;
          void save({ ...get().filter, pages });
        },
        adopt: (filter) => {
          // A click made before the core answered is newer.
          if (!touched && JSON.stringify(filter) !== JSON.stringify(get().filter)) set({ filter });
        },
      };
    },
    { name: 'devhub.person', partialize: (s) => ({ filter: s.filter }) },
  ),
);

export const usePersonOn = (scope: PersonScope) => usePerson((s) => choiceOf(s.filter, scope));
