import { create } from "zustand";
import type { Effort, Mode } from "./types";

/** The modes, in the order of the menu (and of Shift+Tab). */
export const MODES = ["manual", "acceptEdits", "plan", "auto", "fullAccess"] as const satisfies readonly Mode[];
/** How hard a reasoning model thinks first, from the quickest answer to the longest thought. */
export const EFFORTS = ["off", "low", "medium", "high"] as const satisfies readonly Effort[];

const MODE_KEY = "djinio.mode";
const EFFORT_KEY = "djinio.effort";
const AGENTS_KEY = "djinio.agents";
/** Set once the user has read what Full access means. */
const FULL_ACCESS_KEY = "djinio.fullAccess";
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

const confirmed = () => saved(FULL_ACCESS_KEY, ["yes"]) !== undefined;

/**
 * What the model may do in the project, how hard it thinks first and whether it may start
 * sub-agents, for the next messages (remembered on this computer). The mode also counts at once
 * for the answer in progress in the open thread (see the store).
 */
interface ModeState {
  mode: Mode;
  effort: Effort;
  /** Whether the model may split a task between sub-agents. */
  agents: boolean;
  /** The mode of the answers in progress, by thread: another one may have been chosen since, elsewhere. */
  running: Record<string, Mode>;
  /** How many times a mode was chosen: choosing the same one again counts too. */
  choices: number;
  /** Full access was chosen for the first time: the user reads what it means first. */
  confirming: boolean;
  setMode(mode: Mode): void;
  /** The user's answer to that: yes, or not after all. */
  confirmFullAccess(yes: boolean): void;
  setEffort(effort: Effort): void;
  setAgents(agents: boolean): void;
  /** Shift+Tab: the mode after `mode` in the menu, then back to the first. Full access only once it was confirmed. */
  nextMode(mode: Mode): void;
  /** An answer starts in this thread, or goes on, in this mode; `null` once it is over. */
  setRunning(threadId: string, mode: Mode | null): void;
}

export const useMode = create<ModeState>()((set, get) => ({
  // Asking before each change is the default: the others are the user's choice.
  mode: saved(MODE_KEY, MODES) ?? "manual",
  effort: saved(EFFORT_KEY, EFFORTS) ?? (saved(OLD_THINKING_KEY, ["on"]) ? "medium" : "off"),
  agents: saved(AGENTS_KEY, ["off"]) === undefined, // on, the default

  running: {},
  choices: 0,
  confirming: false,

  setMode(mode) {
    if (mode === "fullAccess" && !confirmed()) {
      set({ confirming: true });
      return;
    }
    save(MODE_KEY, mode);
    set((s) => ({ mode, confirming: false, choices: s.choices + 1 }));
  },

  confirmFullAccess(yes) {
    if (yes) {
      save(FULL_ACCESS_KEY, "yes");
      save(MODE_KEY, "fullAccess");
      set((s) => ({ mode: "fullAccess", choices: s.choices + 1 }));
    }
    set({ confirming: false });
  },

  setEffort(effort) {
    save(EFFORT_KEY, effort);
    set({ effort });
  },

  setAgents(agents) {
    save(AGENTS_KEY, agents ? "on" : "off");
    set({ agents });
  },

  nextMode(mode) {
    const modes: Mode[] = MODES.filter((value) => value !== "fullAccess" || confirmed());
    get().setMode(modes[(modes.indexOf(mode) + 1) % modes.length]);
  },

  setRunning(threadId, mode) {
    if (get().running[threadId] === (mode ?? undefined)) return;
    set((s) => {
      const { [threadId]: _, ...running } = s.running;
      if (mode) running[threadId] = mode;
      return { running };
    });
  },
}));
