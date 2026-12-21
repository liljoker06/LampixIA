import { create } from "zustand";
import { i18n } from "../i18n";
import { useApp } from "./store";
import type { JoinedPicture } from "./types";

/** A picture about to be sent. */
export interface DraftPicture {
  id: number;
  /** The picture itself, as a `data:` URL. */
  url: string;
  width: number;
  height: number;
}

/** What one message may have, as the backend counts them (`pictures.rs`). */
export const MAX_PICTURES = 8;
/** Models that see cut bigger pictures down anyway, and each one takes its share of their context. */
const LONGEST_SIDE = 1568;
/** A photo is ten times lighter as a JPEG; a screenshot stays sharp as a PNG. */
const HEAVY = 2_000_000;

let lastId = 0;

/** Reads a picture and draws it again: smaller, and without what a photo says of where it was taken. */
async function prepare(file: Blob): Promise<DraftPicture> {
  const bitmap = await createImageBitmap(file);
  try {
    const scale = Math.min(1, LONGEST_SIDE / Math.max(bitmap.width, bitmap.height));
    const width = Math.max(1, Math.round(bitmap.width * scale));
    const height = Math.max(1, Math.round(bitmap.height * scale));
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("no canvas");
    // Under a transparent picture: models see black there, often with black text on it.
    context.fillStyle = "#ffffff";
    context.fillRect(0, 0, width, height);
    context.imageSmoothingQuality = "high";
    context.drawImage(bitmap, 0, 0, width, height);
    const png = canvas.toDataURL("image/png");
    return { id: ++lastId, url: png.length <= HEAVY ? png : canvas.toDataURL("image/jpeg", 0.9), width, height };
  } finally {
    bitmap.close();
  }
}

/** The pictures as the backend takes them. */
export const asSent = (pictures: DraftPicture[]): JoinedPicture[] =>
  pictures.map(({ url, width, height }) => ({ data: url.slice(url.indexOf(",") + 1), width, height }));

/** The message being written: it stays while the user looks at another page, for a model that can see. */
interface DraftState {
  text: string;
  pictures: DraftPicture[];
  /** Pictures being read. */
  reading: number;
  setText(text: string): void;
  join(files: File[]): Promise<void>;
  remove(id: number): void;
  /** Leaves the text, or puts back what could not be sent. */
  put(text: string, pictures: DraftPicture[]): void;
}

export const useDraft = create<DraftState>()((set, get) => ({
  text: "",
  pictures: [],
  reading: 0,

  setText(text) {
    set({ text });
  },

  async join(files) {
    const { t } = i18n();
    const { notify } = useApp.getState();
    const pictures = files.filter((file) => file.type.startsWith("image/"));
    if (pictures.length < files.length) notify(t("attach.onlyPictures"));
    const room = MAX_PICTURES - get().pictures.length - get().reading;
    if (pictures.length > room) notify(t("attach.tooMany", { count: MAX_PICTURES }));
    const kept = pictures.slice(0, room);
    set((s) => ({ reading: s.reading + kept.length }));
    // One after the other: they stay in order, and several big photos don't fill the memory.
    for (const file of kept) {
      const picture = await prepare(file).catch(() => null);
      set((s) => ({ reading: s.reading - 1, pictures: picture ? [...s.pictures, picture] : s.pictures }));
      if (!picture) notify(t("attach.unreadable", { name: file.name }));
    }
  },

  remove(id) {
    set((s) => ({ pictures: s.pictures.filter((picture) => picture.id !== id) }));
  },

  put(text, pictures) {
    set({ text, pictures });
  },
}));
