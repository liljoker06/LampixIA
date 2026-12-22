import { create } from "zustand";
import { backendLanguage, useI18n } from "../i18n";
import { api, onKnowledgeEvent } from "./api";
import { errorText } from "./format";
import type { KnowledgeSettings, KnowledgeStatus, ModelCapabilities } from "./types";

/** Task subject of a download of the versions table, as the backend writes it (`knowledge.rs`). */
export const KNOWLEDGE_SUBJECT = "knowledge";

/**
 * The software versions table models check before stating a version (downloaded from Settings,
 * then kept up to date by the backend), and what the curated catalog says each model can do.
 */
interface KnowledgeState {
  /** `null` until read from the backend. */
  status: KnowledgeStatus | null;
  loading: boolean;
  /** Why reading the status failed (shown in Settings, never as a toast). */
  loadError: string | null;
  /** A manual "Check for update" is running. */
  checking: boolean;
  /** The last manual check found nothing newer. */
  upToDate: boolean;
  /** Models of the catalog kept on this computer, with what they can do. */
  capabilities: ModelCapabilities[];

  /** Once at startup: listens to the backend's changes and reads the catalog's capabilities. */
  init(): Promise<void>;
  /** `refresh`: read the manifest too (for the download size, or a newer table), if automatic
   *  updates are on. */
  load(refresh?: boolean): Promise<void>;
  /** Starts the download in the tasks tray; throws the backend's reason. */
  install(): Promise<void>;
  /** Reads the manifest and downloads a newer table, if any; throws the backend's reason. */
  update(): Promise<void>;
  remove(): Promise<void>;
  setSettings(change: Partial<KnowledgeSettings>): Promise<void>;
  loadCapabilities(): Promise<void>;
}

let started = false;
let loadSeq = 0;
/** Called when a newer catalog arrives, by the hub (which owns the recommendations). */
let catalogListener: (() => void) | null = null;

export function onCatalogChange(listener: () => void) {
  catalogListener = listener;
}

export const useKnowledge = create<KnowledgeState>()((set, get) => ({
  status: null,
  loading: false,
  loadError: null,
  checking: false,
  upToDate: false,
  capabilities: [],

  async init() {
    if (started) return; // StrictMode runs effects twice in dev
    started = true;
    try {
      await onKnowledgeEvent((event) => {
        if (event.type === "catalog") {
          void get().loadCapabilities();
          catalogListener?.();
        } else {
          void get().load();
        }
      });
    } catch {
      // Without the listener, Settings reads the status when it opens: nothing is lost.
    }
    await get().loadCapabilities();
  },

  async load(refresh = false) {
    const seq = ++loadSeq;
    set({ loading: true });
    try {
      const status = await api.knowledgeStatus(refresh);
      if (seq === loadSeq) set({ status, loadError: null });
    } catch (error) {
      if (seq === loadSeq) set({ loadError: errorText(error) });
    } finally {
      if (seq === loadSeq) set({ loading: false });
    }
  },

  async install() {
    set({ upToDate: false });
    await api.knowledgeInstall();
    void get().load();
  },

  async update() {
    set({ checking: true, upToDate: false });
    try {
      const task = await api.knowledgeUpdate();
      set({ upToDate: task === null });
    } finally {
      set({ checking: false });
      void get().load();
    }
  },

  async remove() {
    await api.knowledgeRemove();
    set({ upToDate: false });
    await get().load();
  },

  async setSettings(change) {
    const status = get().status;
    if (!status) return;
    const next = { autoUpdate: status.autoUpdate, enabled: status.enabled, ...change };
    set({ status: { ...status, ...next } });
    try {
      await api.knowledgeSetSettings(next);
    } catch (error) {
      set((s) => ({ status: s.status && { ...s.status, autoUpdate: status.autoUpdate, enabled: status.enabled } }));
      throw error;
    } finally {
      // Turned back on without a table: its download size can be shown again.
      void get().load(change.autoUpdate === true && !status.installed);
    }
  },

  async loadCapabilities() {
    try {
      set({ capabilities: await api.catalogCapabilities() });
    } catch {
      // No hint in the model picker: nothing else depends on it.
    }
  },
}));

/**
 * The catalog entry of a model as the picker names it: the built-in server's alias
 * ("Qwen3-8B-GGUF:Q4_K_M"), Ollama's name ("hf.co/unsloth/Qwen3-8B-GGUF:Q4_K_M") or a repository.
 * `undefined` when it isn't in the catalog, or the name doesn't say which one it is.
 */
export function capabilitiesOf(capabilities: ModelCapabilities[], name: string): ModelCapabilities | undefined {
  const bare = name
    .trim()
    .replace(/^hf\.co\//i, "")
    .replace(/:[^:/]*$/, "")
    .toLowerCase();
  if (!bare) return undefined;
  if (bare.includes("/")) return capabilities.find((c) => c.id.toLowerCase() === bare);
  return capabilities.find((c) => c.id.toLowerCase().split("/").pop() === bare);
}

// Check errors are written by the backend in the language of the moment: read them again when the
// language changes, so Settings never mixes two languages.
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang) return;
  const { status, loadError } = useKnowledge.getState();
  if (!status?.checkError && !loadError) return;
  void backendLanguage().then(() => useKnowledge.getState().load(!!status?.checkError));
});
