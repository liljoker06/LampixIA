import { create } from "zustand";
import { api } from "./api";
import { useApp } from "./store";
import type { Device, HubHit, ModelSummary } from "./types";

const FAVORITES_KEY = "djinio.favorites";

/** Saved whole: the list shows without the network, and nothing of a model is downloaded. */
function saved(): ModelSummary[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(FAVORITES_KEY) ?? "[]");
    return Array.isArray(list) ? list.filter((model) => typeof model?.id === "string") : [];
  } catch {
    return [];
  }
}

interface FavoritesState {
  /** The models the user liked, the latest first. */
  models: ModelSummary[];
  /** The same with what runs here, once `judge` answered. */
  hits: HubHit[];
  toggle(model: ModelSummary): void;
  /** Takes what the hub just said of a model that is a favorite. */
  renew(model: ModelSummary): void;
  /** Reads again which ones run here. */
  judge(context: number, device: Device): Promise<void>;
}

let judgeSeq = 0;

export const useFavorites = create<FavoritesState>()((set, get) => {
  function save(models: ModelSummary[]) {
    set({ models });
    try {
      localStorage.setItem(FAVORITES_KEY, JSON.stringify(models));
    } catch (error) {
      useApp.getState().notify(error); // the user counts on finding them again
    }
  }
  return {
    models: saved(),
    hits: [],

    toggle(model) {
      const others = get().models.filter(({ id }) => id !== model.id);
      save(others.length < get().models.length ? others : [model, ...others]);
    },

    renew(model) {
      if (!get().models.some(({ id }) => id === model.id)) return;
      save(get().models.map((known) => (known.id === model.id ? model : known)));
    },

    async judge(context, device) {
      const seq = ++judgeSeq;
      try {
        const hits = await api.hubKnown(get().models, context, device);
        if (seq === judgeSeq) set({ hits });
      } catch (error) {
        if (seq === judgeSeq) useApp.getState().notify(error);
      }
    },
  };
});
