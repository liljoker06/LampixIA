import { create } from "zustand";
import { backendLanguage, useI18n } from "../i18n";
import { api } from "./api";
import { errorText } from "./format";
import type { Device, HardwareInfo, HubHit, HubModel, SortBy } from "./types";

/** Context sizes offered in the hub and when loading a model, in tokens. */
export const CONTEXTS = [4096, 8192, 16384, 32768, 131072];

const SETTINGS_KEY = "lampix.hub";
const SORTS: SortBy[] = ["trending", "downloads", "recent", "likes"];
const DEVICES: Device[] = ["auto", "gpu", "cpu"];

interface Settings {
  sort: SortBy;
  context: number;
  device: Device;
}

function loadSettings(): Settings {
  const fallback: Settings = { sort: "trending", context: 8192, device: "auto" };
  try {
    const saved = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "{}") as Partial<Settings>;
    return {
      sort: SORTS.includes(saved.sort as SortBy) ? (saved.sort as SortBy) : fallback.sort,
      context: CONTEXTS.includes(saved.context as number) ? (saved.context as number) : fallback.context,
      device: DEVICES.includes(saved.device as Device) ? (saved.device as Device) : fallback.device,
    };
  } catch {
    return fallback;
  }
}

function saveSettings({ sort, context, device }: Settings) {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify({ sort, context, device }));
  } catch {
    // Private mode or full storage: the settings just do not persist.
  }
}

interface HubState extends Settings {
  hardware: HardwareInfo | null;
  hardwareLoading: boolean;
  hardwareError: string | null;

  text: string;
  hits: HubHit[];
  searching: boolean;
  searchError: string | null;
  /** At least one search has answered, so an empty list means "no result". */
  searched: boolean;

  /** Repository shown in the detail panel. */
  openId: string | null;
  detail: HubModel | null;
  detailLoading: boolean;
  detailError: string | null;

  loadHardware(refresh?: boolean): Promise<void>;
  setText(text: string): void;
  setSort(sort: SortBy): void;
  setContext(context: number): void;
  setDevice(device: Device): void;
  search(): Promise<void>;
  open(repoId: string | null): void;
  loadDetail(): Promise<void>;
}

// Only the latest request of each kind may write its answer: typing fast or switching
// models sends several, and they can come back in any order.
let searchSeq = 0;
let detailSeq = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let hardwareRequest: Promise<void> | null = null;

export const useHub = create<HubState>((set, get) => ({
  ...loadSettings(),
  hardware: null,
  hardwareLoading: false,
  hardwareError: null,
  text: "",
  hits: [],
  searching: false,
  searchError: null,
  searched: false,
  openId: null,
  detail: null,
  detailLoading: false,
  detailError: null,

  loadHardware(refresh = false) {
    if (hardwareRequest && !refresh) return hardwareRequest;
    hardwareRequest = (async () => {
      set({ hardwareLoading: true, hardwareError: null });
      try {
        set({ hardware: await api.hardwareInfo(refresh) });
      } catch (error) {
        set({ hardwareError: errorText(error) });
      } finally {
        set({ hardwareLoading: false });
        hardwareRequest = null;
      }
    })();
    return hardwareRequest;
  },

  setText(text) {
    set({ text });
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void get().search(), 350);
  },

  setSort(sort) {
    set({ sort });
    saveSettings(get());
    void get().search();
  },

  setContext(context) {
    set({ context });
    saveSettings(get());
    void get().search();
    void get().loadDetail();
  },

  setDevice(device) {
    set({ device });
    saveSettings(get());
    void get().search();
    void get().loadDetail();
  },

  async search() {
    clearTimeout(searchTimer);
    const { text, sort, context, device } = get();
    const seq = ++searchSeq;
    set({ searching: true, searchError: null });
    try {
      const hits = await api.hubSearch(text.trim(), sort, context, device);
      if (seq === searchSeq) set({ hits, searched: true });
    } catch (error) {
      if (seq === searchSeq) set({ hits: [], searched: true, searchError: errorText(error) });
    } finally {
      if (seq === searchSeq) set({ searching: false });
    }
  },

  open(repoId) {
    const current = get().detail?.detail.summary.id;
    set({
      openId: repoId,
      detail: repoId && repoId === current ? get().detail : null,
      detailError: null,
    });
    if (repoId) void get().loadDetail();
    else detailSeq += 1; // drop the answer still on its way
  },

  async loadDetail() {
    const { openId, context, device } = get();
    if (!openId) return;
    const seq = ++detailSeq;
    set({ detailLoading: true, detailError: null });
    try {
      const detail = await api.hubModel(openId, context, device);
      if (seq === detailSeq) set({ detail });
    } catch (error) {
      if (seq === detailSeq) set({ detailError: errorText(error) });
    } finally {
      if (seq === detailSeq) set({ detailLoading: false });
    }
  },
}));

// Errors are written by the backend in the language active when they were fetched:
// ask again in the new language, so the screen does not mix two. Results carry no
// such text.
useI18n.subscribe((state, previous) => {
  if (state.lang === previous.lang) return;
  void backendLanguage().then(() => {
    const hub = useHub.getState();
    if (hub.searchError) void hub.search();
    if (hub.detailError) void hub.loadDetail();
    if (hub.hardwareError) void hub.loadHardware();
  });
});
