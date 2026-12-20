import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Device,
  EndpointStatus,
  HardwareInfo,
  HfTokenStatus,
  HubHit,
  HubModel,
  LlamaVariants,
  LocalModels,
  ModelRef,
  Project,
  RepoInfo,
  RuntimeId,
  RuntimeStatus,
  SendResult,
  ServerInfo,
  Snapshot,
  SortBy,
  Target,
  Task,
  Thread,
  ThreadEvent,
  UpdateEvent,
  UpdateInfo,
  UpdateSettings,
  WebSettings,
} from "./types";
import type { ArtifactKind, ArtifactSaveResult } from "./types";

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
  /** `web`: whether the model may search the web and read pages for this answer (the 🌐 toggle). */
  sendMessage: (threadId: string, content: string, model: ModelRef, web: boolean) =>
    invoke<SendResult>("send_message", { threadId, content, model, web }),
  stopThread: (threadId: string) => invoke<void>("stop_thread", { threadId }),
  repoInfo: (projectId: string) => invoke<RepoInfo>("repo_info", { projectId }),
  openInEditor: (projectId: string) => invoke<void>("open_in_editor", { projectId }),

  // Hardware and model hub
  hardwareInfo: (refresh = false) => invoke<HardwareInfo>("hardware_info", { refresh }),
  hubSearch: (text: string, sort: SortBy, context: number, device: Device) =>
    invoke<HubHit[]>("hub_search", { text, sort, context, device }),
  hubModel: (repoId: string, context: number, device: Device) =>
    invoke<HubModel>("hub_model", { repoId, context, device }),

  // Runtimes ("moteurs"); long operations return a task id
  runtimesStatus: () => invoke<RuntimeStatus[]>("runtimes_status"),
  llamaVariants: () => invoke<LlamaVariants>("llama_variants"),
  runtimeInstall: (id: RuntimeId, variant?: string) =>
    invoke<string>("runtime_install", { id, variant: variant ?? null }),
  runtimeUninstall: (id: RuntimeId) => invoke<string>("runtime_uninstall", { id }),
  runtimeUpdate: (id: RuntimeId) => invoke<string>("runtime_update", { id }),
  runtimeStart: (id: RuntimeId) => invoke<void>("runtime_start", { id }),
  runtimeStop: (id: RuntimeId) => invoke<void>("runtime_stop", { id }),

  // Installed models and the built-in server
  modelInstall: (repoId: string, quant: string, target: Target) =>
    invoke<string>("model_install", { repoId, quant, target }),
  localModels: () => invoke<LocalModels>("local_models"),
  modelDelete: (target: Target, id: string) => invoke<void>("model_delete", { target, id }),
  serverStatus: () => invoke<ServerInfo | null>("server_status"),
  serverLoad: (modelId: string, device: Device, context: number) =>
    invoke<ServerInfo>("server_load", { modelId, device, context }),
  serverUnload: () => invoke<void>("server_unload"),

  // Background tasks
  tasksList: () => invoke<Task[]>("tasks_list"),
  taskCancel: (taskId: string) => invoke<void>("task_cancel", { taskId }),

  // Hugging Face token (stored in the OS keychain by the backend)
  hfTokenStatus: () => invoke<HfTokenStatus>("hf_token_status"),
  hfTokenSet: (token: string) => invoke<HfTokenStatus>("hf_token_set", { token }),
  hfTokenClear: () => invoke<void>("hf_token_clear"),

  // Language of the backend's own messages (errors, task steps)
  setLanguage: (lang: string) => invoke<void>("set_language", { lang }),

  // LampixIA's own updates. `updateCheck` returns `null` when up to date and keeps what it
  // found for `updateInstall`, which downloads, verifies, installs and restarts the app.
  updateSettings: () => invoke<UpdateSettings>("update_settings"),
  updateSetAutoCheck: (enabled: boolean) => invoke<void>("update_set_auto_check", { enabled }),
  updateCheck: () => invoke<UpdateInfo | null>("update_check"),
  updateInstall: () => invoke<void>("update_install"),

  // Web search: the built-in metasearch engine or the user's own SearXNG instance. Saving and
  // testing throw a sentence in the user's language when the address is refused.
  webSettings: () => invoke<WebSettings>("web_settings"),
  webSetSettings: (settings: WebSettings) => invoke<void>("web_set_settings", { settings }),
  webTestSearxng: (url: string) => invoke<void>("web_test_searxng", { url }),

  // Artifacts (src-tauri/src/artifacts.rs). `artifactPut` keeps the page in memory and returns
  // the id it is served under (`convertFileSrc(id, "artifact")`); `artifactSave` writes directly
  // in the project folder and answers `exists` instead of replacing a file.
  artifactPut: (kind: ArtifactKind, content: string) => invoke<string>("artifact_put", { kind, content }),
  artifactOpenExternal: (kind: ArtifactKind, content: string) =>
    invoke<void>("artifact_open_external", { kind, content }),
  artifactSave: (projectId: string, name: string, kind: ArtifactKind, content: string, overwrite: boolean) =>
    invoke<ArtifactSaveResult>("artifact_save", { projectId, name, kind, content, overwrite }),
};

export const onThreadEvent = (handler: (event: ThreadEvent) => void) =>
  listen<ThreadEvent>("lampix:thread", (event) => handler(event.payload));

export const onTaskEvent = (handler: (task: Task) => void) =>
  listen<Task>("lampix:task", (event) => handler(event.payload));

export const onUpdateEvent = (handler: (event: UpdateEvent) => void) =>
  listen<UpdateEvent>("lampix:update", (event) => handler(event.payload));
