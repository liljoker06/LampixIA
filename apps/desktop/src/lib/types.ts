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
  /** Commands the user lets the model run here without asking; absent when none. */
  allowedCommands?: AllowedCommand[];
}

/** A command allowed once and for all in a project: this exact text, in this folder. */
export interface AllowedCommand {
  command: string;
  /** Relative to the project's root, `/`-separated; absent: the root. */
  folder?: string;
}

/** Where a sub-agent's thread comes from: the answer, and its step, that started it. */
export interface ThreadParent {
  threadId: string;
  messageId: string;
  stepId: string;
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
  /** Answered in Plan mode, with the project's files at hand: the plan can be carried out. */
  plan?: boolean;
  /** What an image model made, in order: a stopped answer keeps those that were ready. */
  pictures?: Picture[];
  /** What was asked of an image model; set from the start on its answers. */
  drawing?: PictureOptions;
  /** The commands whose end this message tells the model: the app wrote it, not the user. */
  ended?: EndedCommand[];
  /** The pictures the user joined to their message. */
  attachments?: Attachment[];
  /** The PDFs the user joined to their message. */
  documents?: Document[];
}

/** A PDF of a thread, kept in the app's data folder. */
export interface Document {
  id: string;
  name: string;
  pages: number;
  /** Its pages are pictures: it has no text. */
  scanned?: boolean;
}

/** A PDF to send with a message, in base64. */
export interface JoinedDocument {
  name: string;
  data: string;
}

/** What is known of a PDF before it is sent; `pictures`: the first pages of a scan, as PNGs in base64. */
export interface LookedDocument {
  pages: number;
  scanned: boolean;
  pictures: JoinedPicture[];
}

/** A picture of a thread, kept under this name in the app's data folder. */
export interface Attachment {
  file: string;
  width: number;
  height: number;
}

/** A picture to send with a message: a PNG or a JPEG, in base64. */
export interface JoinedPicture {
  data: string;
  width: number;
  height: number;
}

/** Whether a model can look at pictures (or change them, if it makes some), and what it lacks for that. */
export type Sight =
  | { state: "sees" }
  | { state: "blind" }
  /** Only trying tells: the answer says so when it can't. */
  | { state: "unknown" }
  /** A file to download (`modelComplete`). */
  | { state: "lacks"; modelId: string; size: number }
  /** The file came after the model was loaded. */
  | { state: "reload"; modelId: string }
  /** The engine could not use the file. */
  | { state: "failed" };

/** A command that ran in the background and ended by itself. */
export interface EndedCommand {
  command: string;
  /** Absent when something ended it from outside. */
  exitCode?: number;
}

/** A command that goes on in the background (src-tauri/src/background.rs), or that ended there. */
export interface BackgroundCommand {
  id: string;
  /** The user's thread it works for, even when a sub-agent started it. */
  threadId: string;
  command: string;
  /** Relative to the project's root; empty: the root. */
  folder: string;
  /** `ended`: by itself; `stopped`: by the user or the model. */
  state: "running" | "ended" | "stopped";
  exitCode: number | null;
  startedAt: number;
  endedAt: number | null;
  /** The end of what it printed. */
  output: string;
  /** The beginning of the output is not shown. */
  cut: boolean;
  /** Where the server it started answers, on this computer. */
  address: string | null;
  /** The model knows that it is over. */
  told: boolean;
}

export type BackgroundEvent = { type: "changed"; command: BackgroundCommand } | { type: "gone"; id: string };

/** A picture made by an image model, kept in the app's data folder with its thread. */
export interface Picture extends Attachment {
  /** The noise it started from. */
  seed: number;
}

export interface PictureOptions {
  width: number;
  height: number;
  /** Pictures to make, one after the other. */
  count: number;
}

/** Where an image model stands with the picture it is making. */
export interface DrawingProgress {
  /** Which picture is being made, from 1. */
  number: number;
  /** Loads the model, reads the description, draws step by step, then turns the result into pixels. */
  stage: "loading" | "reading" | "drawing" | "finishing";
  /** While "drawing". */
  step: number | null;
  steps: number | null;
  /** A rough look at the picture, as a `data:` URL. */
  preview: string | null;
}

/** What the model may do in the project, and when it asks first. */
export type Mode = "manual" | "acceptEdits" | "plan" | "auto" | "fullAccess";
/** How hard a reasoning model thinks before it answers. */
export type Effort = "off" | "low" | "medium" | "high";

/** A summary that stands in for the beginning of a conversation when it goes to the model. */
export interface Compaction {
  id: string;
  /** The last message it covers (with everything before it). */
  through: string;
  summary: string;
  model: ModelRef;
  /** Made by the app because the context was filling up; absent when the user asked for it. */
  auto?: boolean;
  tokensBefore: number;
  tokensAfter: number;
  createdAt: number;
}

/** How full the model's context is (estimated tokens, set right by the server's counts). */
export interface ContextUsage {
  used: number;
  /** `null` when the server doesn't tell, or before the model is loaded. */
  window: number | null;
  /** Where automatic compaction starts. */
  limit: number | null;
  canCompact: boolean;
}

export interface ThreadSummary {
  id: string;
  projectId: string | null;
  /** Set on a sub-agent's thread: it goes with its parent, and takes no message from the user. */
  parent?: ThreadParent;
  title: string;
  model: ModelRef | null;
  status: ThreadStatus;
  messageCount: number;
  createdAt: number;
  updatedAt: number;
  /** A change to the project's files, or a command, waits for the user's decision in the answer running. */
  waiting?: boolean;
  /** The thread's own git worktree; absent when it works in the project folder. */
  worktree?: Worktree;
  /** A summary of the conversation is being written. */
  compacting?: boolean;
  /** Put away by the user, until something happens in it again. */
  archived?: boolean;
}

export interface Thread extends Omit<ThreadSummary, "messageCount"> {
  messages: Message[];
  /** Oldest first; absent when the conversation was never compacted. */
  compactions?: Compaction[];
}

export interface Snapshot {
  projects: Project[];
  threads: ThreadSummary[];
  lastModel: ModelRef | null;
}

export type RuntimeKind = "ollama" | "lm-studio" | "llama-cpp" | "stable-diffusion-cpp" | "vllm" | "custom";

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
  /** An image model at work: the pictures ready so far, and the one being made. */
  | { type: "drawing"; threadId: string; messageId: string; pictures: Picture[]; progress: DrawingProgress | null }
  | { type: "messageDone"; threadId: string; message: Message }
  | { type: "compacted"; threadId: string; compaction: Compaction }
  | { type: "updated"; thread: ThreadSummary };

// ── Hardware, model hub, runtimes and tasks (milestone 2) ──────────────────

export type Device = "auto" | "gpu" | "cpu";
export type SortBy = "trending" | "downloads" | "recent" | "likes";
export type Verdict = "gpu" | "hybrid" | "cpu" | "noGpu" | "tooBig";
export type RuntimeId = "llama-cpp" | "stable-diffusion-cpp" | "whisper-cpp" | "ollama" | "lm-studio" | "vllm";
/** Where a downloaded model goes: Djinio's own library or Ollama. */
export type Target = "djinio" | "ollama";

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

/** `part`: a piece image models need (picture decoder), nothing to run by itself; `voice`: writes down what is dictated; `other`: video, embeddings… */
export type ModelKind = "text" | "image" | "part" | "voice" | "other";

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
  /** What it makes: Djinio only runs some kinds. */
  kind: ModelKind;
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
  /** The file that lets the model look at pictures; downloaded with it. */
  projector: RemoteFile | null;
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

/** What the hub looks for. */
export type HubKind = "text" | "image";

export interface HubHit {
  model: ModelSummary;
  /** Size estimated from the parameter count (Q4), not read from the files. */
  estimatedSize: number | null;
  fit: Fit | null;
}

export interface HubHits {
  hits: HubHit[];
  /** How many models matched that Djinio can't run. */
  hidden: number;
  /** Made for adults, and left out when nothing is searched for. */
  adult: number;
  /** To give back for the next page; `null` when there is nothing more. */
  next: HubNext | null;
}

/** Where the backend's lists go on: only it reads this. */
export type HubNext = (string | null)[];

/** A piece an image model needs besides its own file; models of a family share them. */
export interface ImagePart {
  id: string;
  /** `encoder`: reads the description; `decoder`: turns the result into a picture; `eyes`: looks at the pictures to change. */
  role: "encoder" | "decoder" | "eyes";
  name: string;
  repo: string;
  size: number;
  installed: boolean;
}

/** What it takes to run an image model. */
export interface ImageNeeds {
  family: string;
  parts: ImagePart[];
  /** Whether it can also change pictures, and what more it needs for that. */
  edits: boolean;
  eyes: ImagePart | null;
  engine: { name: string; installed: boolean; size: number | null };
}

export interface HubModel {
  detail: ModelDetail;
  /** Same order as `detail.variants`. */
  fits: Fit[];
  /** Quants of this repository already installed, per target. */
  installed: { djinio: string[]; ollama: string[] };
  /** What the curated catalog says of it, when it is listed there (its details then come from it). */
  catalog?: CatalogInfo | null;
  /** For an image model; `null` when its family is one Djinio can't run yet. */
  image: ImageNeeds | null;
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
  /** Installed inside Djinio's own folder (no system install). */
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

/** The builds of a built-in runtime (llama.cpp, stable-diffusion.cpp). */
export interface RuntimeVariants {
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
  kind: ModelKind;
  params: number | null;
  installedAt: number;
  /** For an image model; `family` is `null` when Djinio can't run it. */
  image: {
    family: string | null;
    parts: ImagePart[];
    /** Whether it can also change pictures, and what more it needs for that. */
    edits: boolean;
    eyes: ImagePart | null;
    engineMissing: boolean;
  } | null;
  /** The installed image models this one is a piece of (a text encoder is an ordinary chat model too). */
  usedBy: string[];
  /** What it looks at pictures with, when it was downloaded too. */
  projector: { path: string; size: number } | null;
}

export interface OllamaModel {
  name: string;
  size: number;
  parameterSize: string | null;
  quantization: string | null;
  modifiedAt: string | null;
}

export interface LocalModels {
  djinio: LocalModel[];
  ollama: OllamaModel[];
  ollamaReachable: boolean;
}

/** The model loaded in Djinio's built-in server: llama.cpp, or stable-diffusion.cpp for an image model. */
export interface ServerInfo {
  modelId: string;
  alias: string;
  kind: ModelKind;
  device: Device;
  /** 0 for an image model. */
  context: number;
  gpuLayers: number;
  port: number;
  /** Whether it can look at the pictures joined to a message. */
  sees: boolean;
}

export type TaskKind =
  | "runtime-install"
  | "runtime-uninstall"
  | "runtime-update"
  | "model-install"
  /** Downloading the software versions table. */
  | "knowledge-update"
  /** Moving the models to another folder or drive. */
  | "models-move"
  /** Testing what a model can do here. */
  | "model-trial";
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
  /** "runtime:{id}", "model:{target}:{repo}:{quant}" for a model download, or "trial:{endpoint}:{model}". */
  subject: string;
}

/** What to test: an installed model, loaded for that, or one that a server already offers. */
export type TrialCandidate =
  | { kind: "library"; modelId: string; device: Device; context: number }
  | { kind: "served"; model: ModelRef };

export type TrialVerdict = "works" | "helps" | "talks" | "tooSlow" | "fails";
export type TrialExercise = "talk" | "read" | "edit" | "find" | "restraint";
/** Why an exercise was missed. */
export type TrialMiss =
  | "wrong"
  | "otherLanguage"
  | "noTools"
  | "noCall"
  | "badCall"
  | "needlessCall"
  | "endless"
  | "tooSlow"
  | "contextTooShort"
  | "serverError";

/** The last test of a model on this computer. */
export interface Trial {
  model: ModelRef;
  /** In the library; `null` for a model of another server. */
  modelId: string | null;
  testedAt: number;
  device: Device | null;
  context: number | null;
  /** Tokens per second. */
  pace: number | null;
  /** From a question on a project to the first word. */
  waitMs: number | null;
  scores: { exercise: TrialExercise; miss: TrialMiss | null }[];
  verdict: TrialVerdict;
}

/** The Hugging Face token kept in the OS keychain (never the token itself). */
export interface HfTokenStatus {
  set: boolean;
  /** Account name, when the token was checked. */
  user: string | null;
  /** e.g. the keychain is unavailable. */
  error: string | null;
}

// ── Djinio's own updates (signed releases on GitHub) ─────────────────────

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
export type ToolName =
  | "web_search"
  | "fetch_url"
  | FileToolName
  | "run_command"
  | "read_output"
  | "stop_command"
  | "run_agents"
  | "software_versions"
  | "read_document";
/** `waiting`: a change or a command waits for the user to accept or reject it; `rejected`: they did. */
export type StepStatus = "running" | "waiting" | "done" | "failed" | "rejected";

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
  /** What it worked on: the query searched, the address or file read, the command run. */
  input: string;
  status: StepStatus;
  /** Absent when empty. */
  sources?: Source[];
  error?: string;
  /** A change to a project file, as a unified diff (from `/dev/null` for a new file). */
  diff?: string;
  /** Why this change or command deserves a look, already in the user's language. */
  reason?: string;
  /** What a file tool saw. */
  files?: FileFacts;
  /** `run_command`: where the command runs, what it prints and how it ended. */
  command?: CommandRun;
  /** `run_agents`: the sub-agents this step started, in order. */
  agents?: AgentRef[];
}

/** A command run in the project (src-tauri/src/tools/command.rs); the command itself is the step's input. */
export interface CommandRun {
  /** The folder it runs in, relative to the project's root, `/`-separated; absent: the root. */
  folder?: string;
  /** What it printed so far, errors included: the end of it when it is long; absent when nothing. */
  output?: string;
  /** The beginning of the output is not shown. */
  cut?: boolean;
  /** Absent while it runs, and when something ended it from outside. */
  exitCode?: number;
  durationMs?: number;
  /** Stopped because it took longer than its time limit. */
  timedOut?: boolean;
  /** Ran without asking: the user allowed this command in this project before. */
  allowed?: boolean;
  /** The user may allow it once and for all (never for a command that looks dangerous). */
  canAllow?: boolean;
  /** It goes on in the background, or is meant to. */
  background?: boolean;
  /** Its id among the commands in the background, once it is there. They end with the app. */
  job?: string;
}

/** A sub-agent as its parent's step shows it: a thread of its own (`ThreadSummary.parent`). */
export interface AgentRef {
  threadId: string;
  title: string;
}

// ── The project's files (src-tauri/src/tools/files.rs) ─────────────────────

export type FileToolName = "list_files" | "search_files" | "read_file" | "edit_file" | "write_file";

/** What a file tool saw, for its step (the model gets the text itself). */
export interface FileFacts {
  /** Entries listed, matches found, or the lines of the file read (the pages, for a PDF). */
  count: number;
  /** The first and last lines read (or pages). */
  lines?: [number, number];
  /** The files with matches, for a search (the first ones). */
  paths?: string[];
  /** There was more than shown: the listing or the search was cut, or the file read in part. */
  more?: boolean;
}

/**
 * The user's say on a change or a command. `acceptAll`: this change and the later ones of the
 * answer (files only, never commands). `always`: this command, now and from now on in this project.
 */
export type Decision = "accept" | "reject" | "acceptAll" | "always";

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

// ── A git worktree per thread (src-tauri/src/worktrees.rs, crates/djinio-git) ──

/** A checkout of its own for a thread, on a branch of its own, in Djinio's data folder. */
export interface Worktree {
  /** The worktree's root folder. */
  path: string;
  branch: string;
  /** The branch the project was on when the worktree was made: where the work is merged. */
  baseBranch: string;
  baseCommit: string;
  /** The project's place in the repository when it is a subfolder of it ("apps/web"); absent at the root. */
  subdir?: string;
  createdAt: number;
}

/** A file that differs from the base (where the branch and the base branch last met). */
export interface WorktreeFile {
  /** Relative to the worktree's root, `/`-separated. */
  path: string;
  kind: "added" | "modified" | "deleted";
  /** `null` for a binary (or huge) file. */
  added: number | null;
  removed: number | null;
  /** Not committed yet: in the index, in the file only, or new to git. */
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
}

export interface WorktreeStatus {
  branch: string;
  /** Sorted by path, committed or not. */
  files: WorktreeFile[];
  added: number;
  removed: number;
  /** Files with changes not committed yet. */
  uncommitted: number;
  /** Commits the base branch doesn't have yet. */
  ahead: number;
  /** Commits the base branch got since (a merge may then conflict). */
  behind: number;
  /** Commits lost if the thread's own branch is deleted (`ahead` is about the branch checked out). */
  unmerged: number;
}

/** What removing a worktree may do; the user agrees to each loss on its own. */
export interface WorktreeRemoval {
  deleteBranch: boolean;
  /** Agreed to lose the files not committed. */
  discardUncommitted: boolean;
  /** Agreed to lose the branch's commits not merged into the base. */
  discardCommits: boolean;
}

/** A unified diff, cut past a size limit. */
export interface WorktreeDiff {
  text: string;
  truncated: boolean;
}

export type MergeOutcome =
  | { status: "merged"; commit: string }
  | { status: "upToDate" }
  /** The merge was undone (`git merge --abort`). */
  | { status: "conflicts"; files: string[] };

export interface WorktreeSettings {
  /** New threads in a git project start in a worktree. */
  auto: boolean;
}

// ── Software versions and the curated model catalog (src-tauri/src/knowledge.rs) ──

/** Where published data comes from, credited with its license. */
export interface DataSource {
  id: string;
  name: string;
  url: string | null;
  license: string | null;
  /** Products, models… taken from it. */
  items: number | null;
  updatedAt: string | null;
}

/** The software versions table on this computer. */
export interface VersionsInstalled {
  /** The day it was published, "2026-12-21". */
  version: string;
  generatedAt: string;
  /** When it was downloaded, in ms. */
  installedAt: number;
  /** Bytes on disk. */
  size: number;
  products: number;
  sources: DataSource[];
}

/** The latest table published, from the last manifest read. */
export interface VersionsLatest {
  version: string;
  generatedAt: string;
  /** Download size; `null` when the manifest lists no table. */
  size: number | null;
  sources: DataSource[];
}

export interface KnowledgeStatus {
  installed: VersionsInstalled | null;
  autoUpdate: boolean;
  /** Whether models get `software_versions` (when installed). */
  enabled: boolean;
  /** A mirror named in `knowledge.json`, instead of the project's GitHub Pages. */
  baseUrl: string | null;
  latest: VersionsLatest | null;
  updateAvailable: boolean;
  /** The last manifest check, in ms, and why it failed (a sentence in the language of that moment). */
  checkedAt: number | null;
  checkError: string | null;
  /** A download is running, from Settings or in the background. */
  updating: boolean;
}

export interface KnowledgeSettings {
  autoUpdate: boolean;
  enabled: boolean;
}

export type KnowledgeEvent =
  /** The table or its settings changed: read the status again. */
  | { type: "status" }
  /** A newer catalog arrived: read the recommendations again. */
  | { type: "catalog" };

export interface Capabilities {
  /** Calls tools: needed for web search, the project's files and software versions. */
  tools: boolean;
  vision: boolean;
  reasoning: boolean;
}

export interface CatalogLicense {
  id: string;
  name: string | null;
  url: string | null;
  /** An open license; `false` for a restricted one. */
  open: boolean;
}

/** The catalog's own words on a model. */
export interface CatalogInfo {
  family: string | null;
  capabilities: Capabilities;
  /** "general", "coding"… */
  uses: string[];
  /** Why it is recommended, in a sentence (English). */
  note: string | null;
  license: CatalogLicense | null;
}

/** A recommended model, with whether it runs here (computed from the catalog alone). */
export interface CatalogHit extends CatalogInfo {
  model: ModelSummary;
  /** The variant the card speaks for: the one the model page recommends here. */
  quant: string | null;
  size: number | null;
  /** `size` is estimated from the parameters: the catalog lists no files. */
  estimated: boolean;
  fit: Fit | null;
}

export interface CatalogView {
  generatedAt: string;
  models: CatalogHit[];
}

/** What a catalog model can do, for the model picker. */
export interface ModelCapabilities extends Capabilities {
  id: string;
}

// ---------------------------------------------------------------- voice dictation

export interface VoiceSettings {
  /** The id of the chosen model; `null` for the best one installed. */
  model: string | null;
  /** "app" for the language of the interface, "auto" to find out, or a code: "fr". */
  language: string;
  /** `null` for the system's default one. */
  microphone: string | null;
  /** Names and words to expect. */
  words: string;
}

export interface VoiceModel {
  id: string;
  name: string;
  /** Bytes to download. */
  size: number;
  installed: boolean;
}

export interface VoiceStatus {
  /** Why it can't work on this computer. */
  unsupported: string | null;
  engineInstalled: boolean;
  /** The engine there is does without the graphics card. */
  onCpu: boolean;
  /** The builds of the engine, each with the model that goes with it here. None on a Mac. */
  variants: (BuildVariant & { model: string })[];
  models: VoiceModel[];
  /** The id of the model that suits this computer. */
  recommended: string;
  /** The id of the model that listens. */
  model: string | null;
  ready: boolean;
  settings: VoiceSettings;
}

export interface Microphone {
  id: string;
  name: string;
  isDefault: boolean;
}

/** `preparing`: it listens already, while its engine starts. */
export type VoiceStage = "preparing" | "listening" | "finishing";

export type VoiceEvent = { session: string } & (
  | { type: "pulse"; stage: VoiceStage; level: number; deaf: boolean }
  | { type: "text"; settled: string; live: string }
  | { type: "over"; text: string; error: string | null }
);
