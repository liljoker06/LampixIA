import { create } from "zustand";
import { api } from "./api";
import { errorText } from "./format";
import type { HfTokenStatus } from "./types";

/**
 * Settings that live in the backend. The Hugging Face token itself never
 * reaches this store: it goes straight from the input field to the keychain.
 */
interface SettingsState {
  hf: HfTokenStatus | null;
  hfLoading: boolean;
  /** Why reading the status failed (shown in Paramètres, never as a toast). */
  hfError: string | null;
  hfSaving: boolean;

  loadHf(): Promise<void>;
  /** Checks the token with Hugging Face and stores it; throws the French reason when refused. */
  saveHf(token: string): Promise<HfTokenStatus>;
  clearHf(): Promise<void>;
}

let hfSeq = 0;

export const useSettings = create<SettingsState>()((set) => ({
  hf: null,
  hfLoading: false,
  hfError: null,
  hfSaving: false,

  async loadHf() {
    const seq = ++hfSeq;
    set({ hfLoading: true });
    try {
      const hf = await api.hfTokenStatus();
      if (seq === hfSeq) set({ hf, hfError: null });
    } catch (error) {
      if (seq === hfSeq) set({ hfError: errorText(error) });
    } finally {
      if (seq === hfSeq) set({ hfLoading: false });
    }
  },

  async saveHf(token) {
    const seq = ++hfSeq;
    set({ hfSaving: true });
    try {
      const hf = await api.hfTokenSet(token);
      if (seq === hfSeq) set({ hf, hfError: null });
      return hf;
    } finally {
      set({ hfSaving: false });
    }
  },

  async clearHf() {
    const seq = ++hfSeq;
    set({ hfSaving: true });
    try {
      await api.hfTokenClear();
      if (seq === hfSeq) set({ hf: { set: false, user: null, error: null }, hfError: null });
    } finally {
      set({ hfSaving: false });
    }
  },
}));
