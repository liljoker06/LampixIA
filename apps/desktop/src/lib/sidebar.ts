import { create } from "zustand";
import { useApp } from "./store";
import type { ThreadSummary } from "./types";

/** Whether the sidebar shows, kept between sessions ("on" or "off"). */
const STORAGE_KEY = "djinio.sidebar";

/** Days without activity after which a thread is settled. */
export const SETTLED_DAYS = 3;

/**
 * A settled thread has had no activity for 3 days (no message, no change to its worktree): it
 * leaves the list for the "Settled" group, and comes back with its next message.
 */
export const isSettled = (thread: ThreadSummary, now: number) =>
  thread.status !== "working" && now - thread.updatedAt >= SETTLED_DAYS * 24 * 60 * 60 * 1000;

const MAC = /mac/i.test(navigator.userAgent);
export const SIDEBAR_SHORTCUT = MAC ? "⌘B" : "Ctrl+B";

/** Only ⌘B on macOS: Ctrl+B moves the cursor back there, in every text field. */
export const isSidebarShortcut = (e: KeyboardEvent) =>
  (MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) &&
  !e.altKey &&
  !e.shiftKey &&
  !e.repeat &&
  e.key.toLowerCase() === "b";

function savedOpen(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) !== "off";
  } catch {
    return true; // Storage unavailable: shown, the default.
  }
}

interface SidebarState {
  open: boolean;
  /** The project whose threads are listed; `null`: those without a project; `undefined`: all. */
  project: string | null | undefined;
  /** Threads whose answer ended while another one was open, until they are opened. */
  fresh: string[];
  toggle(): void;
  setProject(project: string | null | undefined): void;
}

export const useSidebar = create<SidebarState>()((set, get) => ({
  open: savedOpen(),
  project: undefined,
  fresh: [],

  toggle() {
    const open = !get().open;
    try {
      localStorage.setItem(STORAGE_KEY, open ? "on" : "off");
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ open });
  },

  setProject(project) {
    set({ project });
  },
}));

useApp.subscribe((app, before) => {
  const { fresh } = useSidebar.getState();
  const opened = app.view === "threads" ? app.selectedId : null;
  let next = fresh;
  if (app.threads !== before.threads) {
    const answering = new Set(before.threads.filter((t) => t.status === "working").map((t) => t.id));
    // A sub-agent that ends is news for its parent, not for the user.
    const ended = app.threads.filter(
      (t) => !t.parent && t.status === "done" && answering.has(t.id) && !next.includes(t.id),
    );
    if (ended.length > 0) next = [...next, ...ended.map((t) => t.id)];
  }
  if (opened && next.includes(opened)) next = next.filter((id) => id !== opened);
  if (next !== fresh) useSidebar.setState({ fresh: next });
});
