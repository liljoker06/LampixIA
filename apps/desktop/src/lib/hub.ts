import { create } from "zustand";
import { backendLanguage, useI18n } from "../i18n";
import { api } from "./api";
import { useFavorites } from "./favorites";
import { errorText } from "./format";
import { onCatalogChange, useKnowledge } from "./knowledge";
import type { CatalogView, Device, HardwareInfo, HubHit, HubKind, HubModel, HubNext, SortBy } from "./types";

/** Context sizes offered in the hub and when loading a model, in tokens. */
export const CONTEXTS = [4096, 8192, 16384, 32768, 131072];

const SETTINGS_KEY = "djinio.hub";
const SORTS: SortBy[] = ["trending", "downloads", "recent", "likes"];
const DEVICES: Device[] = ["auto", "gpu", "cpu"];

/** The project's curated catalog ("Recommended"), or live search on Hugging Face. */
export type HubMode = "recommended" | "live";

interface Settings {
  sort: SortBy;
  context: number;
  device: Device;
  mode: HubMode;
}

function loadSettings(): Settings {
  const fallback: Settings = { sort: "trending", context: 8192, device: "auto", mode: "recommended" };
  try {
    const saved = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "{}") as Partial<Settings>;
    return {
      sort: SORTS.includes(saved.sort as SortBy) ? (saved.sort as SortBy) : fallback.sort,
      context: CONTEXTS.includes(saved.context as number) ? (saved.context as number) : fallback.context,
      device: DEVICES.includes(saved.device as Device) ? (saved.device as Device) : fallback.device,
      mode: saved.mode === "live" ? "live" : fallback.mode,
    };
  } catch {
    return fallback;
  }
}

function saveSettings({ sort, context, device, mode }: Settings) {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify({ sort, context, device, mode }));
  } catch {
    // Private mode or full storage: the settings just do not persist.
  }
}

interface HubState extends Settings {
  hardware: HardwareInfo | null;
  hardwareLoading: boolean;
  hardwareError: string | null;

  /** Models that write, or that make pictures (live search only). */
  kind: HubKind;
  /** The user's favorites show, of both kinds, instead of the hub. */
  favorites: boolean;
  text: string;
  hits: HubHit[];
  /** How many models matched that Djinio can't run. */
  hidden: number;
  /** How many were left out because they are made for adults (when nothing is searched for). */
  adult: number;
  searching: boolean;
  searchError: string | null;
  /** Where the next page starts; `null` when everything is shown. */
  next: HubNext | null;
  loadingMore: boolean;
  /** Why the next page didn't come: what is shown stays. */
  moreError: string | null;
  /** How many pages in a row had nothing to show: after a few, the next one waits for a click. */
  barren: number;
  /** At least one search has answered, so an empty list means "no result". */
  searched: boolean;

  /** The curated catalog, with what runs here; `null` until read, or when there is none. */
  catalog: CatalogView | null;
  /** "unavailable": never downloaded and out of reach, so the hub shows live search instead. */
  catalogState: "idle" | "loading" | "ready" | "unavailable";
  /** Recommended models shown for one use only ("coding"…); `null` for all. */
  use: string | null;

  /** Repository shown in the detail panel. */
  openId: string | null;
  detail: HubModel | null;
  detailLoading: boolean;
  detailError: string | null;

  loadHardware(refresh?: boolean): Promise<void>;
  setKind(kind: HubKind): void;
  showFavorites(): void;
  setText(text: string): void;
  setSort(sort: SortBy): void;
  setContext(context: number): void;
  setDevice(device: Device): void;
  setMode(mode: HubMode): void;
  setUse(use: string | null): void;
  loadCatalog(): Promise<void>;
  search(): Promise<void>;
  /** Adds the next page to the results. */
  loadMore(): Promise<void>;
  open(repoId: string | null): void;
  loadDetail(): Promise<void>;
}

// Only the latest request of each kind may write its answer: typing fast or switching
// models sends several, and they can come back in any order.
let searchSeq = 0;
let detailSeq = 0;
let catalogSeq = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let hardwareRequest: Promise<void> | null = null;
/** Live results no longer match the kind, text, context or hardware: search again when shown. */
let liveStale = true;

/** Whether the hub shows the recommendations: chosen, and a catalog is at hand (it only lists text models). */
export const showsRecommended = (s: Pick<HubState, "kind" | "mode" | "catalogState">) =>
  s.kind === "text" && s.mode === "recommended" && s.catalogState !== "unavailable";

export const useHub = create<HubState>((set, get) => ({
  ...loadSettings(),
  hardware: null,
  hardwareLoading: false,
  hardwareError: null,
  kind: "text",
  favorites: false,
  text: "",
  hits: [],
  hidden: 0,
  adult: 0,
  next: null,
  loadingMore: false,
  moreError: null,
  barren: 0,
  searching: false,
  searchError: null,
  searched: false,
  catalog: null,
  catalogState: "idle",
  use: null,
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

  setKind(kind) {
    set({ favorites: false });
    if (kind === get().kind) {
      if (!showsRecommended(get()) && liveStale) void get().search();
      return;
    }
    clearTimeout(searchTimer);
    searchSeq += 1; // drop the answer still on its way: it is about the other kind
    set({ kind, hits: [], hidden: 0, adult: 0, next: null, searching: false, searched: false, searchError: null });
    if (showsRecommended(get())) liveStale = true;
    else void get().search();
  },

  showFavorites() {
    clearTimeout(searchTimer);
    set({ favorites: true });
    void useFavorites.getState().judge(get().context, get().device);
  },

  setText(text) {
    set({ text });
    clearTimeout(searchTimer);
    // The recommendations and the favorites are filtered as the user types, without asking Hugging Face.
    if (get().favorites || showsRecommended(get())) liveStale = true;
    else searchTimer = setTimeout(() => void get().search(), 350);
  },

  setSort(sort) {
    set({ sort });
    saveSettings(get());
    void get().search();
  },

  setContext(context) {
    set({ context });
    saveSettings(get());
    refresh(get());
    void get().loadDetail();
  },

  setDevice(device) {
    set({ device });
    saveSettings(get());
    refresh(get());
    void get().loadDetail();
  },

  setMode(mode) {
    set({ mode });
    saveSettings(get());
    if (mode === "live" && liveStale) void get().search();
    if (mode === "recommended" && get().catalogState !== "ready") void get().loadCatalog();
  },

  setUse(use) {
    set({ use });
  },

  async loadCatalog() {
    const { context, device } = get();
    const seq = ++catalogSeq;
    // Only the first time: out of reach, the live search stays in place while it is tried again.
    if (get().catalogState === "idle") set({ catalogState: "loading" });
    try {
      const catalog = await api.hubCatalog(context, device);
      if (seq !== catalogSeq) return;
      set({ catalog, catalogState: catalog ? "ready" : "unavailable" });
      // The first catalog downloaded tells the model picker which models can't call tools.
      if (catalog && useKnowledge.getState().capabilities.length === 0) void useKnowledge.getState().loadCapabilities();
    } catch {
      // Silent: live search takes over, as when the catalog was never published.
      if (seq !== catalogSeq) return;
      set({ catalogState: get().catalog ? "ready" : "unavailable" });
    }
    const hub = get();
    if (!hub.favorites && !showsRecommended(hub) && liveStale) void hub.search();
  },

  async search() {
    clearTimeout(searchTimer);
    const { kind, text, sort, context, device } = get();
    const seq = ++searchSeq;
    liveStale = false;
    set({ searching: true, searchError: null, loadingMore: false, moreError: null });
    try {
      const { hits, hidden, adult, next } = await api.hubSearch(kind, text.trim(), sort, context, device);
      if (seq === searchSeq) set({ hits, hidden, adult, next, barren: hits.length > 0 ? 0 : 1, searched: true });
    } catch (error) {
      if (seq === searchSeq) {
        set({ hits: [], hidden: 0, adult: 0, next: null, searched: true, searchError: errorText(error) });
      }
    } finally {
      if (seq === searchSeq) set({ searching: false });
    }
  },

  async loadMore() {
    const { kind, text, sort, context, device, next, searching, loadingMore } = get();
    if (!next || searching || loadingMore) return;
    const seq = searchSeq; // a new search drops this page
    set({ loadingMore: true, moreError: null });
    try {
      const page = await api.hubSearch(kind, text.trim(), sort, context, device, next);
      if (seq !== searchSeq) return;
      set((s) => {
        // The lists move while they are read: a model may come twice.
        const known = new Set(s.hits.map((hit) => hit.model.id));
        const more = page.hits.filter((hit) => !known.has(hit.model.id));
        return {
          hits: [...s.hits, ...more],
          hidden: s.hidden + page.hidden,
          adult: s.adult + page.adult,
          next: page.next,
          barren: more.length > 0 ? 0 : s.barren + 1,
        };
      });
    } catch (error) {
      if (seq === searchSeq) set({ moreError: errorText(error) });
    } finally {
      if (seq === searchSeq) set({ loadingMore: false });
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
      if (seq !== detailSeq) return;
      set({ detail });
      useFavorites.getState().renew(detail.detail.summary);
    } catch (error) {
      if (seq === detailSeq) set({ detailError: errorText(error) });
    } finally {
      if (seq === detailSeq) set({ detailLoading: false });
    }
  },
}));

/** The fit verdicts follow the context and hardware: read again what is shown, the rest when it is. */
function refresh(hub: HubState) {
  if (hub.catalogState !== "idle") void hub.loadCatalog();
  if (hub.favorites) void useFavorites.getState().judge(hub.context, hub.device);
  if (hub.favorites || showsRecommended(hub)) liveStale = true;
  else void hub.search();
}

// A newer catalog arrived in the background.
onCatalogChange(() => {
  if (useHub.getState().catalogState !== "idle") void useHub.getState().loadCatalog();
});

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
