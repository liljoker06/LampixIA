import { create } from "zustand";
import { api } from "./api";
import type { ModelSummary } from "./types";

/** Who made a model: those who only convert it to GGUF name the original one. */
export function makerOf({ id, author, baseModel }: Pick<ModelSummary, "id" | "author" | "baseModel">): string {
  const source = baseModel?.includes("/") ? baseModel : id;
  return source.split("/")[0] || author;
}

interface LogosState {
  /** By maker: a `data:` URL, or `null` while it is on its way and when there is none. */
  logos: Record<string, string | null>;
  /** Asks for a maker's logo, once per session: the backend looks whether it changed. */
  load(maker: string): Promise<void>;
}

export const useLogos = create<LogosState>()((set, get) => ({
  logos: {},

  async load(maker) {
    if (!maker || maker in get().logos) return;
    set((s) => ({ logos: { ...s.logos, [maker]: null } }));
    const logo = await api.makerLogo(maker).catch(() => null); // the initial stays
    if (logo) set((s) => ({ logos: { ...s.logos, [maker]: logo } }));
  },
}));
