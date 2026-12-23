import { create } from 'zustand';

export const useUi = create<{
  paletteOpen: boolean;
  wizardOpen: boolean;
  shortcutsOpen: boolean;
  setPalette: (open: boolean) => void;
  setWizard: (open: boolean) => void;
  setShortcuts: (open: boolean) => void;
}>((set) => ({
  paletteOpen: false,
  wizardOpen: false,
  shortcutsOpen: false,
  setPalette: (paletteOpen) => set({ paletteOpen }),
  setWizard: (wizardOpen) => set({ wizardOpen }),
  setShortcuts: (shortcutsOpen) => set({ shortcutsOpen }),
}));
