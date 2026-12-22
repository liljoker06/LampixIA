import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AllowedCommand,
  BackgroundCommand,
  BackgroundEvent,
  Device,
  Effort,
  EndpointStatus,
  HardwareInfo,
  HfTokenStatus,
  HubHit,
  HubHits,
  HubKind,
  HubModel,
  HubNext,
  JoinedDocument,
  JoinedPicture,
  LookedDocument,
  LocalModels,
  Microphone,
  Mode,
  ModelRef,
  ModelSummary,
  PictureOptions,
  Project,
  RepoInfo,
  RuntimeId,
  RuntimeStatus,
  RuntimeVariants,
  SendResult,
  ServerInfo,
  Sight,
  Snapshot,
  SortBy,
  Target,
  Task,
  Thread,
  ThreadEvent,
  Trial,
  TrialCandidate,
  UpdateEvent,
  UpdateInfo,
  UpdateSettings,
  VoiceEvent,
  VoiceSettings,
  VoiceStatus,
  WebSettings,
} from "./types";
import type { ArtifactKind, ArtifactSaveResult } from "./types";
import type { CatalogView, KnowledgeEvent, KnowledgeSettings, KnowledgeStatus, ModelCapabilities } from "./types";
import type { ContextUsage, Decision } from "./types";
import type {
  MergeOutcome,
  ThreadSummary,
  WorktreeDiff,
  WorktreeRemoval,
  WorktreeSettings,
  WorktreeStatus,
} from "./types";

/** Typed wrappers around the Rust commands (`src-tauri/src/commands.rs`). */
export const api = {
  snapshot: () => invoke<Snapshot>("snapshot"),
  addProject: (path: string) => invoke<Project>("add_project", { path }),
  removeProject: (projectId: string) => invoke<void>("remove_project", { projectId }),
  createThread: (projectId: string | null, model: ModelRef | null) =>
    invoke<Thread>("create_thread", { projectId, model }),
  getThread: (threadId: string) => invoke<Thread>("get_thread", { threadId }),
  /** `removeWorktree`: for a thread with a worktree, whether it goes too (else its folder and branch stay). */
  deleteThread: (threadId: string, removeWorktree = false) =>
    invoke<void>("delete_thread", { threadId, removeWorktree }),
  /** Puts threads away, or back; answers with those that changed. */
  archiveThreads: (threadIds: string[], archived: boolean) =>
    invoke<string[]>("archive_threads", { threadIds, archived }),
  discoverModels: () => invoke<EndpointStatus[]>("discover_models"),
  /** `web`: whether the model may search the web and read pages for this answer (the 🌐 toggle);
   *  `files`: whether it may read the project's files and propose changes (the Files toggle);
   *  `mode`: what it may do there, and when it asks first;
   *  `effort`: how hard a reasoning model thinks first (off: it answers straight away);
   *  `autoCompact`: whether the conversation may be compacted when it fills the model's context;
   *  `picture`: what to ask of an image model, `null` for one that writes;
   *  `attachments`: the pictures the user joined;
   *  `documents`: the PDFs. */
  sendMessage: (
    threadId: string,
    content: string,
    model: ModelRef,
    options: {
      web: boolean;
      files: boolean;
      agents: boolean;
      mode: Mode;
      effort: Effort;
      autoCompact: boolean;
      picture: PictureOptions | null;
      attachments: JoinedPicture[];
      documents: JoinedDocument[];
    },
  ) => invoke<SendResult>("send_message", { threadId, content, model, ...options }),
  /** Summarises the beginning of the conversation for the model; answers when it is over (or stopped). */
  compactThread: (threadId: string, model: ModelRef, focus: string | null) =>
    invoke<void>("compact_thread", { threadId, model, focus }),
  contextUsage: (
    threadId: string,
    model: ModelRef,
    options: { web: boolean; files: boolean; agents: boolean; mode: Mode },
  ) => invoke<ContextUsage>("context_usage", { threadId, model, ...options }),
  /** The user's decision on a change or a command waiting in a step; throws when the answer has ended. */
  toolDecide: (threadId: string, stepId: string, decision: Decision) =>
    invoke<void>("tool_decide", { threadId, stepId, decision }),
  /** The mode of the answer in progress in a thread and of its sub-agents, from now on: what waits and no longer has to goes on. */
  setMode: (threadId: string, mode: Mode) => invoke<void>("set_mode", { threadId, mode }),
  /** A command allowed with `always` asks again from now on. */
  forgetCommand: (projectId: string, command: AllowedCommand) =>
    invoke<void>("forget_command", { projectId, command }),
  /** Ends the answer; its sub-agents stop with it. */
  stopThread: (threadId: string) => invoke<void>("stop_thread", { threadId }),

  // Commands that go on in the background (src-tauri/src/background.rs)
  backgroundList: () => invoke<BackgroundCommand[]>("background_list"),
  backgroundStop: (id: string) => invoke<void>("background_stop", { id }),
  /** Takes a command that is over off the list. */
  backgroundForget: (id: string) => invoke<void>("background_forget", { id }),
  /** Sends the command an answer waits for to the background: the answer goes on. */
  backgroundSend: (threadId: string, stepId: string) => invoke<void>("background_send", { threadId, stepId }),
  /** Tells the model which commands ended since its last answer, in a new one; `null`: not now. */
  backgroundReport: (
    threadId: string,
    model: ModelRef,
    options: { web: boolean; agents: boolean; mode: Mode; effort: Effort; autoCompact: boolean },
  ) => invoke<SendResult | null>("background_report", { threadId, model, ...options }),

  repoInfo: (projectId: string) => invoke<RepoInfo>("repo_info", { projectId }),
  openInEditor: (projectId: string) => invoke<void>("open_in_editor", { projectId }),

  // Pictures of a thread, made by an image model or joined by the user, served under `convertFileSrc("{thread}/{file}", "picture")`
  pictureSave: (threadId: string, file: string, path: string) =>
    invoke<void>("picture_save", { threadId, file, path }),
  /** The file itself, for the clipboard. */
  pictureBytes: (threadId: string, file: string) => invoke<ArrayBuffer>("picture_bytes", { threadId, file }),

  // PDFs, joined to a message or made
  /** Reads a PDF about to be joined; `room`: how many pictures the message can still take. */
  documentLook: (data: string, room: number) => invoke<LookedDocument>("document_look", { data, room }),
  /** Opens a document of a thread in the user's PDF reader. */
  documentOpen: (threadId: string, id: string) => invoke<void>("document_open", { threadId, id }),
  /** Opens a PDF of the thread's project. */
  pdfOpen: (threadId: string, path: string) => invoke<void>("pdf_open", { threadId, path }),
  /** Lays a text in Markdown out as a PDF, and writes it at `path`. */
  pdfSave: (markdown: string, title: string, path: string) => invoke<void>("pdf_save", { markdown, title, path }),

  // Hardware and model hub
  /** The logo of a model's maker, as a `data:` URL; `null` when it has none. */
  makerLogo: (maker: string) => invoke<string | null>("maker_logo", { maker }),
  hardwareInfo: (refresh = false) => invoke<HardwareInfo>("hardware_info", { refresh }),
  /** `after`: the `next` of the page before. */
  hubSearch: (kind: HubKind, text: string, sort: SortBy, context: number, device: Device, after: HubNext | null = null) =>
    invoke<HubHits>("hub_search", { kind, text, sort, context, device, after }),
  /** Models already known, judged for this computer without the network. */
  hubKnown: (models: ModelSummary[], context: number, device: Device) =>
    invoke<HubHit[]>("hub_known", { models, context, device }),
  hubModel: (repoId: string, context: number, device: Device) =>
    invoke<HubModel>("hub_model", { repoId, context, device }),

  // Runtimes ("moteurs"); long operations return a task id
  runtimesStatus: () => invoke<RuntimeStatus[]>("runtimes_status"),
  /** The builds of a built-in runtime: "llama-cpp", "stable-diffusion-cpp" or "whisper-cpp". */
  runtimeVariants: (id: RuntimeId) => invoke<RuntimeVariants>("runtime_variants", { id }),
  runtimeInstall: (id: RuntimeId, variant?: string) =>
    invoke<string>("runtime_install", { id, variant: variant ?? null }),
  runtimeUninstall: (id: RuntimeId) => invoke<string>("runtime_uninstall", { id }),
  runtimeUpdate: (id: RuntimeId) => invoke<string>("runtime_update", { id }),
  runtimeStart: (id: RuntimeId) => invoke<void>("runtime_start", { id }),
  runtimeStop: (id: RuntimeId) => invoke<void>("runtime_stop", { id }),

  // Installed models and the built-in server
  // (installing an image model brings what goes with it, engine included)
  modelInstall: (repoId: string, quant: string, target: Target) =>
    invoke<string>("model_install", { repoId, quant, target }),
  /** Downloads what an installed model lacks: an image model to run, the others to read pictures. */
  modelComplete: (modelId: string) => invoke<string>("model_complete", { modelId }),
  modelSight: (model: ModelRef) => invoke<Sight>("model_sight", { model }),
  localModels: () => invoke<LocalModels>("local_models"),
  modelDelete: (target: Target, id: string) => invoke<void>("model_delete", { target, id }),
  serverStatus: () => invoke<ServerInfo | null>("server_status"),
  serverLoad: (modelId: string, device: Device, context: number) =>
    invoke<ServerInfo>("server_load", { modelId, device, context }),
  serverUnload: () => invoke<void>("server_unload"),

  // Testing models on this computer (src-tauri/src/trial/)
  trialsList: () => invoke<Trial[]>("trials_list"),
  /** The model stays loaded afterwards. */
  trialStart: (candidate: TrialCandidate) => invoke<string>("trial_start", { candidate }),

  // Background tasks
  tasksList: () => invoke<Task[]>("tasks_list"),
  taskCancel: (taskId: string) => invoke<void>("task_cancel", { taskId }),

  // Hugging Face token (stored in the OS keychain by the backend)
  hfTokenStatus: () => invoke<HfTokenStatus>("hf_token_status"),
  hfTokenSet: (token: string) => invoke<HfTokenStatus>("hf_token_set", { token }),
  hfTokenClear: () => invoke<void>("hf_token_clear"),

  // Language of the backend's own messages (errors, task steps)
  setLanguage: (lang: string) => invoke<void>("set_language", { lang }),

  // Djinio's own updates. `updateCheck` returns `null` when up to date and keeps what it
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

  // Voice dictation (src-tauri/src/voice/mod.rs). `voiceSetup` answers a task id; what is said
  // comes through `onVoiceEvent`, with the id given to `voiceStart`.
  voiceStatus: () => invoke<VoiceStatus>("voice_status"),
  /** Answers the settings as they were kept. */
  voiceSetSettings: (settings: VoiceSettings) => invoke<VoiceSettings>("voice_set_settings", { settings }),
  voiceMicrophones: () => invoke<Microphone[]>("voice_microphones"),
  voiceSetup: (model: string, variant: string | null) => invoke<string>("voice_setup", { model, variant }),
  /** `before`: the text the words will follow. */
  voiceStart: (session: string, before: string) => invoke<void>("voice_start", { session, before }),
  voiceStop: () => invoke<void>("voice_stop"),
  /** Without waiting for the last words. */
  voiceCancel: () => invoke<void>("voice_cancel"),

  // Software versions table and curated catalog (src-tauri/src/knowledge.rs). `refresh` reads the
  // manifest first (a failure lands in `checkError`); install and update answer a task id (update:
  // `null` when already up to date).
  knowledgeStatus: (refresh = false) => invoke<KnowledgeStatus>("knowledge_status", { refresh }),
  knowledgeInstall: () => invoke<string>("knowledge_install"),
  knowledgeUpdate: () => invoke<string | null>("knowledge_update"),
  knowledgeRemove: () => invoke<void>("knowledge_remove"),
  knowledgeSetSettings: (settings: KnowledgeSettings) => invoke<void>("knowledge_set_settings", { settings }),
  /** The hub's recommendations; `null` when there is no catalog (the hub searches live). */
  hubCatalog: (context: number, device: Device) => invoke<CatalogView | null>("hub_catalog", { context, device }),
  /** From the catalog kept on this computer: no network. */
  catalogCapabilities: () => invoke<ModelCapabilities[]>("catalog_capabilities"),

  // Artifacts (src-tauri/src/artifacts.rs). `artifactPut` keeps the page in memory and returns
  // the id it is served under (`convertFileSrc(id, "artifact")`); `artifactSave` writes directly
  // in the project folder and answers `exists` instead of replacing a file.
  artifactPut: (kind: ArtifactKind, content: string) => invoke<string>("artifact_put", { kind, content }),
  artifactOpenExternal: (kind: ArtifactKind, content: string) =>
    invoke<void>("artifact_open_external", { kind, content }),
  artifactSave: (projectId: string, name: string, kind: ArtifactKind, content: string, overwrite: boolean) =>
    invoke<ArtifactSaveResult>("artifact_save", { projectId, name, kind, content, overwrite }),

  // A git worktree per thread (src-tauri/src/worktrees.rs). Creating and removing answer the
  // thread's new summary (also sent as an `updated` event); refusals throw a sentence in the
  // user's language (checkout not on the base branch, uncommitted changes, an answer running…).
  worktreeSettings: () => invoke<WorktreeSettings>("worktree_settings"),
  worktreeSetSettings: (settings: WorktreeSettings) => invoke<void>("worktree_set_settings", { settings }),
  /** `nameHint` names the branch while the thread has no title yet (its first message). */
  worktreeCreate: (threadId: string, nameHint?: string) =>
    invoke<ThreadSummary>("worktree_create", { threadId, nameHint: nameHint ?? null }),
  worktreeStatus: (threadId: string) => invoke<WorktreeStatus>("worktree_status", { threadId }),
  /** `path`: one file, as the status lists it; `null` for the whole worktree. */
  worktreeDiff: (threadId: string, path: string | null) => invoke<WorktreeDiff>("worktree_diff", { threadId, path }),
  /** Commits everything in the worktree; answers the commit's short id. */
  worktreeCommit: (threadId: string, message: string) => invoke<string>("worktree_commit", { threadId, message }),
  worktreeMerge: (threadId: string) => invoke<MergeOutcome>("worktree_merge", { threadId }),
  /** Throws, before anything is touched, when it would lose something the user hasn't agreed to. */
  worktreeRemove: (threadId: string, removal: WorktreeRemoval) =>
    invoke<ThreadSummary>("worktree_remove", { threadId, ...removal }),
  worktreeOpenInEditor: (threadId: string) => invoke<void>("worktree_open_in_editor", { threadId }),
};

export const onThreadEvent = (handler: (event: ThreadEvent) => void) =>
  listen<ThreadEvent>("djinio:thread", (event) => handler(event.payload));

export const onBackgroundEvent = (handler: (event: BackgroundEvent) => void) =>
  listen<BackgroundEvent>("djinio:background", (event) => handler(event.payload));

export const onTaskEvent = (handler: (task: Task) => void) =>
  listen<Task>("djinio:task", (event) => handler(event.payload));

export const onVoiceEvent = (handler: (event: VoiceEvent) => void) =>
  listen<VoiceEvent>("djinio:voice", (event) => handler(event.payload));

export const onUpdateEvent = (handler: (event: UpdateEvent) => void) =>
  listen<UpdateEvent>("djinio:update", (event) => handler(event.payload));

export const onKnowledgeEvent = (handler: (event: KnowledgeEvent) => void) =>
  listen<KnowledgeEvent>("djinio:knowledge", (event) => handler(event.payload));
