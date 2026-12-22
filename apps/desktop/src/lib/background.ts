import { create } from "zustand";
import { api, onBackgroundEvent } from "./api";
import { useFiles } from "./files";
import { canAnswer, useApp } from "./store";
import type { BackgroundCommand } from "./types";

/** Commands that go on in the background (src-tauri/src/background.rs): servers, watchers, long builds. */
interface BackgroundState {
  commands: BackgroundCommand[];
  init(): Promise<void>;
  stop(id: string): Promise<void>;
  /** Takes a command that is over off the list. */
  forget(id: string): Promise<void>;
}

let started = false;

export const useBackground = create<BackgroundState>()((set, get) => ({
  commands: [],

  async init() {
    if (started) return; // StrictMode runs effects twice in dev
    started = true;
    const { notify } = useApp.getState();
    try {
      // Before the list, so nothing is missed: what an event said is newer.
      await onBackgroundEvent((event) => {
        const others = get().commands.filter((c) => c.id !== (event.type === "gone" ? event.id : event.command.id));
        set({ commands: event.type === "gone" ? others : [...others, event.command] });
        tellSoon();
      });
      const known = await api.backgroundList();
      set((s) => ({
        commands: [...known.filter((command) => !s.commands.some((c) => c.id === command.id)), ...s.commands],
      }));
    } catch (error) {
      notify(error);
    }
    // An answer ended, a model came back, the message box was emptied: the time may have come.
    useApp.subscribe((now, before) => {
      if (
        now.threads !== before.threads ||
        now.drafting !== before.drafting ||
        now.selectedId !== before.selectedId ||
        now.endpoints !== before.endpoints
      ) {
        tellSoon();
      }
    });
  },

  async stop(id) {
    await api.backgroundStop(id).catch(useApp.getState().notify);
  },

  async forget(id) {
    await api.backgroundForget(id).catch(useApp.getState().notify);
  },
}));

/** What ends at the same moment goes in one message, once the answer that was ending is over. */
const TELL_AFTER_MS = 250;
let timer: ReturnType<typeof setTimeout> | undefined;
/** What was tried already: a refusal isn't asked again and again. */
const tried = new Set<string>();

function tellSoon() {
  if (!useBackground.getState().commands.some(news)) return;
  clearTimeout(timer);
  timer = setTimeout(tellModel, TELL_AFTER_MS);
}

/** It ended by itself and the model doesn't know. */
const news = (command: BackgroundCommand) => command.state === "ended" && !command.told;

/**
 * The model learns at once that a command ended, and goes on by itself: a build it waited for, a
 * server that fell. Not while the user writes to it, nor after they stopped it: it is then told
 * with their next message.
 */
function tellModel() {
  if (!useFiles.getState().enabled) return;
  const commands = useBackground.getState().commands.filter(news);
  const app = useApp.getState();
  for (const id of new Set(commands.map((command) => command.threadId))) {
    const thread = app.threads.find((t) => t.id === id);
    if (thread?.status !== "done" || !canAnswer(app, thread.model)) continue;
    if (app.drafting && app.selectedId === id) continue;
    const ids = commands.filter((command) => command.threadId === id).map((command) => command.id);
    const attempt = [thread.messageCount, ...ids].join();
    if (tried.has(attempt)) continue;
    tried.add(attempt);
    void app.report(id);
  }
}
