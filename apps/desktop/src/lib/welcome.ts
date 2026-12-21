import { create } from "zustand";

/** Set once the first-launch choices are made ("done"). */
const STORAGE_KEY = "djinio.welcome";

function saved(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) === "done";
  } catch {
    return false; // Storage unavailable: ask, nothing goes online meanwhile.
  }
}

interface WelcomeState {
  /** The first-launch screen was answered: what may go online is the user's choice. */
  done: boolean;
  finish(): void;
}

/**
 * The first-launch screen: until it is answered nothing reaches the network on its own
 * (no update check), and the user chooses where the models go.
 */
export const useWelcome = create<WelcomeState>()((set) => ({
  done: saved(),
  finish() {
    try {
      localStorage.setItem(STORAGE_KEY, "done");
    } catch {
      // Not saved: the screen comes back next time, which is harmless.
    }
    set({ done: true });
  },
}));
