import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  EndpointStatus,
  ModelRef,
  Project,
  RepoInfo,
  SendResult,
  Snapshot,
  Thread,
  ThreadEvent,
} from "./types";

/** Typed wrappers around the Rust commands (`src-tauri/src/commands.rs`). */
export const api = {
  snapshot: () => invoke<Snapshot>("snapshot"),
  addProject: (path: string) => invoke<Project>("add_project", { path }),
  removeProject: (projectId: string) => invoke<void>("remove_project", { projectId }),
  createThread: (projectId: string | null, model: ModelRef | null) =>
    invoke<Thread>("create_thread", { projectId, model }),
  getThread: (threadId: string) => invoke<Thread>("get_thread", { threadId }),
  deleteThread: (threadId: string) => invoke<void>("delete_thread", { threadId }),
  discoverModels: () => invoke<EndpointStatus[]>("discover_models"),
  sendMessage: (threadId: string, content: string, model: ModelRef) =>
    invoke<SendResult>("send_message", { threadId, content, model }),
  stopThread: (threadId: string) => invoke<void>("stop_thread", { threadId }),
  repoInfo: (projectId: string) => invoke<RepoInfo>("repo_info", { projectId }),
  openInEditor: (projectId: string) => invoke<void>("open_in_editor", { projectId }),
};

export const onThreadEvent = (handler: (event: ThreadEvent) => void) =>
  listen<ThreadEvent>("lampix:thread", (event) => handler(event.payload));
