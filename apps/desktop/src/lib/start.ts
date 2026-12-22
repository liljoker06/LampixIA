import { create } from "zustand";
import { i18n } from "../i18n";
import { modelSubject, pickImages, runningFor, runtimeSubject, useEngines } from "./engines";
import { CONTEXTS, useHub } from "./hub";
import { useApp } from "./store";
import type { HardwareInfo, LocalModel, Task } from "./types";

/** From an app just installed to the first answer, and from a model downloaded to a conversation. */

/** A model to begin with, whose size is known before anything is asked of the network. */
export interface Starter {
  repoId: string;
  name: string;
  quant: string;
  /** With the file it reads pictures with, in bytes. */
  size: number;
}

/** They come from the project's catalog (`mlops/catalog.yml`): they chat, use tools and read pictures. */
const LARGE: Starter = { repoId: "unsloth/Qwen3.5-9B-GGUF", name: "Qwen3.5 9B", quant: "Q4_K_M", size: 6_598_688_544 };
const MEDIUM: Starter = { repoId: "unsloth/Qwen3.5-4B-GGUF", name: "Qwen3.5 4B", quant: "Q4_K_M", size: 3_413_361_504 };
const SMALL: Starter = { repoId: "unsloth/Qwen3.5-2B-GGUF", name: "Qwen3.5 2B", quant: "Q4_K_M", size: 1_949_063_104 };

/** The one that suits this computer: quick answers first, larger models can come later. */
export function starterFor({ usableGpu, usableRam }: Pick<HardwareInfo, "usableGpu" | "usableRam">): Starter {
  if (usableGpu >= 9e9) return LARGE;
  return usableGpu >= 5e9 || usableRam >= 8e9 ? MEDIUM : SMALL;
}

interface StartState {
  /** What is being prepared, from the click to the model loaded. */
  preparing: Starter | null;
  /** Downloads the runtime and the model together, then loads it. */
  prepare(starter: Starter): Promise<void>;
  /** A task ended: goes on, or stops there. */
  follow(task: Task): Promise<void>;
}

/** A function: `engines.ts` reads this file too, and may not be ready when it loads. */
export const engineSubject = () => runtimeSubject("llama-cpp");
export const starterSubject = (starter: Starter) => modelSubject(starter.repoId, starter.quant, "djinio");

const installed = (starter: Starter) =>
  useEngines.getState().local?.djinio.find((m) => modelSubject(m.repo, m.quant, "djinio") === starterSubject(starter));

export const useStart = create<StartState>()((set, get) => ({
  preparing: null,

  async prepare(starter) {
    if (get().preparing) return;
    set({ preparing: starter });
    const engines = useEngines.getState();
    await Promise.all([engines.refreshRuntimes(), engines.refreshLocal()]);
    const { runtimes, tasks, install, installModel } = useEngines.getState();
    const engine = runtimes.find((r) => r.id === "llama-cpp");
    const starts: Promise<void>[] = [];
    if (!engine?.installed && !runningFor(tasks, engineSubject())) starts.push(install("llama-cpp"));
    if (!installed(starter) && !runningFor(tasks, starterSubject(starter))) {
      starts.push(installModel(starter.repoId, starter.quant, "djinio"));
    }
    await Promise.all(starts);
    await goOn(starter);
  },

  async follow(task) {
    const starter = get().preparing;
    if (!starter || (task.subject !== engineSubject() && task.subject !== starterSubject(starter))) return;
    // The toast says why; what is already here stays, and the button takes it up again.
    if (task.state !== "done") return set({ preparing: null });
    const engines = useEngines.getState();
    await Promise.all([engines.refreshRuntimes(), engines.refreshLocal()]);
    await goOn(starter);
  },
}));

/** Loads the model once nothing is missing; gives up when something is, and nothing is on its way. */
async function goOn(starter: Starter) {
  // Both downloads may end together: only one of them loads the model.
  if (useStart.getState().preparing !== starter) return;
  const { runtimes, tasks } = useEngines.getState();
  if (runningFor(tasks, engineSubject()) || runningFor(tasks, starterSubject(starter))) return;
  useStart.setState({ preparing: null });
  const model = installed(starter);
  if (!model || !runtimes.find((r) => r.id === "llama-cpp")?.installed) return;
  await loadModel(model);
  choose(model);
}

/** Loads a model with the hub's settings, with a context it supports. */
export function loadModel(model: LocalModel): Promise<void> {
  const { device, context } = useHub.getState();
  const max = model.meta?.contextLength ?? null;
  const fitting = CONTEXTS.filter((size) => max === null || size <= max);
  return useEngines.getState().load(model.id, device, fitting.includes(context) ? context : (fitting.at(-1) ?? 4096));
}

/** The message box goes to this model, if it is the one loaded. */
function choose(model: LocalModel) {
  const { server } = useEngines.getState();
  if (server?.modelId !== model.id) return;
  if (server.kind === "image") pickImages();
  else useApp.getState().setModel({ endpointId: "djinio", model: server.alias });
}

/** A new conversation with this model, loaded if it isn't. */
export async function chatWith(model: LocalModel) {
  useApp.getState().newDraft();
  if (useEngines.getState().server?.modelId !== model.id) await loadModel(model);
  choose(model);
}

/** Says that the runtime is there, and what comes next when no model is. */
export function engineReady(title: string) {
  const { inform, setView } = useApp.getState();
  const { t } = i18n();
  const models = useEngines.getState().local?.djinio.some((m) => m.kind === "text" || m.kind === "image");
  if (models !== false) return inform(t("tasks.done", { title }));
  inform(t("chat.engineReady"), [{ label: t("chat.browseModels"), run: () => setView("hub") }]);
}
