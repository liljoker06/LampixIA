import { create } from "zustand";
import { useApp } from "./store";
import type { ArtifactKind, Message } from "./types";

/**
 * Artifacts: code blocks of an answer that can run in the side panel, like an app
 * written in one HTML file or an SVG picture. The panel runs them isolated (see
 * `src-tauri/src/artifacts.rs`); this module finds them and remembers which one is shown.
 */

/** A code block as the chat shows it. */
export interface ArtifactSource {
  kind: ArtifactKind;
  /** The language written after the fence: "html", "svg", "xml". */
  lang: string;
  code: string;
  /** The version picked in the panel, when it was picked there. */
  at?: number;
}

/** A previewable block of a thread: its versions, in message order. */
export interface ArtifactVersion extends ArtifactSource {
  messageId: string;
  /** `false` while the closing fence has not come yet: the model is still writing it. */
  complete: boolean;
}

export type ArtifactTab = "preview" | "code";

/** Whether a code block can run in the panel. An SVG may come labelled `xml`. */
export function previewKind(lang: string, code: string): ArtifactKind | null {
  switch (lang.toLowerCase()) {
    case "html":
    case "htm":
      return "html";
    case "svg":
      return "svg";
    case "xml":
      return /^\s*(<\?xml[^>]*\?>\s*)?(<!--[\s\S]*?-->\s*)*(<!DOCTYPE[^>]*>\s*)?<svg[\s>]/i.test(code)
        ? "svg"
        : null;
    default:
      return null;
  }
}

interface Fenced {
  lang: string;
  code: string;
  complete: boolean;
}

const OPENING = /^( *)(`{3,}|~{3,})(.*)$/;

/** The fenced code blocks of a Markdown text, read as CommonMark does (enough for answers). */
export function fencedBlocks(text: string): Fenced[] {
  const lines = text.split(/\r?\n/);
  const blocks: Fenced[] = [];
  for (let i = 0; i < lines.length; i++) {
    const open = OPENING.exec(lines[i]);
    if (!open) continue;
    const [, indent, fence, info] = open;
    if (fence[0] === "`" && info.includes("`")) continue; // inline code, not a fence
    const closing = new RegExp(`^ *${fence[0] === "`" ? "`" : "~"}{${fence.length},} *$`);
    const content: string[] = [];
    let complete = false;
    for (i++; i < lines.length; i++) {
      if (closing.test(lines[i])) {
        complete = true;
        break;
      }
      content.push(lines[i].replace(new RegExp(`^ {0,${indent.length}}`), ""));
    }
    blocks.push({ lang: info.trim().split(/\s+/)[0] ?? "", code: content.join("\n"), complete });
  }
  return blocks;
}

// Messages are replaced, not changed, when they update: parse each one once.
const cache = new WeakMap<Message, ArtifactVersion[]>();

/** The previewable blocks of a thread's answers, in order: v1, v2… */
export function threadArtifacts(messages: Message[]): ArtifactVersion[] {
  return messages.flatMap((m) => {
    if (m.role !== "assistant" || !m.content) return [];
    let found = cache.get(m);
    if (!found) {
      found = fencedBlocks(m.content).flatMap(({ lang, code, complete }) => {
        const kind = previewKind(lang, code);
        return kind ? [{ kind, lang, code, complete, messageId: m.id }] : [];
      });
      cache.set(m, found);
    }
    return found;
  });
}

/**
 * The version a block is: `at` if it still holds that code, else the same code, else
 * the block it grew into while the model was writing it (the latest that starts with
 * it). -1 when the thread no longer has it.
 */
export function versionOf(versions: ArtifactVersion[], code: string, at?: number): number {
  if (at !== undefined && versions[at]?.code === code) return at;
  const same = versions.findIndex((v) => v.code === code);
  if (same !== -1) return same;
  for (let i = versions.length - 1; i >= 0; i--) if (versions[i].code.startsWith(code)) return i;
  return -1;
}

/** "Todo list" from `<title>Todo list</title>`, if the page has one. */
export function pageTitle(code: string): string | null {
  const title = /<title[^>]*>([^<]*)<\/title>/i.exec(code)?.[1]?.replace(/\s+/g, " ").trim();
  return title || null;
}

/** A file name for "Save to project": "todo-list.html" from the page title. */
export function suggestedName(source: ArtifactSource): string {
  const base = (pageTitle(source.code) ?? "")
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40)
    .replace(/-+$/, "");
  return `${base || (source.kind === "svg" ? "image" : "app")}.${source.kind === "svg" ? "svg" : "html"}`;
}

interface ArtifactsState {
  /** The block the panel shows; `null` while the panel is closed. */
  shown: ArtifactSource | null;
  tab: ArtifactTab;
  /** Opens the panel on a block, on its preview. */
  open(source: ArtifactSource): void;
  /** Shows another version, on the same tab. */
  select(source: ArtifactSource): void;
  setTab(tab: ArtifactTab): void;
  close(): void;
}

export const useArtifacts = create<ArtifactsState>((set) => ({
  shown: null,
  tab: "preview",
  open(source) {
    set({ shown: source, tab: "preview" });
  },
  select(source) {
    set({ shown: source });
  },
  setTab(tab) {
    set({ tab });
  },
  close() {
    set({ shown: null });
  },
}));

// The panel belongs to the open thread: another thread (or a new one) closes it.
useApp.subscribe((s, prev) => {
  if (s.selectedId !== prev.selectedId && useArtifacts.getState().shown) useArtifacts.getState().close();
});
