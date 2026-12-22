import { create } from "zustand";
import { useApp } from "./store";

/** Whether the sidebar shows, kept between sessions ("on" or "off"). */
const STORAGE_KEY = "djinio.sidebar";

/** The folders closed by the user: their projects' ids. */
const CLOSED_KEY = "djinio.folders";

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

function savedClosed(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(CLOSED_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id) => typeof id === "string") : [];
  } catch {
    return []; // Unreadable: every folder is open, the default.
  }
}

interface SidebarState {
  open: boolean;
  /** The projects whose folder is closed, kept between sessions. */
  closed: string[];
  /** Threads whose answer ended while another one was open, until they are opened. */
  fresh: string[];
  toggle(): void;
  toggleFolder(projectId: string): void;
}

export const useSidebar = create<SidebarState>()((set, get) => ({
  open: savedOpen(),
  closed: savedClosed(),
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

  toggleFolder(projectId) {
    const { closed } = get();
    const projects = useApp.getState().projects.map((project) => project.id);
    const next = closed.includes(projectId)
      ? closed.filter((id) => id !== projectId)
      : [...closed.filter((id) => projects.includes(id)), projectId];
    try {
      localStorage.setItem(CLOSED_KEY, JSON.stringify(next));
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ closed: next });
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
