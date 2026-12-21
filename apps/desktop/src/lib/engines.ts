import { type StoreApi, type UseBoundStore, create } from "zustand";
import { backendLanguage, i18n, useI18n } from "../i18n";
import { api, onTaskEvent } from "./api";
import { errorText } from "./format";
import { useStorage } from "./storage";
import { useApp } from "./store";
import type {
  Device,
  LlamaVariants,
  LocalModels,
  RuntimeId,
  RuntimeStatus,
  ServerInfo,
  Target,
  Task,
  TaskKind,
} from "./types";

const FINAL = new Set(["done", "error", "cancelled"]);
/** Finished tasks kept in the tray. */
const KEEP_FINISHED = 12;

export const isFinal = (task: Task) => FINAL.has(task.state);

/** The task working on a runtime or a model, if one is running. */
export const runningFor = (tasks: Task[], subject: string) =>
  tasks.find((t) => t.state === "running" && t.subject === subject);

/** Task subject of a runtime operation, as the backend writes it (`models.rs`). */
export const runtimeSubject = (id: RuntimeId) => `runtime:${id}`;

/** Task subject of a model download, as the backend writes it (`models.rs`). */
export const modelSubject = (repoId: string, quant: string, target: Target) => `model:${target}:${repoId}:${quant}`;

/** Ollama's name for a GGUF pulled from Hugging Face. */
export const ollamaName = (repoId: string, quant: string) => `hf.co/${repoId}:${quant}`;

interface EnginesState {
  runtimes: RuntimeStatus[];
  runtimesLoading: boolean;
  runtimesError: string | null;
  llama: LlamaVariants | null;
  llamaLoading: boolean;
  llamaError: string | null;
  local: LocalModels | null;
  localLoading: boolean;
  localError: string | null;
  server: ServerInfo | null;
  /** Id of the model being loaded into the built-in server. */
  loading: string | null;
  /** Start or stop requests in flight, per runtime. */
  pending: Partial<Record<RuntimeId, "start" | "stop">>;
  /** Running tasks first, then the latest finished ones. */
  tasks: Task[];

  init(): Promise<void>;
  refreshRuntimes(): Promise<void>;
  loadVariants(): Promise<void>;
  refreshLocal(): Promise<void>;
  refreshServer(): Promise<void>;
  install(id: RuntimeId, variant?: string): Promise<void>;
  uninstall(id: RuntimeId): Promise<void>;
  update(id: RuntimeId): Promise<void>;
  start(id: RuntimeId): Promise<void>;
  stop(id: RuntimeId): Promise<void>;
  installModel(repoId: string, quant: string, target: Target): Promise<void>;
  deleteModel(target: Target, id: string): Promise<void>;
  load(modelId: string, device: Device, context: number): Promise<void>;
  unload(): Promise<void>;
  cancel(taskId: string): Promise<void>;
  clearFinished(): void;
}

let started = false;
let runtimesSeq = 0;
let localSeq = 0;
let llamaSeq = 0;

function sortTasks(tasks: Task[]): Task[] {
  const running = tasks.filter((t) => !isFinal(t)).sort((a, b) => b.startedAt - a.startedAt);
  const finished = tasks
    .filter(isFinal)
    .sort((a, b) => (b.finishedAt ?? b.startedAt) - (a.finishedAt ?? a.startedAt))
    .slice(0, KEEP_FINISHED);
  return [...running, ...finished];
}

function upsertTask(tasks: Task[], task: Task): Task[] {
  return sortTasks([task, ...tasks.filter((t) => t.id !== task.id)]);
}

function handleTask(task: Task) {
  const previous = useEngines.getState().tasks.find((t) => t.id === task.id);
  // A progress event may arrive after the final one: the final state wins.
  if (previous && isFinal(previous) && !isFinal(task)) return;
  useEngines.setState((s) => ({ tasks: upsertTask(s.tasks, task) }));
  if (isFinal(task) && !(previous && isFinal(previous))) finished(task);
}

/** Tells the user and refreshes what the task changed. */
function finished(task: Task) {
  const app = useApp.getState();
  const { t } = i18n();
  if (task.state === "done") app.inform(t("tasks.done", { title: task.title }));
  if (task.state === "error") app.notify(t("tasks.error", { title: task.title, error: task.error ?? t("tasks.failed") }));

  // The versions table changes no runtime or model: Settings reads it again on the backend's event.
  if (task.kind === "knowledge-update") return;
  const engines = useEngines.getState();
  // The room left changes with a download or a move, even a failed one.
  if (task.kind === "model-install" || task.kind === "models-move") void useStorage.getState().load();
  if (task.kind === "models-move") {
    void engines.refreshLocal();
  } else if (task.kind === "model-install") {
    void engines.refreshLocal();
    void app.discover(); // a model pulled into Ollama shows up in the picker
  } else {
    void engines.refreshRuntimes();
    if (task.subject === runtimeSubject("llama-cpp")) void engines.loadVariants();
    void engines.refreshLocal(); // Ollama models appear or vanish with Ollama itself
    void app.discover();
  }
}

/** Starts a background task and shows it at once, before its first event. */
async function startTask(kind: TaskKind, subject: string, title: string, run: () => Promise<string>) {
  try {
    const id = await run();
    useEngines.setState((s) =>
      s.tasks.some((t) => t.id === id)
        ? {}
        : {
            tasks: upsertTask(s.tasks, {
              id,
              kind,
              title,
              subject,
              state: "running",
              progress: null,
              error: null,
              startedAt: Date.now(),
              finishedAt: null,
            }),
          },
    );
  } catch (error) {
    useApp.getState().notify(error);
  }
}

const runtimeName = (id: RuntimeId): string =>
  useEngines.getState().runtimes.find((r) => r.id === id)?.name ?? id;

// Annotated: the task helpers above read this store, which TypeScript cannot infer in a cycle.
export const useEngines: UseBoundStore<StoreApi<EnginesState>> = create<EnginesState>((set, get) => ({
  runtimes: [],
  runtimesLoading: false,
  runtimesError: null,
  llama: null,
  llamaLoading: false,
  llamaError: null,
  local: null,
  localLoading: false,
  localError: null,
  server: null,
  loading: null,
  pending: {},
  tasks: [],

  async init() {
    if (started) return; // StrictMode runs effects twice in dev
    started = true;
    try {
      await onTaskEvent(handleTask); // before the list, so nothing is missed
      const tasks = await api.tasksList();
      set((s) => {
        let merged = s.tasks;
        for (const task of tasks) {
          const known = merged.find((t) => t.id === task.id);
          if (!known || (!isFinal(known) && isFinal(task))) merged = upsertTask(merged, task);
        }
        return { tasks: merged };
      });
    } catch (error) {
      useApp.getState().notify(error);
    }
    void get().refreshServer();
  },

  async refreshRuntimes() {
    const seq = ++runtimesSeq;
    set({ runtimesLoading: true, runtimesError: null });
    try {
      const runtimes = await api.runtimesStatus();
      if (seq === runtimesSeq) set({ runtimes });
    } catch (error) {
      if (seq === runtimesSeq) set({ runtimesError: errorText(error) });
    } finally {
      if (seq === runtimesSeq) set({ runtimesLoading: false });
    }
  },

  async loadVariants() {
    const seq = ++llamaSeq;
    set({ llamaLoading: true, llamaError: null });
    try {
      const llama = await api.llamaVariants();
      if (seq === llamaSeq) set({ llama });
    } catch (error) {
      if (seq === llamaSeq) set({ llamaError: errorText(error) });
    } finally {
      if (seq === llamaSeq) set({ llamaLoading: false });
    }
  },

  async refreshLocal() {
    const seq = ++localSeq;
    set({ localLoading: true, localError: null });
    try {
      const local = await api.localModels();
      if (seq === localSeq) set({ local });
    } catch (error) {
      if (seq === localSeq) set({ localError: errorText(error) });
    } finally {
      if (seq === localSeq) set({ localLoading: false });
    }
  },

  async refreshServer() {
    try {
      set({ server: await api.serverStatus() });
    } catch (error) {
      useApp.getState().notify(error);
    }
  },

  install(id, variant) {
    const title = i18n().t("tasks.installing", { name: runtimeName(id) });
    return startTask("runtime-install", runtimeSubject(id), title, () => api.runtimeInstall(id, variant));
  },

  uninstall(id) {
    const title = i18n().t("tasks.uninstalling", { name: runtimeName(id) });
    return startTask("runtime-uninstall", runtimeSubject(id), title, () => api.runtimeUninstall(id));
  },

  update(id) {
    const title = i18n().t("tasks.updating", { name: runtimeName(id) });
    return startTask("runtime-update", runtimeSubject(id), title, () => api.runtimeUpdate(id));
  },

  async start(id) {
    set((s) => ({ pending: { ...s.pending, [id]: "start" } }));
    try {
      await api.runtimeStart(id);
    } catch (error) {
      useApp.getState().notify(error);
    } finally {
      set((s) => ({ pending: { ...s.pending, [id]: undefined } }));
      await get().refreshRuntimes();
      void get().refreshLocal();
      void useApp.getState().discover();
    }
  },

  async stop(id) {
    set((s) => ({ pending: { ...s.pending, [id]: "stop" } }));
    try {
      await api.runtimeStop(id);
    } catch (error) {
      useApp.getState().notify(error);
    } finally {
      set((s) => ({ pending: { ...s.pending, [id]: undefined } }));
      await get().refreshRuntimes();
      void get().refreshLocal();
      void useApp.getState().discover();
    }
  },

  installModel(repoId, quant, target) {
    const where = target === "ollama" ? "Ollama" : "Djinio";
    const name = repoId.split("/").pop() ?? repoId;
    return startTask("model-install", modelSubject(repoId, quant, target), `${name} ${quant} → ${where}`, () =>
      api.modelInstall(repoId, quant, target),
    );
  },

  async deleteModel(target, id) {
    try {
      await api.modelDelete(target, id);
    } catch (error) {
      useApp.getState().notify(error);
    }
    await get().refreshLocal();
    if (target === "lampix" && get().server?.modelId === id) void get().refreshServer();
    if (target === "ollama") void useApp.getState().discover();
  },

  async load(modelId, device, context) {
    set({ loading: modelId });
    try {
      const server = await api.serverLoad(modelId, device, context);
      set({ server });
      useApp.getState().inform(i18n().t("runtimes.modelLoaded", { name: server.alias }));
    } catch (error) {
      useApp.getState().notify(error);
      void get().refreshServer();
    } finally {
      set({ loading: null });
      void useApp.getState().discover();
    }
  },

  async unload() {
    try {
      await api.serverUnload();
      set({ server: null });
    } catch (error) {
      useApp.getState().notify(error);
      void get().refreshServer();
    } finally {
      void useApp.getState().discover();
    }
  },

  async cancel(taskId) {
    try {
      await api.taskCancel(taskId);
    } catch (error) {
      useApp.getState().notify(error);
    }
  },

  clearFinished() {
    set((s) => ({ tasks: s.tasks.filter((t) => !isFinal(t)) }));
  },
}));

// Runtime statuses and llama.cpp build notes are written by the backend in the language of the
// moment: fetch them again when the language changes, so the page never mixes two languages.
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang) return;
  void backendLanguage().then(() => {
    const engines = useEngines.getState();
    if (engines.runtimes.length > 0 || engines.runtimesError) void engines.refreshRuntimes();
    if (engines.llama || engines.llamaError) void engines.loadVariants();
  });
});
