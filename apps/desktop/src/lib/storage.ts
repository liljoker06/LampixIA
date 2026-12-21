import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { errorText } from "./format";

/** A drive: where it is mounted (`C:\`, `/home`), its size and free space, in bytes. */
export interface DiskSpace {
  mount: string;
  total: number;
  available: number;
}

export interface Drive extends DiskSpace {
  /** Where the models would go on this drive. */
  suggested: string;
}

/** What a download left unfinished: `.part` files, and the files already complete. */
export interface Unfinished {
  id: string;
  size: number;
  modifiedAt: number;
  /** Being downloaded now: it can't be deleted. */
  downloading: boolean;
}

export interface StorageInfo {
  modelsDir: string;
  isDefault: boolean;
  /** Whether the drive of `modelsDir` is there: unplugged, the models are still on it. */
  connected: boolean;
  /** The drive of `modelsDir`, when it can be read. */
  drive: DiskSpace | null;
  drives: Drive[];
  /** Bytes of the installed models. */
  modelsSize: number;
  unfinished: Unfinished[];
  /** Kept free after a download or a move. */
  reserve: number;
  moving: boolean;
}

/** The subject of the move task (`storage.rs`). */
export const MOVE_SUBJECT = "storage:models";

interface StorageState {
  info: StorageInfo | null;
  loading: boolean;
  loadError: string | null;
  load(): Promise<void>;
  /** Starts moving the models to `to` (a task); throws the backend's reason when refused. */
  move(to: string): Promise<string>;
  /** Deletes what an unfinished download left; throws the reason when refused. */
  deleteUnfinished(id: string): Promise<void>;
}

let seq = 0;

/** Where the models are kept, the room they take and what each drive has free. */
export const useStorage = create<StorageState>()((set, get) => ({
  info: null,
  loading: false,
  loadError: null,

  async load() {
    const mine = ++seq;
    set({ loading: true });
    try {
      const info = await invoke<StorageInfo>("storage_info");
      if (mine === seq) set({ info, loading: false, loadError: null });
    } catch (error) {
      if (mine === seq) set({ loading: false, loadError: errorText(error) });
    }
  },

  async move(to) {
    const id = await invoke<string>("storage_move", { to });
    void get().load();
    return id;
  },

  async deleteUnfinished(id) {
    await invoke("storage_delete_unfinished", { id });
    await get().load();
  },
}));

/** Whether `path` is on `drive` (same rule as the backend: case-insensitive on Windows). */
export function onDrive(path: string, drive: DiskSpace | null | undefined): boolean {
  if (!drive) return false;
  const key = (p: string) => p.replace(/\//g, "\\").toLowerCase();
  const mount = key(drive.mount).replace(/[\\]+$/, "");
  const target = key(path);
  return target === mount || target.startsWith(`${mount}\\`) || (drive.mount === "/" && path.startsWith("/"));
}
