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
  | { type: "progress"; threadId: string; messageId: string; content: string; reasoning: string }
  | { type: "messageDone"; threadId: string; message: Message }
  | { type: "updated"; thread: ThreadSummary };
