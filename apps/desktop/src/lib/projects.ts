import { ask } from "@tauri-apps/plugin-dialog";
import { i18n } from "../i18n";
import { api } from "./api";
import { useApp } from "./store";
import type { Project, ThreadSummary } from "./types";

/** The threads of the user's in a project (`null`: those without one), put away ones included. */
export const threadsIn = (threads: ThreadSummary[], projectId: string | null) =>
  threads.filter((thread) => !thread.parent && thread.projectId === projectId);

/** Those that can be put away: nothing goes on in them. */
export const atRest = (threads: ThreadSummary[]) =>
  threads.filter((thread) => !thread.archived && thread.status !== "working");

const confirm = (message: string, okLabel: string) =>
  ask(message, { title: "Djinio", kind: "warning", okLabel, cancelLabel: i18n().t("common.cancel") });

/** Asks, then takes the project out of Djinio; its threads stay, without a project. */
export async function removeProject(project: Project) {
  const { t } = i18n();
  if (await confirm(t("panel.removeConfirm", { name: project.name }), t("panel.remove"))) {
    await useApp.getState().removeProject(project.id);
  }
}

/** Asks, then deletes the project and its threads from Djinio. Its folder is never touched. */
export async function deleteProject(project: Project) {
  const { t, tn } = i18n();
  const threads = threadsIn(useApp.getState().threads, project.id);
  if (threads.length === 0) return removeProject(project);
  const working = threads.some((thread) => thread.status === "working");
  const worktrees = threads.some((thread) => thread.worktree);
  const message = [
    tn("sidebar.deleteProjectConfirm", threads.length, { name: project.name }),
    working && t("sidebar.deleteProjectWorking"),
    worktrees && t("sidebar.deleteProjectWorktrees"),
  ];
  if (!(await confirm(message.filter(Boolean).join("\n\n"), t("common.delete")))) return;
  // Asked again: a thread may have started while the question was open.
  for (const thread of threadsIn(useApp.getState().threads, project.id)) {
    await useApp.getState().deleteThread(thread.id);
  }
  // One that could not be deleted (the toast says why) keeps its project.
  if (threadsIn(useApp.getState().threads, project.id).length === 0) {
    await useApp.getState().removeProject(project.id);
  }
}

/** Puts threads away, or back among the others. */
export async function archive(threads: ThreadSummary[], archived = true) {
  if (threads.length === 0) return;
  try {
    const changed = new Set(await api.archiveThreads(threads.map((thread) => thread.id), archived));
    useApp.setState((s) => ({
      threads: s.threads.map((thread) => (changed.has(thread.id) ? { ...thread, archived } : thread)),
    }));
  } catch (error) {
    useApp.getState().notify(error);
  }
}
