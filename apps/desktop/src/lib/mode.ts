import { create } from "zustand";
import type { Effort, Mode } from "./types";

/** The modes, in the order of the menu (and of Shift+Tab). */
export const MODES = ["manual", "acceptEdits", "plan", "auto"] as const satisfies readonly Mode[];
/** How hard a reasoning model thinks first, from the quickest answer to the longest thought. */
export const EFFORTS = ["off", "low", "medium", "high"] as const satisfies readonly Effort[];

const MODE_KEY = "djinio.mode";
const EFFORT_KEY = "djinio.effort";
/** Up to 0.1.4, effort was a Think toggle, "on" or "off". */
const OLD_THINKING_KEY = "djinio.thinking";

function saved<T extends string>(key: string, choices: readonly T[]): T | undefined {
  try {
    return choices.find((choice) => choice === localStorage.getItem(key));
  } catch {
    return undefined; // Storage unavailable: the default.
  }
}

function save(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Not saved: the choice still holds until the app closes.
  }
}

/**
 * What the model may do to the project's files, and how hard it thinks first, for the next
 * messages (remembered on this computer). An answer in progress keeps the mode it started with.
 */
interface ModeState {
  mode: Mode;
  effort: Effort;
  setMode(mode: Mode): void;
  setEffort(effort: Effort): void;
  /** Shift+Tab: the next mode of the menu, then back to the first. */
  nextMode(): void;
}

export const useMode = create<ModeState>()((set, get) => ({
  // Asking before each change is the default: the others are the user's choice.
  mode: saved(MODE_KEY, MODES) ?? "manual",
  effort: saved(EFFORT_KEY, EFFORTS) ?? (saved(OLD_THINKING_KEY, ["on"]) ? "medium" : "off"),

  setMode(mode) {
    save(MODE_KEY, mode);
    set({ mode });
  },

  setEffort(effort) {
    save(EFFORT_KEY, effort);
    set({ effort });
  },

  nextMode() {
    get().setMode(MODES[(MODES.indexOf(get().mode) + 1) % MODES.length]);
  },
}));
