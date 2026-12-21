import { create } from "zustand";

/** The Files toggle of the message box, kept between sessions ("on" or "off"). */
const STORAGE_KEY = "lampix.files";

function savedEnabled(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) !== "off";
  } catch {
    return true; // Storage unavailable: on, the default.
  }
}

/**
 * Whether the model may read the project's files and propose changes for the next messages
 * (remembered on this computer). Only threads with a project offer it: the backend turns it
 * off for the others anyway.
 */
interface FilesState {
  enabled: boolean;
  setEnabled(enabled: boolean): void;
}

export const useFiles = create<FilesState>()((set) => ({
  enabled: savedEnabled(),

  setEnabled(enabled) {
    try {
      localStorage.setItem(STORAGE_KEY, enabled ? "on" : "off");
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ enabled });
  },
}));
