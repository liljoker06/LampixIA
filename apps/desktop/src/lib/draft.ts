import { create } from "zustand";
import { i18n } from "../i18n";
import { api } from "./api";
import { bytes, errorText } from "./format";
import { isPdf } from "./pdf";
import { extensionOf } from "./picture";
import { useApp } from "./store";
import type { Attachment, JoinedDocument, JoinedPicture } from "./types";

/** A picture about to be sent. */
export interface DraftPicture {
  id: number;
  /** The picture itself, as a `data:` URL. */
  url: string;
  width: number;
  height: number;
  /** The scanned document it is a page of. */
  document?: number;
}

/** A PDF about to be sent. */
export interface DraftDocument {
  id: number;
  name: string;
  /** The document itself, in base64. */
  data: string;
  pages: number;
  scanned: boolean;
}

/** What one message may have, as the backend counts them (`pictures.rs`). */
export const MAX_PICTURES = 8;
/** The same for PDFs (`documents.rs`). */
const MAX_DOCUMENTS = 5;
const MAX_DOCUMENT_BYTES = 40 * 1024 * 1024;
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

const dataUrl = (file: Blob) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error ?? new Error("unreadable"));
    reader.readAsDataURL(file);
  });

const base64 = (url: string) => url.slice(url.indexOf(",") + 1);

const isDocument = (file: File) => file.type === "application/pdf" || isPdf(file.name);

/** A picture of a thread, to send again. */
export async function fromThread(threadId: string, picture: Attachment): Promise<DraftPicture> {
  const type = extensionOf(picture.file) === "png" ? "image/png" : "image/jpeg";
  const file = new Blob([await api.pictureBytes(threadId, picture.file)], { type });
  // As it is: one changed again and again would lose a little each time.
  return { id: ++lastId, url: await dataUrl(file), width: picture.width, height: picture.height };
}

/** The pictures as the backend takes them. */
export const asSent = (pictures: DraftPicture[]): JoinedPicture[] =>
  pictures.map(({ url, width, height }) => ({ data: base64(url), width, height }));

export const documentsAsSent = (documents: DraftDocument[]): JoinedDocument[] =>
  documents.map(({ name, data }) => ({ name, data }));

/** The message being written: it stays while the user looks at another page, for a model that can see. */
interface DraftState {
  text: string;
  pictures: DraftPicture[];
  documents: DraftDocument[];
  /** Pictures and documents being read. */
  reading: number;
  /** Goes up when a picture of the thread comes in: the message box takes the focus. */
  broughtBack: number;
  setText(text: string): void;
  join(files: File[]): Promise<void>;
  bringBack(threadId: string, picture: Attachment): Promise<void>;
  /** Takes out a picture, or a document with its pages. */
  remove(id: number): void;
  /** Leaves the text, or puts back what could not be sent. */
  put(text: string, pictures: DraftPicture[], documents: DraftDocument[]): void;
}

export const useDraft = create<DraftState>()((set, get) => ({
  text: "",
  pictures: [],
  documents: [],
  reading: 0,
  broughtBack: 0,

  setText(text) {
    set({ text });
  },

  async join(files) {
    const { t } = i18n();
    const { notify } = useApp.getState();
    const pictures = files.filter((file) => file.type.startsWith("image/"));
    const documents = files.filter(isDocument);
    if (pictures.length + documents.length < files.length) notify(t("attach.onlyPictures"));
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
    for (const file of documents) {
      if (get().documents.length >= MAX_DOCUMENTS) {
        notify(t("attach.tooManyDocuments", { count: MAX_DOCUMENTS }));
        break;
      }
      if (file.size > MAX_DOCUMENT_BYTES) {
        notify(t("attach.tooBig", { name: file.name, size: bytes(MAX_DOCUMENT_BYTES) }));
        continue;
      }
      set((s) => ({ reading: s.reading + 1 }));
      try {
        const data = base64(await dataUrl(file));
        const { pages, scanned, pictures } = await api.documentLook(data, Math.max(0, MAX_PICTURES - get().pictures.length));
        const id = ++lastId;
        const shown = pictures.map(({ data, width, height }) => {
          return { id: ++lastId, url: `data:image/png;base64,${data}`, width, height, document: id };
        });
        set((s) => ({
          documents: [...s.documents, { id, name: file.name, data, pages, scanned }],
          pictures: [...s.pictures, ...shown],
        }));
        if (scanned && shown.length < pages) notify(t("attach.scanCut", { name: file.name, count: shown.length, pages }));
      } catch (error) {
        notify(`${file.name}: ${errorText(error)}`);
      } finally {
        set((s) => ({ reading: s.reading - 1 }));
      }
    }
  },

  async bringBack(threadId, picture) {
    const { notify } = useApp.getState();
    if (get().pictures.length + get().reading >= MAX_PICTURES) {
      notify(i18n().t("attach.tooMany", { count: MAX_PICTURES }));
      return;
    }
    set((s) => ({ reading: s.reading + 1 }));
    try {
      const kept = await fromThread(threadId, picture);
      set((s) => ({ pictures: [...s.pictures, kept], broughtBack: s.broughtBack + 1 }));
    } catch (error) {
      notify(error);
    } finally {
      set((s) => ({ reading: s.reading - 1 }));
    }
  },

  remove(id) {
    set((s) => ({
      pictures: s.pictures.filter((picture) => picture.id !== id && picture.document !== id),
      documents: s.documents.filter((document) => document.id !== id),
    }));
  },

  put(text, pictures, documents) {
    set({ text, pictures, documents });
  },
}));
