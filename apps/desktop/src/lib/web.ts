import { create } from "zustand";
import { backendLanguage, useI18n } from "../i18n";
import { api } from "./api";
import { errorText } from "./format";
import type { WebSettings } from "./types";

/** The 🌐 toggle of the message box, kept between sessions ("on" or "off"). */
const STORAGE_KEY = "lampix.web";

function savedEnabled(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) !== "off";
  } catch {
    return true; // Storage unavailable: on, the default.
  }
}

/**
 * The web as the model uses it: whether it may for the next messages (the 🌐 toggle,
 * remembered on this computer), and where its searches go (a backend setting).
 */
interface WebState {
  /** Whether the model may search the web and read pages for the messages sent. On by default. */
  enabled: boolean;
  /** `null` until read from the backend. */
  settings: WebSettings | null;
  loading: boolean;
  /** Why reading the settings failed (shown in Settings, never as a toast). */
  loadError: string | null;
  saving: boolean;

  setEnabled(enabled: boolean): void;
  load(): Promise<void>;
  /** Saves where searches go; throws the backend's reason, in the user's language, when refused. */
  save(settings: WebSettings): Promise<void>;
  /** Asks a SearXNG instance for results in JSON; throws the reason when it can't. */
  test(url: string): Promise<void>;
}

let seq = 0;

export const useWeb = create<WebState>()((set) => ({
  enabled: savedEnabled(),
  settings: null,
  loading: false,
  loadError: null,
  saving: false,

  setEnabled(enabled) {
    try {
      localStorage.setItem(STORAGE_KEY, enabled ? "on" : "off");
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ enabled });
  },

  async load() {
    const mine = ++seq;
    set({ loading: true });
    try {
      const settings = await api.webSettings();
      if (mine === seq) set({ settings, loadError: null });
    } catch (error) {
      if (mine === seq) set({ loadError: errorText(error) });
    } finally {
      if (mine === seq) set({ loading: false });
    }
  },

  async save(next) {
    const mine = ++seq;
    set({ saving: true });
    try {
      await api.webSetSettings(next);
      // Read back what the backend kept (it may tidy the address).
      const settings = await api.webSettings().catch(() => next);
      if (mine === seq) set({ settings, loadError: null });
    } finally {
      set({ saving: false });
    }
  },

  async test(url) {
    await api.webTestSearxng(url);
  },
}));

// The load error is written by the backend in the language of the moment: read again when the
// language changes.
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang || !useWeb.getState().loadError) return;
  void backendLanguage().then(() => useWeb.getState().load());
});
