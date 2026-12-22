import { type StoreApi, type UseBoundStore, create } from "zustand";
import { backendLanguage, i18n, useI18n } from "../i18n";
import { api, onTaskEvent } from "./api";
import { errorText } from "./format";
import { useHub } from "./hub";
import { IMAGE_ENDPOINT } from "./picture";
import { chatWith, engineReady, engineSubject, useStart } from "./start";
import { useStorage } from "./storage";
import { useApp } from "./store";
import { libraryCandidate, useTrials } from "./trials";
import type {
  Device,
  LocalModel,
  LocalModels,
  RuntimeId,
  RuntimeStatus,
  RuntimeVariants,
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

/** The runtime that makes pictures. */
export const IMAGE_ENGINE: RuntimeId = "stable-diffusion-cpp";

/** The runtime that takes dictation. */
export const VOICE_ENGINE: RuntimeId = "whisper-cpp";

/** The runtimes in Djinio's own folder, installed by choosing one of their builds. The last one
 * is Homebrew's on a Mac: see `managed` in its status. */
const BUILT_IN: RuntimeId[] = ["llama-cpp", IMAGE_ENGINE, VOICE_ENGINE];
/** Those that come along with the first model that needs them. */
const BROUGHT: RuntimeId[] = [IMAGE_ENGINE, VOICE_ENGINE];
export const isBuiltIn = (id: RuntimeId) => BUILT_IN.includes(id);

/** Ollama's name for a GGUF pulled from Hugging Face. */
export const ollamaName = (repoId: string, quant: string) => `hf.co/${repoId}:${quant}`;

interface EnginesState {
  runtimes: RuntimeStatus[];
  runtimesLoading: boolean;
  runtimesError: string | null;
  /** The builds of the built-in runtimes, read when their card is shown. */
  variants: Partial<Record<RuntimeId, RuntimeVariants>>;
  variantsLoading: Partial<Record<RuntimeId, boolean>>;
  variantsError: Partial<Record<RuntimeId, string>>;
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
  loadVariants(id: RuntimeId): Promise<void>;
  refreshLocal(): Promise<void>;
  refreshServer(): Promise<void>;
  install(id: RuntimeId, variant?: string): Promise<void>;
  uninstall(id: RuntimeId): Promise<void>;
  update(id: RuntimeId): Promise<void>;
  start(id: RuntimeId): Promise<void>;
  stop(id: RuntimeId): Promise<void>;
  installModel(repoId: string, quant: string, target: Target): Promise<void>;
  /** Downloads what an installed model lacks: an image model to run, the others to read pictures. */
  completeModel(model: LocalModel): Promise<void>;
  deleteModel(target: Target, id: string): Promise<void>;
  load(modelId: string, device: Device, context: number): Promise<void>;
  unload(): Promise<void>;
  cancel(taskId: string): Promise<void>;
  clearFinished(): void;
}

let started = false;
let runtimesSeq = 0;
let localSeq = 0;
let runtimesRequest: Promise<void> | undefined;
let localRequest: Promise<void> | undefined;
const variantsSeq: Partial<Record<RuntimeId, number>> = {};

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
  // The test loads its model first: what is loaded changes on the way.
  if (task.kind === "model-trial" && task.progress?.message !== previous?.progress?.message) {
    void useEngines.getState().refreshServer();
  }
  if (isFinal(task) && !(previous && isFinal(previous))) finished(task);
}

/** Tells the user and refreshes what the task changed. */
function finished(task: Task) {
  const app = useApp.getState();
  const { t } = i18n();
  // What was just prepared for the first conversation needs no word of its own.
  const preparing = useStart.getState().preparing !== null;
  void useStart.getState().follow(task);
  const engine = task.kind === "runtime-install" && task.subject === engineSubject();
  if (task.state === "done" && !engine && task.kind !== "model-install") app.inform(t("tasks.done", { title: task.title }));
  if (task.state === "done" && engine && !preparing) engineReady(task.title);
  if (task.state === "error") app.notify(t("tasks.error", { title: task.title, error: task.error ?? t("tasks.failed") }));

  // The versions table changes no runtime or model: Settings reads it again on the backend's event.
  if (task.kind === "knowledge-update") return;
  const engines = useEngines.getState();
  // The room left changes with a download or a move, even a failed one.
  if (task.kind === "model-install" || task.kind === "models-move") void useStorage.getState().load();
  if (task.kind === "models-move") {
    void engines.refreshLocal();
  } else if (task.kind === "model-trial") {
    void useTrials.getState().load();
    void engines.refreshServer(); // the tested model stays loaded
    void app.discover();
  } else if (task.kind === "model-install") {
    void engines.refreshLocal().then(() => task.state === "done" && !preparing && offerModel(task));
    void engines.refreshServer(); // loaded again with what it reads pictures with
    void app.discover(); // a model pulled into Ollama shows up in the picker
    const brought = engines.runtimes.filter((r) => BROUGHT.includes(r.id) && !r.installed);
    if (brought.length > 0) void engines.refreshRuntimes();
    for (const { id } of brought) if (engines.variants[id]) void engines.loadVariants(id);
    refreshNeeds();
  } else {
    void engines.refreshRuntimes();
    for (const id of BUILT_IN) {
      if (task.subject === runtimeSubject(id) && engines.variants[id]) void engines.loadVariants(id);
    }
    refreshNeeds();
    void engines.refreshLocal(); // Ollama models appear or vanish with Ollama itself
    void app.discover();
  }
}

/** Says that a model is there, and what can be done with it at once: talk to it, or test it. */
function offerModel(task: Task) {
  const { inform } = useApp.getState();
  const { t } = i18n();
  const { local, runtimes } = useEngines.getState();
  const model = local?.djinio.find((m) => modelSubject(m.repo, m.quant, "djinio") === task.subject);
  if (!model || (model.kind !== "text" && model.kind !== "image") || (model.image && !model.image.family)) {
    return inform(t("tasks.done", { title: task.title }));
  }
  const name = (model.repo.split("/").pop() ?? model.repo).replace(/[-_.]gguf$/i, "");
  if (model.kind === "image") {
    return inform(t("chat.picturesReady", { name }), [{ label: t("chat.startPictures"), run: () => void chatWith(model) }]);
  }
  // It can't run yet: the start screen has the button for that.
  if (runtimes.find((r) => r.id === "llama-cpp")?.installed === false) {
    return inform(t("chat.modelNeedsEngine", { name }), [
      { label: t("chat.installRuntime"), run: () => void useEngines.getState().install("llama-cpp") },
    ]);
  }
  inform(t("chat.modelReady", { name }), [
    { label: t("chat.startChatting"), run: () => void chatWith(model) },
    {
      label: t("trial.test"),
      run: () => {
        useApp.getState().setView("runtimes");
        void useTrials.getState().start(libraryCandidate(model), name);
      },
    },
  ]);
}

/** The image model shown in the hub says which of its pieces are here: read it again when they change. */
function refreshNeeds() {
  if (useHub.getState().detail?.image) void useHub.getState().loadDetail();
}

/** Starts a background task and shows it at once, before its first event. */
export async function startTask(kind: TaskKind, subject: string, title: string, run: () => Promise<string>) {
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

/** The message box goes to the image model that is loaded. */
export function pickImages() {
  const { endpoints, setModel } = useApp.getState();
  const model = endpoints.find((e) => e.online && e.endpoint.id === IMAGE_ENDPOINT)?.models[0];
  if (model) setModel({ endpointId: IMAGE_ENDPOINT, model });
}

const runtimeName = (id: RuntimeId): string =>
  useEngines.getState().runtimes.find((r) => r.id === id)?.name ?? id;

// Annotated: the task helpers above read this store, which TypeScript cannot infer in a cycle.
export const useEngines: UseBoundStore<StoreApi<EnginesState>> = create<EnginesState>((set, get) => ({
  runtimes: [],
  runtimesLoading: false,
  runtimesError: null,
  variants: {},
  variantsLoading: {},
  variantsError: {},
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
    void useTrials.getState().load();
  },

  refreshRuntimes() {
    const seq = ++runtimesSeq;
    set({ runtimesLoading: true, runtimesError: null });
    const request = (async () => {
      try {
        const runtimes = await api.runtimesStatus();
        if (seq === runtimesSeq) set({ runtimes });
      } catch (error) {
        if (seq === runtimesSeq) set({ runtimesError: errorText(error) });
      } finally {
        if (seq === runtimesSeq) set({ runtimesLoading: false });
      }
      // A newer request took over: who waits for this one wants the list it brings.
      if (seq !== runtimesSeq) await runtimesRequest;
    })();
    runtimesRequest = request;
    return request;
  },

  async loadVariants(id) {
    const seq = (variantsSeq[id] ?? 0) + 1;
    variantsSeq[id] = seq;
    const latest = () => seq === variantsSeq[id];
    set((s) => ({
      variantsLoading: { ...s.variantsLoading, [id]: true },
      variantsError: { ...s.variantsError, [id]: undefined },
    }));
    try {
      const variants = await api.runtimeVariants(id);
      if (latest()) set((s) => ({ variants: { ...s.variants, [id]: variants } }));
    } catch (error) {
      if (latest()) set((s) => ({ variantsError: { ...s.variantsError, [id]: errorText(error) } }));
    } finally {
      if (latest()) set((s) => ({ variantsLoading: { ...s.variantsLoading, [id]: false } }));
    }
  },

  refreshLocal() {
    const seq = ++localSeq;
    set({ localLoading: true, localError: null });
    const request = (async () => {
      try {
        const local = await api.localModels();
        if (seq === localSeq) set({ local });
      } catch (error) {
        if (seq === localSeq) set({ localError: errorText(error) });
      } finally {
        if (seq === localSeq) set({ localLoading: false });
      }
      // A newer request took over: who waits for this one wants the list it brings.
      if (seq !== localSeq) await localRequest;
    })();
    localRequest = request;
    return request;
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
      if (isBuiltIn(id)) void get().refreshServer();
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

  completeModel(model) {
    const name = `${model.repo.split("/").pop() ?? model.repo} ${model.quant}`;
    const title = i18n().t("tasks.completing", { name });
    return startTask("model-install", modelSubject(model.repo, model.quant, "djinio"), title, () =>
      api.modelComplete(model.id),
    );
  },

  async deleteModel(target, id) {
    try {
      await api.modelDelete(target, id);
    } catch (error) {
      useApp.getState().notify(error);
    }
    await get().refreshLocal();
    if (target === "djinio" && get().server?.modelId === id) void get().refreshServer();
    void useTrials.getState().load();
    if (target === "ollama") void useApp.getState().discover();
    if (target === "djinio") refreshNeeds();
  },

  async load(modelId, device, context) {
    set({ loading: modelId });
    try {
      const server = await api.serverLoad(modelId, device, context);
      set({ server });
      const { inform, view } = useApp.getState();
      const { t } = i18n();
      const model = get().local?.djinio.find((m) => m.id === modelId);
      // From another page, the way to the message box is not obvious: a button leads there.
      if (view === "threads" || !model) inform(t("runtimes.modelLoaded", { name: server.alias }));
      else if (server.kind === "image") {
        inform(t("chat.picturesReady", { name: server.alias }), [{ label: t("chat.startPictures"), run: () => void chatWith(model) }]);
      } else {
        inform(t("chat.modelReady", { name: server.alias }), [{ label: t("chat.startChatting"), run: () => void chatWith(model) }]);
      }
    } catch (error) {
      useApp.getState().notify(error);
      void get().refreshServer();
    } finally {
      set({ loading: null });
      await useApp.getState().discover();
    }
    // An image model is loaded to be used now: the thread takes it, whatever writes elsewhere.
    if (get().server?.modelId === modelId && get().server?.kind === "image") pickImages();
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

// Runtime statuses and build notes are written by the backend in the language of the
// moment: fetch them again when the language changes, so the page never mixes two languages.
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang) return;
  void backendLanguage().then(() => {
    const engines = useEngines.getState();
    if (engines.runtimes.length > 0 || engines.runtimesError) void engines.refreshRuntimes();
    for (const id of BUILT_IN) {
      if (engines.variants[id] || engines.variantsError[id]) void engines.loadVariants(id);
    }
  });
});
