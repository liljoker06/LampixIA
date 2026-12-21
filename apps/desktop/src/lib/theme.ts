import { getCurrentWindow } from "@tauri-apps/api/window";
import { create } from "zustand";

/** The colours of each theme are in src/index.css, those of the opening screen in public/splash.css. */
export const THEMES = ["night", "day", "genie", "desert"] as const;
export type Theme = (typeof THEMES)[number];

/** Themes with a light background: the window's title bar follows. */
const LIGHT: readonly Theme[] = ["day", "desert"];

/** Also read by public/theme.js, before the app loads. */
const STORAGE_KEY = "lampix.theme";
const DEFAULT: Theme = "night";

function saved(): Theme {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return THEMES.find((theme) => theme === value) ?? DEFAULT;
  } catch {
    return DEFAULT; // Storage unavailable.
  }
}

interface ThemeState {
  theme: Theme;
  setTheme(theme: Theme): void;
}

export const useTheme = create<ThemeState>()((set) => ({
  theme: saved(),

  setTheme(theme) {
    try {
      localStorage.setItem(STORAGE_KEY, theme);
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ theme });
    applyTheme();
  },
}));

/** Puts the chosen theme on the page and the window; called once at start, then on each change. */
export function applyTheme() {
  const { theme } = useTheme.getState();
  document.documentElement.dataset.theme = theme;
  // Outside Tauri, or refused by the system: the page itself is already right.
  try {
    getCurrentWindow()
      .setTheme(LIGHT.includes(theme) ? "light" : "dark")
      .catch(() => {});
  } catch {
    /* no window */
  }
}
