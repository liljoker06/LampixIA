import { create } from "zustand";
import { i18n } from "../i18n";
import { api } from "./api";
import { runningFor, startTask, useEngines } from "./engines";
import { useHub } from "./hub";
import { sameModel, useApp } from "./store";
import type { CatalogHit, LocalModel, ModelRef, Trial, TrialCandidate, TrialVerdict } from "./types";

/** The endpoint of the built-in server while it holds a model that writes. */
const BUILT_IN = "djinio";

/** Models tested on this computer, and what came out of it (`src-tauri/src/trial/`). */
interface TrialsState {
  trials: Trial[];
  /** The catalog, read once to suggest another model; `null` when there is none. */
  catalog: CatalogHit[] | null;

  load(): Promise<void>;
  start(candidate: TrialCandidate, name: string): Promise<void>;
  loadCatalog(): Promise<void>;
}

let catalogAsked = false;

export const useTrials = create<TrialsState>()((set) => ({
  trials: [],
  catalog: null,

  async load() {
    try {
      set({ trials: await api.trialsList() });
    } catch (error) {
      useApp.getState().notify(error);
    }
  },

  start(candidate, name) {
    return startTask("model-trial", trialSubject(candidate), i18n().t("trial.testing", { name }), () =>
      api.trialStart(candidate),
    );
  },

  async loadCatalog() {
    if (catalogAsked) return;
    catalogAsked = true;
    const { context, device } = useHub.getState();
    try {
      set({ catalog: (await api.hubCatalog(context, device))?.models ?? null });
    } catch {
      // Without a catalog, the card just suggests nothing.
      catalogAsked = false;
    }
  },
}));

/** Task subject of a test, as the backend writes it (`trial/mod.rs`). */
const trialSubject = (candidate: TrialCandidate) =>
  candidate.kind === "library"
    ? `trial:${BUILT_IN}:${candidate.modelId}`
    : `trial:${candidate.model.endpointId}:${candidate.model.model}`;

export const useTrialTask = (candidate: TrialCandidate) =>
  useEngines((s) => runningFor(s.tasks, trialSubject(candidate)));

/** One test at a time: they would measure each other. */
export const useTesting = () => useEngines((s) => s.tasks.some((t) => t.kind === "model-trial" && t.state === "running"));

/** The last test of a model, as the model picker names it. */
export const trialOf = (trials: Trial[], model: ModelRef | null) =>
  // Two library models may share a name: the last one tested is the one most likely loaded.
  model ? trials.filter((trial) => sameModel(trial.model, model)).at(-1) : undefined;

/** The test showed that this model can't work on files. */
export const uselessOnFiles = (verdict: TrialVerdict | undefined) => verdict === "talks" || verdict === "fails";

/** The settings a library model is tested with: those it is loaded with, else those of the hub, as far as it goes. */
export function libraryCandidate(model: LocalModel): TrialCandidate {
  const { server } = useEngines.getState();
  if (server?.modelId === model.id) {
    return { kind: "library", modelId: model.id, device: server.device, context: server.context };
  }
  const { device, context } = useHub.getState();
  return { kind: "library", modelId: model.id, device, context: Math.min(context, model.meta?.contextLength ?? context) };
}

/** A model to try instead of one that did not do well. */
export type Better =
  /** Already here, and its test went well. */
  | { kind: "installed"; name: string }
  | { kind: "catalog"; repoId: string; name: string; size: number | null };

/** On a computer without a graphics card, larger models write too slowly. */
const CPU_LIMIT = 5e9;

export function better(trial: Trial, trials: Trial[], catalog: CatalogHit[] | null, installed: LocalModel[]): Better | null {
  const good = trials
    .filter((t) => t.verdict === "works" && t !== trial)
    .sort((a, b) => (b.pace ?? 0) - (a.pace ?? 0))[0];
  if (good) return { kind: "installed", name: good.model.model };

  const here = new Set(installed.map((model) => model.repo.toLowerCase()));
  const tested = installed.find((model) => model.id === trial.modelId);
  const sizeOf = (hit: CatalogHit) => hit.size ?? Infinity;
  const able = (catalog ?? []).filter(
    ({ capabilities, fit, model, size }) =>
      capabilities.tools &&
      fit &&
      ["gpu", "hybrid", "cpu"].includes(fit.verdict) &&
      !here.has(model.id.toLowerCase()) &&
      // A model as heavy as one that is too slow would be as slow.
      (trial.verdict !== "tooSlow" || !tested || (size ?? Infinity) < tested.size),
  );
  const onGpu = able.filter((hit) => hit.fit?.verdict === "gpu");
  const light = able.filter((hit) => sizeOf(hit) <= CPU_LIMIT);
  const pool = onGpu.length > 0 ? onGpu : light;
  const coders = pool.filter((hit) => hit.uses.includes("coding"));
  // The largest that runs well: size is what small models lack most.
  const best = (coders.length > 0 ? coders : pool).sort((a, b) => sizeOf(b) - sizeOf(a))[0];
  return best ? { kind: "catalog", repoId: best.model.id, name: best.model.name, size: best.size } : null;
}
