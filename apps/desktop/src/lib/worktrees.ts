import { ask } from "@tauri-apps/plugin-dialog";
import { create } from "zustand";
import { backendLanguage, i18n, useI18n } from "../i18n";
import { api } from "./api";
import { errorText } from "./format";
import type { MergeOutcome, ThreadSummary, WorktreeRemoval, WorktreeSettings, WorktreeStatus } from "./types";

/** What is being done to a thread's worktree; one thing at a time. */
export type WorktreeAction = "create" | "commit" | "merge" | "remove";

/**
 * The worktrees of threads (a checkout of their own, on a branch of their own): their status as
 * last read, the action in progress, the last merge's outcome, and the "start new threads in a
 * worktree" setting. Everything is keyed by thread id; select one entry, never a fresh object.
 */
interface WorktreeState {
  status: Record<string, WorktreeStatus>;
  /** Why reading the status failed, in the language of the moment. */
  errors: Record<string, string>;
  loading: Record<string, boolean>;
  busy: Record<string, WorktreeAction>;
  /** What the last merge did, shown until the next action. */
  merged: Record<string, MergeOutcome>;
  settings: WorktreeSettings | null;
  settingsError: string | null;

  refresh(threadId: string): Promise<void>;
  /** The actions below throw the backend's reason, in the user's language. */
  create(threadId: string): Promise<void>;
  /** Answers the commit's short id. */
  commit(threadId: string, message: string): Promise<string>;
  merge(threadId: string): Promise<MergeOutcome>;
  remove(threadId: string, removal: WorktreeRemoval): Promise<void>;
  loadSettings(): Promise<void>;
  setAuto(auto: boolean): Promise<void>;
}

/** The latest status request per thread: an older answer arriving late is dropped. */
const seqs: Record<string, number> = {};

function without<T>(record: Record<string, T>, key: string): Record<string, T> {
  if (!(key in record)) return record;
  const next = { ...record };
  delete next[key];
  return next;
}

export const useWorktrees = create<WorktreeState>()((set, get) => {
  /** Runs one action on a thread's worktree, then reads its status again (unless it is gone). */
  async function act<T>(threadId: string, action: WorktreeAction, run: () => Promise<T>): Promise<T> {
    if (get().busy[threadId]) throw new Error(i18n().t("worktree.busy"));
    set((s) => ({ busy: { ...s.busy, [threadId]: action }, merged: without(s.merged, threadId) }));
    let removed = false;
    try {
      const result = await run();
      removed = action === "remove";
      return result;
    } finally {
      set((s) => ({ busy: without(s.busy, threadId) }));
      if (removed) {
        seqs[threadId] = (seqs[threadId] ?? 0) + 1; // a status still on its way is stale
        set((s) => ({ status: without(s.status, threadId), errors: without(s.errors, threadId) }));
      } else {
        void get().refresh(threadId);
      }
    }
  }

  return {
    status: {},
    errors: {},
    loading: {},
    busy: {},
    merged: {},
    settings: null,
    settingsError: null,

    async refresh(threadId) {
      const seq = (seqs[threadId] = (seqs[threadId] ?? 0) + 1);
      set((s) => ({ loading: { ...s.loading, [threadId]: true } }));
      try {
        const status = await api.worktreeStatus(threadId);
        if (seq !== seqs[threadId]) return;
        set((s) => ({ status: { ...s.status, [threadId]: status }, errors: without(s.errors, threadId) }));
      } catch (error) {
        if (seq !== seqs[threadId]) return;
        set((s) => ({ status: without(s.status, threadId), errors: { ...s.errors, [threadId]: errorText(error) } }));
      } finally {
        if (seq === seqs[threadId]) set((s) => ({ loading: without(s.loading, threadId) }));
      }
    },

    async create(threadId) {
      await act(threadId, "create", () => api.worktreeCreate(threadId));
    },

    commit(threadId, message) {
      return act(threadId, "commit", () => api.worktreeCommit(threadId, message));
    },

    async merge(threadId) {
      const outcome = await act(threadId, "merge", () => api.worktreeMerge(threadId));
      set((s) => ({ merged: { ...s.merged, [threadId]: outcome } }));
      return outcome;
    },

    async remove(threadId, removal) {
      await act(threadId, "remove", () => api.worktreeRemove(threadId, removal));
    },

    async loadSettings() {
      try {
        set({ settings: await api.worktreeSettings(), settingsError: null });
      } catch (error) {
        set({ settingsError: errorText(error) });
      }
    },

    async setAuto(auto) {
      await api.worktreeSetSettings({ auto });
      set({ settings: { auto }, settingsError: null });
    },
  };
});

// Errors are written by the backend in the language of the moment: read them again.
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang) return;
  const { errors, settingsError } = useWorktrees.getState();
  const failed = Object.keys(errors);
  if (failed.length === 0 && !settingsError) return;
  void backendLanguage().then(() => {
    for (const threadId of failed) void useWorktrees.getState().refresh(threadId);
    if (settingsError) void useWorktrees.getState().loadSettings();
  });
});

/**
 * For the first message of a new thread in a project: starts the thread in a worktree when
 * Settings ask for it and the project is a git repository. Throws why it couldn't (e.g. a
 * repository with no commit yet), so the message isn't sent where the user didn't expect.
 */
export async function startInWorktree(threadId: string, projectId: string, firstMessage: string): Promise<void> {
  const settings = await api.worktreeSettings().catch(() => null);
  if (!settings?.auto) return;
  const repo = await api.repoInfo(projectId).catch(() => null);
  if (!repo?.isRepo) return;
  await api.worktreeCreate(threadId, firstMessage);
}

/**
 * Asks before deleting a thread and, for one with a worktree, whether the worktree goes too
 * (with a last warning when it holds changes not committed, or when nobody can tell).
 * `null` when cancelled.
 */
export async function confirmThreadDelete(
  thread: ThreadSummary,
  title: string,
): Promise<{ removeWorktree: boolean } | null> {
  const { t, tn } = i18n();
  const confirmed = await ask(t("sidebar.deleteConfirm", { title }), {
    title: "Djinio",
    kind: "warning",
    okLabel: t("common.delete"),
    cancelLabel: t("common.cancel"),
  });
  if (!confirmed) return null;
  const worktree = thread.worktree;
  if (!worktree) return { removeWorktree: false };

  // Closing this dialog keeps the worktree: the safe answer.
  const removeWorktree = await ask(t("worktree.deleteAlso", { branch: worktree.branch }), {
    title: "Djinio",
    kind: "info",
    okLabel: t("worktree.removeToo"),
    cancelLabel: t("worktree.keepIt"),
  });
  if (!removeWorktree) return { removeWorktree: false };

  // Read now: the panel may show an older state, or another thread. The backend then removes
  // the folder whatever is in it, so a state that can't be read is a warning too.
  let warning: string | null = null;
  try {
    const { uncommitted } = await api.worktreeStatus(thread.id);
    if (uncommitted > 0) warning = tn("worktree.deleteDiscard", uncommitted);
  } catch (error) {
    warning = t("worktree.deleteUnknown", { error: errorText(error) });
  }
  if (warning) {
    const discard = await ask(warning, {
      title: "Djinio",
      kind: "warning",
      okLabel: t("worktree.discardAndDelete"),
      cancelLabel: t("common.cancel"),
    });
    if (!discard) return null;
  }
  return { removeWorktree: true };
}
