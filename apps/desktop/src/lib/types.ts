// Mirrors of the Rust types sent over IPC (serde, camelCase).

export type ThreadStatus = "idle" | "working" | "done" | "stopped" | "error";
export type Role = "user" | "assistant";

export interface ModelRef {
  endpointId: string;
  model: string;
}

export interface Project {
  id: string;
  name: string;
  path: string;
  createdAt: number;
}

export interface Message {
  id: string;
  role: Role;
  content: string;
  reasoning?: string;
  model?: ModelRef;
  createdAt: number;
  durationMs?: number;
  error?: string;
  /** What the model did with its tools (web searches, pages read), in order; absent when none. */
  steps?: ToolStep[];
  /** How the answer was made, already in the user's language (e.g. "answered without the web"). */
  notice?: string;
}

export interface ThreadSummary {
  id: string;
  projectId: string | null;
  title: string;
  model: ModelRef | null;
  status: ThreadStatus;
  messageCount: number;
  createdAt: number;
  updatedAt: number;
}

export interface Thread extends Omit<ThreadSummary, "messageCount"> {
  messages: Message[];
}

export interface Snapshot {
  projects: Project[];
  threads: ThreadSummary[];
  lastModel: ModelRef | null;
}

export type RuntimeKind = "ollama" | "lm-studio" | "llama-cpp" | "vllm" | "custom";

export interface Endpoint {
  id: string;
  kind: RuntimeKind;
  name: string;
  baseUrl: string;
}

export interface EndpointStatus {
  endpoint: Endpoint;
  online: boolean;
  models: string[];
  error: string | null;
}

export interface RepoInfo {
  isRepo: boolean;
  branch: string | null;
  added: number;
  removed: number;
  files: number;
  untracked: number;
}

export interface SendResult {
  userMessage: Message;
  assistantMessage: Message;
  thread: ThreadSummary;
}

export type ThreadEvent =
  | {
      type: "progress";
      threadId: string;
      messageId: string;
      content: string;
      reasoning: string;
      steps: ToolStep[];
      notice: string | null;
    }
  | { type: "messageDone"; threadId: string; message: Message }
  | { type: "updated"; thread: ThreadSummary };

// ── Hardware, model hub, runtimes and tasks (milestone 2) ──────────────────

export type Device = "auto" | "gpu" | "cpu";
export type SortBy = "trending" | "downloads" | "recent" | "likes";
export type Verdict = "gpu" | "hybrid" | "cpu" | "noGpu" | "tooBig";
export type RuntimeId = "llama-cpp" | "ollama" | "lm-studio" | "vllm";
/** Where a downloaded model goes: LampixIA's own library or Ollama. */
export type Target = "lampix" | "ollama";

export interface Gpu {
  name: string;
  vendor: "nvidia" | "amd" | "intel" | "apple" | "other";
  memoryTotal: number;
  memoryFree: number | null;
  driver: string | null;
  integrated: boolean;
  unified: boolean;
}

export interface Hardware {
  os: string;
  arch: string;
  cpu: { name: string; cores: number; threads: number; avx2: boolean; avx512: boolean };
  ramTotal: number;
  ramAvailable: number;
  gpus: Gpu[];
}

export interface HardwareInfo {
  hardware: Hardware;
  /** Memory a model may use on the main GPU, in bytes. */
  usableGpu: number;
  usableRam: number;
  mainGpu: Gpu | null;
}

export interface ModelSummary {
  id: string;
  author: string;
  name: string;
  downloads: number;
  likes: number;
  lastModified: string | null;
  createdAt: string | null;
  params: number | null;
  /** Parameters used per token, for mixture-of-experts models. */
  activeParams: number | null;
  architecture: string | null;
  contextLength: number | null;
  license: string | null;
  task: string | null;
  baseModel: string | null;
  gated: boolean;
}

export interface RemoteFile {
  path: string;
  size: number;
  sha256: string | null;
}

export interface Variant {
  quant: string;
  files: RemoteFile[];
  size: number;
}

export interface GgufMeta {
  architecture: string | null;
  kind: string | null;
  name: string | null;
  sizeLabel: string | null;
  blockCount: number | null;
  contextLength: number | null;
  embeddingLength: number | null;
  headCount: number | null;
  headCountKv: number | null;
  keyLength: number | null;
  valueLength: number | null;
  expertCount: number | null;
  expertUsedCount: number | null;
  /** Layers that keep a KV cache, for hybrid (attention + recurrent) models. */
  attentionLayers: number | null;
}

export interface ModelDetail {
  summary: ModelSummary;
  variants: Variant[];
  meta: GgufMeta | null;
}

export interface Fit {
  verdict: Verdict;
  needed: number;
  weights: number;
  kvCache: number;
  /** Share of the model on the GPU, 0 to 1. */
  gpuShare: number;
  gpuLayers: number | null;
  usableGpu: number;
  usableRam: number;
}

export interface HubHit {
  model: ModelSummary;
  /** Size estimated from the parameter count (Q4), not read from the files. */
  estimatedSize: number | null;
  fit: Fit | null;
}

export interface HubModel {
  detail: ModelDetail;
  /** Same order as `detail.variants`. */
  fits: Fit[];
  /** Quants of this repository already installed, per target. */
  installed: { lampix: string[]; ollama: string[] };
}

export interface RuntimeStatus {
  id: RuntimeId;
  name: string;
  summary: string;
  website: string;
  supported: boolean;
  unsupportedReason: string | null;
  installed: boolean;
  version: string | null;
  updateAvailable: string | null;
  running: boolean;
  /** Installed inside LampixIA's own folder (no system install). */
  managed: boolean;
  canInstall: boolean;
  installHint: string | null;
  canStart: boolean;
  detail: string | null;
}

export interface BuildVariant {
  id: string;
  label: string;
  backend: string;
  /** Download size, extra runtime archives included. */
  size: number;
  recommended: boolean;
  note: string | null;
}

export interface LlamaVariants {
  tag: string;
  publishedAt: string | null;
  variants: BuildVariant[];
  installed: { tag: string; variant: string; backend: string } | null;
}

export interface LocalModel {
  id: string;
  repo: string;
  quant: string;
  size: number;
  path: string;
  files: string[];
  meta: GgufMeta | null;
  params: number | null;
  installedAt: number;
}

export interface OllamaModel {
  name: string;
  size: number;
  parameterSize: string | null;
  quantization: string | null;
  modifiedAt: string | null;
}

export interface LocalModels {
  lampix: LocalModel[];
  ollama: OllamaModel[];
  ollamaReachable: boolean;
}

/** The model loaded in LampixIA's built-in llama.cpp server. */
export interface ServerInfo {
  modelId: string;
  alias: string;
  device: Device;
  context: number;
  gpuLayers: number;
  port: number;
}

export type TaskKind = "runtime-install" | "runtime-uninstall" | "runtime-update" | "model-install";
export type TaskState = "running" | "done" | "error" | "cancelled";

export interface Progress {
  message: string;
  done: number;
  /** `null` when the size is unknown: show a spinner. */
  total: number | null;
}

export interface Task {
  id: string;
  kind: TaskKind;
  title: string;
  state: TaskState;
  progress: Progress | null;
  error: string | null;
  startedAt: number;
  finishedAt: number | null;
  /** "runtime:{id}", or "model:{target}:{repo}:{quant}" for a model download. */
  subject: string;
}

/** The Hugging Face token kept in the OS keychain (never the token itself). */
export interface HfTokenStatus {
  set: boolean;
  /** Account name, when the token was checked. */
  user: string | null;
  /** e.g. the keychain is unavailable. */
  error: string | null;
}

// ── LampixIA's own updates (signed releases on GitHub) ─────────────────────

export interface UpdateSettings {
  /** Look for a new version at startup, then every few hours. */
  autoCheck: boolean;
  /** The running version, e.g. "0.1.2". */
  currentVersion: string;
}

/** A newer release, found by `update_check` (which keeps it for `update_install`). */
export interface UpdateInfo {
  version: string;
  currentVersion: string;
  /** Release date, in seconds since the epoch. */
  date: number | null;
  /** Release notes, when the release has some. */
  notes: string | null;
}

export type UpdateEvent =
  /** Bytes received so far; `total` is `null` when the server doesn't say. */
  | { type: "progress"; downloaded: number; total: number | null }
  /** Downloaded and verified: the installer is starting, the app will restart. */
  | { type: "installing" };

// ── Web search and page reading (milestone 3) ──────────────────────────────

/** The tools the model may call while it answers; other names may come from newer backends. */
export type ToolName = "web_search" | "fetch_url";
export type StepStatus = "running" | "done" | "failed";

/** A web page a step found (a search result) or read (the page itself, at its final address). */
export interface Source {
  title: string;
  url: string;
}

/** One use of a tool by the model while it answers. */
export interface ToolStep {
  /** The tool call's id. */
  id: string;
  tool: ToolName | (string & {});
  /** The query searched, or the address read. */
  input: string;
  status: StepStatus;
  /** Absent when empty. */
  sources?: Source[];
  error?: string;
}

/** Where web searches go: the built-in metasearch engine, or the user's own SearXNG instance. */
export type WebSource = "builtIn" | "searxng";

export interface WebSettings {
  source: WebSource;
  /** Kept while the built-in engine is chosen, so switching back keeps the address. */
  searxngUrl?: string | null;
}

// ── Artifacts: code blocks run in the side panel (src-tauri/src/artifacts.rs) ──

/** What a previewable code block holds: a web page (often a whole app) or an SVG picture. */
export type ArtifactKind = "html" | "svg";

/** "Save to project": an existing file is only replaced once the user agrees. */
export type ArtifactSaveResult = { status: "saved"; path: string } | { status: "exists" };
