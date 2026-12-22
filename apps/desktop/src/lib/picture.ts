import { convertFileSrc } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { create } from "zustand";
import { i18n } from "../i18n";
import { api } from "./api";
import type { Attachment, ModelRef, PictureOptions } from "./types";

/** The endpoint of the built-in server while it holds an image model. */
export const IMAGE_ENDPOINT = "djinio-images";

/** Whether a model makes pictures, rather than writes. */
export const makesPictures = (model?: ModelRef | null) => model?.endpointId === IMAGE_ENDPOINT;

export type Shape = "square" | "portrait" | "landscape" | "tall" | "wide";
export type PictureSize = "small" | "normal";

export const SHAPES: Shape[] = ["square", "portrait", "landscape", "tall", "wide"];
export const PICTURE_SIZES: PictureSize[] = ["small", "normal"];
export const COUNTS = [1, 2, 3, 4];

/** Width and height: about a megapixel, what the models are made for, or a little over half of it. */
export const DIMENSIONS: Record<PictureSize, Record<Shape, [number, number]>> = {
  normal: {
    square: [1024, 1024],
    portrait: [832, 1216],
    landscape: [1216, 832],
    tall: [768, 1344],
    wide: [1344, 768],
  },
  small: {
    square: [768, 768],
    portrait: [640, 928],
    landscape: [928, 640],
    tall: [576, 1024],
    wide: [1024, 576],
  },
};

/** Image models take sides that are multiples of this one. */
const SIDE_STEP = 32;
/** The longest side they are asked for. */
const LONGEST_SIDE = 2048;
/** A result longer than this would leave too little room on its other side. */
const LONGEST_SHAPE = 8;

/** What a picture has: the shape chosen, or the one of the picture it is made from. */
export function dimensions(size: PictureSize, shape: Shape, from?: Omit<Attachment, "file">): [number, number] {
  if (!from) return DIMENSIONS[size][shape];
  const ratio = Math.min(LONGEST_SHAPE, Math.max(1 / LONGEST_SHAPE, from.width / from.height));
  const [side] = DIMENSIONS[size].square;
  const [width, height] = [side * Math.sqrt(ratio), side / Math.sqrt(ratio)];
  const scale = Math.min(1, LONGEST_SIDE / Math.max(width, height));
  const rounded = (length: number) => Math.round((length * scale) / SIDE_STEP) * SIDE_STEP;
  return [rounded(width), rounded(height)];
}

const STORAGE_KEY = "djinio.picture";

interface Choices {
  shape: Shape;
  size: PictureSize;
  count: number;
}

/** What is asked of an image model with each message (remembered). */
interface PictureState extends Choices {
  choose(choices: Partial<Choices>): void;
}

function saved(): Choices {
  const fallback: Choices = { shape: "square", size: "normal", count: 1 };
  try {
    const { shape, size, count } = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}") as Partial<Choices>;
    return {
      shape: SHAPES.includes(shape as Shape) ? (shape as Shape) : fallback.shape,
      size: PICTURE_SIZES.includes(size as PictureSize) ? (size as PictureSize) : fallback.size,
      count: COUNTS.includes(count as number) ? (count as number) : fallback.count,
    };
  } catch {
    return fallback;
  }
}

export const usePicture = create<PictureState>()((set, get) => ({
  ...saved(),

  choose(choices) {
    set(choices);
    const { shape, size, count } = get();
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ shape, size, count }));
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
  },
}));

/** The choices of the message box, as the backend takes them; `from`: the first picture to change. */
export function pictureOptions(from?: Omit<Attachment, "file">): PictureOptions {
  const { shape, size, count } = usePicture.getState();
  const [width, height] = dimensions(size, shape, from);
  return { width, height, count };
}

/** Where the webview reads a picture of a thread. */
export const pictureUrl = (threadId: string, file: string) => convertFileSrc(`${threadId}/${file}`, "picture");

/** The pictures made are PNG files, some of those the user joins are JPEG ones. */
export const extensionOf = (file: string) => (file.endsWith(".jpg") ? "jpg" : "png");

/** A file name from some words: "a red boat at dawn"; `null` when none is left. */
export function nameFrom(text: string): string | null {
  // Without what Windows refuses in a name, line breaks included.
  const words = text.replace(/[\p{Cc}<>:"/\\|?*]+/gu, " ").replace(/\s+/g, " ").trim();
  const letters = [...words];
  const short = letters.length <= 60 ? words : letters.slice(0, 60).join("").replace(/\s+\S*$/, "");
  return short.replace(/[. ]+$/, "") || null;
}

function fileName(prompt: string, number: number, extension: string): string {
  const name = nameFrom(prompt) ?? i18n().t("picture.fileName");
  return `${name}${number > 1 ? ` ${number}` : ""}.${extension}`;
}

/** Asks where, then writes the picture there; `false` when the user gave up. */
export async function savePicture(threadId: string, file: string, prompt: string, number: number): Promise<boolean> {
  const extension = extensionOf(file);
  const path = await save({
    title: i18n().t("picture.saveAs"),
    defaultPath: fileName(prompt, number, extension),
    filters: [{ name: extension === "jpg" ? "JPEG" : "PNG", extensions: [extension] }],
  });
  if (!path) return false;
  await api.pictureSave(threadId, file, path);
  return true;
}

/** Some webviews (on Linux) can't put a picture in the clipboard. */
export const canCopyPictures = typeof ClipboardItem !== "undefined" && typeof navigator.clipboard?.write === "function";

/** The one kind of picture a clipboard takes. */
async function toPng(picture: Blob): Promise<Blob> {
  const bitmap = await createImageBitmap(picture);
  const canvas = document.createElement("canvas");
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
  bitmap.close();
  return new Promise((resolve, reject) =>
    canvas.toBlob((png) => (png ? resolve(png) : reject(new Error("no PNG"))), "image/png"),
  );
}

export async function copyPicture(threadId: string, file: string): Promise<void> {
  // The bytes go in as a promise: the clipboard only opens while the click is fresh.
  const png = api
    .pictureBytes(threadId, file)
    .then((bytes) =>
      extensionOf(file) === "png" ? new Blob([bytes], { type: "image/png" }) : toPng(new Blob([bytes], { type: "image/jpeg" })),
    );
  await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
}
