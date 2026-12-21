import { create } from "zustand";
import type { ContextUsage } from "./types";

/** "Compact automatically", kept between sessions ("on" or "off"). */
const STORAGE_KEY = "lampix.autoCompact";

function savedAuto(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) !== "off";
  } catch {
    return true; // Storage unavailable: on, the default.
  }
}

/** Whether the app summarises the beginning of a conversation when it fills the model's context. */
interface CompactState {
  auto: boolean;
  setAuto(auto: boolean): void;
}

export const useCompact = create<CompactState>()((set) => ({
  auto: savedAuto(),

  setAuto(auto) {
    try {
      localStorage.setItem(STORAGE_KEY, auto ? "on" : "off");
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ auto });
  },
}));

/** `/compact`, with what to keep above all after it; `null` for an ordinary message. */
export function compactCommand(text: string): { focus: string | null } | null {
  const match = /^\/compact(?:\s+([\s\S]+))?$/i.exec(text.trim());
  return match ? { focus: match[1]?.trim() || null } : null;
}

/** How full the context is, from 0 to 1; `null` while its size is unknown. */
export function filled(usage: ContextUsage): number | null {
  return usage.window ? Math.min(1, usage.used / usage.window) : null;
}
