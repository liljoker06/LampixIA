import { create } from "zustand";
import { backendLanguage, i18n, useI18n } from "../i18n";
import { api, onVoiceEvent } from "./api";
import { useDraft } from "./draft";
import { startTask, useEngines } from "./engines";
import { errorText } from "./format";
import { useApp } from "./store";
import type { VoiceEvent, VoiceSettings, VoiceStage, VoiceStatus } from "./types";

/** The languages Whisper writes, by the codes it knows them by. */
export const VOICE_LANGUAGES = (
  "af am ar as az ba be bg bn bo br bs ca cs cy da de el en es et eu fa fi fo fr gl gu ha haw he hi hr ht hu hy id is it " +
  "ja jw ka kk km kn ko la lb ln lo lt lv mg mi mk ml mn mr ms mt my ne nl nn no oc pa pl ps pt ro ru sa sd si sk sl sn " +
  "so sq sr su sv sw ta te tg th tk tl tr tt uk ur uz vi yi yo yue zh"
).split(" ");

/** The installs of the voice models, as the backend names their tasks (`voice/mod.rs`). */
export const VOICE_SUBJECT = "model:djinio:ggerganov/whisper.cpp:";

const MAC = /mac/i.test(navigator.userAgent);
export const VOICE_SHORTCUT = MAC ? "⌘⇧D" : "Ctrl+Shift+D";
export const isVoiceShortcut = (e: KeyboardEvent) =>
  (MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) &&
  e.shiftKey &&
  !e.altKey &&
  !e.repeat &&
  e.key.toLowerCase() === "d";

/** The dictation under way. */
export interface Dictation {
  id: string;
  /** The text of the message box around what is said. */
  before: string;
  after: string;
  stage: VoiceStage;
  /** The microphone gives nothing at all. */
  deaf: boolean;
  /** The words that stay, then those that may still change. */
  settled: string;
  live: string;
}

interface VoiceState {
  /** `null` until read from the backend. */
  status: VoiceStatus | null;
  /** Why reading it failed (shown in Settings, never as a toast). */
  statusError: string | null;
  dictation: Dictation | null;
  /** How loud the voice is, from 0 to 1. Apart: it changes many times a second. */
  level: number;
  /** Where to put the cursor, once a dictation is over. */
  caret: number | null;
  /** The last dictation was cut short by an error. */
  failed: boolean;

  load(): Promise<void>;
  /** Throws the backend's reason. */
  save(settings: Partial<VoiceSettings>): Promise<void>;
  /** Downloads a model, and the engine (`variant` of it) unless it is there. */
  setup(model: string, variant: string | null): Promise<void>;
  /** Writes what is said in the message box, in place of its text from `start` to `end`. */
  begin(start: number, end: number): Promise<void>;
  /** Closes the microphone; the last words follow. */
  finish(): void;
  /** No longer waits for them. */
  cancel(): void;
}

let seq = 0;
let count = 0;
let events: Promise<unknown> | null = null;

/** One space between two pieces of text, unless there is one or nothing to part. */
export const glue = (left: string, right: string) =>
  left && right && !/\s$/.test(left) && !/^[\s.,;:!?…)\]}»]/.test(right) ? " " : "";

const spoken = ({ settled, live }: Pick<Dictation, "settled" | "live">) => settled + glue(settled, live) + live;

/** The message with what is said in its place, and where that ends. */
function woven({ before, after }: Dictation, words: string): { text: string; end: number } {
  const start = before + glue(before, words) + words;
  return { text: start + glue(start, after) + after, end: start.length };
}

function handle(event: VoiceEvent) {
  const { dictation } = useVoice.getState();
  if (!dictation || dictation.id !== event.session) return;
  if (event.type === "pulse") {
    const { stage, deaf, level } = event;
    // Closing the microphone was shown at once: a pulse sent just before says otherwise.
    const changed = dictation.stage !== "finishing" && (stage !== dictation.stage || deaf !== dictation.deaf);
    useVoice.setState(changed ? { level, dictation: { ...dictation, stage, deaf } } : { level });
  } else if (event.type === "text") {
    const { settled, live } = event;
    useDraft.getState().setText(woven(dictation, spoken(event)).text);
    useVoice.setState({ dictation: { ...dictation, settled, live } });
  } else {
    const { text, end } = woven(dictation, event.text);
    // The draft first: whoever waits for the end reads it.
    useDraft.getState().setText(event.text ? text : dictation.before + dictation.after);
    useVoice.setState({ dictation: null, level: 0, caret: event.text ? end : dictation.before.length, failed: !!event.error });
    if (event.error) useApp.getState().notify(event.error);
  }
}

export const useVoice = create<VoiceState>()((set, get) => ({
  status: null,
  statusError: null,
  dictation: null,
  level: 0,
  caret: null,
  failed: false,

  async load() {
    const mine = ++seq;
    try {
      const status = await api.voiceStatus();
      if (mine === seq) set({ status, statusError: null });
    } catch (error) {
      if (mine === seq) set({ statusError: errorText(error) });
    }
  },

  async save(changes) {
    const { status } = get();
    if (!status) return;
    const settings = await api.voiceSetSettings({ ...status.settings, ...changes });
    set((s) => ({ status: s.status && { ...s.status, settings } }));
    // Another model listens, perhaps.
    if (changes.model !== undefined) await get().load();
  },

  async setup(model, variant) {
    const label = { base: "base-q5_1", small: "small-q5_1" }[model] ?? "large-v3-turbo-q5_0";
    await startTask("model-install", VOICE_SUBJECT + label, i18n().t("voice.installing"), () =>
      api.voiceSetup(model, variant),
    );
  },

  async begin(start, end) {
    if (get().dictation) return;
    const { text } = useDraft.getState();
    const id = `${Date.now()}-${++count}`;
    const before = text.slice(0, start);
    const dictation: Dictation = {
      id,
      before,
      after: text.slice(end),
      stage: "preparing",
      deaf: false,
      settled: "",
      live: "",
    };
    set({ dictation, level: 0, caret: null });
    try {
      await (events ??= onVoiceEvent(handle));
      await api.voiceStart(id, before);
    } catch (error) {
      if (get().dictation?.id === id) set({ dictation: null });
      useApp.getState().notify(error);
    }
  },

  finish() {
    const { dictation } = get();
    if (!dictation || dictation.stage === "finishing") return;
    set({ dictation: { ...dictation, stage: "finishing" }, level: 0 });
    void api.voiceStop();
  },

  cancel() {
    void api.voiceCancel();
  },
}));

// What an install, a removal or a move changes; and the reasons the backend gives, written in the
// language of the moment.
useEngines.subscribe((now, before) => {
  if (!useVoice.getState().status) return;
  if (now.local !== before.local || now.runtimes !== before.runtimes) void useVoice.getState().load();
});
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang || !useVoice.getState().status) return;
  void backendLanguage().then(() => useVoice.getState().load());
});
