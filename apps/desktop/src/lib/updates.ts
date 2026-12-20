import { create } from "zustand";
import { backendLanguage, useI18n } from "../i18n";
import { api, onUpdateEvent } from "./api";
import { errorText } from "./format";
import { useApp } from "./store";
import type { UpdateEvent, UpdateInfo, UpdateSettings } from "./types";

/** First automatic check, once the app has settled after startup. */
const FIRST_CHECK_MS = 5_000;
/** Then one check every 6 hours. */
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
/**
 * How often the clock is read to see whether a check is due. Comparing wall-clock times,
 * rather than waiting on one 6-hour timer, still checks on time after the computer sleeps.
 */
const TICK_MS = 10 * 60 * 1000;

/** Release page of a version, for "What's new". */
export const releaseUrl = (version: string) => `https://github.com/liljoker06/LampixIA/releases/tag/v${version}`;

/** Outcome of the last check, shown in Settings. */
export type CheckResult = "upToDate" | "available" | "error";

/** Downloading the update, then running its installer (the app restarts at the end). */
export type InstallPhase = "downloading" | "installing";

export interface UpdateProgress {
  downloaded: number;
  /** `null` when the server doesn't give the size. */
  total: number | null;
}

export interface UpdatesState {
  /** `null` until read from the backend. */
  settings: UpdateSettings | null;
  /** Why the settings couldn't be read (shown in Settings). */
  settingsError: string | null;
  /** The newer version found by the last successful check, kept by the backend for `install`. */
  available: UpdateInfo | null;
  checking: boolean;
  lastCheck: CheckResult | null;
  /** Why the last check failed (shown in Settings, never as a toast). */
  checkError: string | null;
  /** When the last check ended, in ms. */
  checkedAt: number | null;
  installing: InstallPhase | null;
  progress: UpdateProgress | null;
  /** Why the last install failed: the card stays, with "Retry". */
  installError: string | null;
  /** Version put off with "Later": no card for it until the app restarts. */
  dismissed: string | null;

  /** Once at startup: reads the settings, listens to the install's progress, starts the automatic checks. */
  init(): Promise<void>;
  /**
   * Asks GitHub for a newer version. The result is kept for Settings; a failure is never a
   * toast. `manual` (the Settings button): the user asked, so a version put off with "Later"
   * is offered again. Does nothing during an install; joins a check already running.
   */
  check(options?: { manual?: boolean }): Promise<void>;
  /** Downloads, verifies and installs the version found, then the app restarts. */
  install(): Promise<void>;
  setAutoCheck(enabled: boolean): Promise<void>;
  /** "Later": hides the card for this version, for this session. */
  dismiss(): void;
}

/** Whether the update card shows: a version not put off with "Later", or an install under way. */
export const cardVisible = (s: UpdatesState) =>
  s.installing !== null || (s.available !== null && s.available.version !== s.dismissed);

let started = false;
/** Bumped when an install starts, so a check still answering can't change what is installed. */
let checkSeq = 0;
let settingsSeq = 0;
let autoSeq = 0;
/** The check running, joined by any other request. Never rejects. */
let inflight: Promise<void> | null = null;
let firstTimer: ReturnType<typeof setTimeout> | undefined;
let ticker: ReturnType<typeof setInterval> | undefined;

function checkIfDue() {
  const { checkedAt, check } = useUpdates.getState();
  if (checkedAt === null || Date.now() - checkedAt >= CHECK_EVERY_MS) void check();
}

/** Silent checks: soon after startup (or after turning them on), then every 6 hours. */
function startAuto() {
  stopAuto();
  firstTimer = setTimeout(checkIfDue, FIRST_CHECK_MS);
  ticker = setInterval(checkIfDue, TICK_MS);
}

function stopAuto() {
  clearTimeout(firstTimer);
  clearInterval(ticker);
  firstTimer = undefined;
  ticker = undefined;
}

async function loadSettings() {
  const seq = ++settingsSeq;
  try {
    const settings = await api.updateSettings();
    if (seq !== settingsSeq) return;
    useUpdates.setState({ settings, settingsError: null });
    if (!settings.autoCheck) stopAuto();
    else if (ticker === undefined) startAuto();
  } catch (error) {
    if (seq === settingsSeq) useUpdates.setState({ settingsError: errorText(error) });
  }
}

/** One check; its result is dropped when an install started meanwhile. Never rejects. */
async function runCheck(seq: number) {
  try {
    const found = await api.updateCheck();
    if (seq !== checkSeq) return;
    useUpdates.setState((s) => ({
      available: found,
      lastCheck: found ? "available" : "upToDate",
      checkError: null,
      checkedAt: Date.now(),
      // An install error is about the version it tried: a different one starts afresh.
      installError: found && found.version === s.available?.version ? s.installError : null,
    }));
  } catch (error) {
    // Kept for Settings only. An update found earlier stays offered.
    if (seq === checkSeq) {
      useUpdates.setState({ lastCheck: "error", checkError: errorText(error), checkedAt: Date.now() });
    }
  }
}

function handleEvent(event: UpdateEvent) {
  const { installing } = useUpdates.getState();
  if (installing === null) return; // a late event, after the install failed
  if (event.type === "installing") {
    useUpdates.setState({ installing: "installing" });
  } else if (installing === "downloading") {
    // Bytes counted after "installing" don't move the card back.
    useUpdates.setState({ progress: { downloaded: event.downloaded, total: event.total } });
  }
}

export const useUpdates = create<UpdatesState>()((set, get) => ({
  settings: null,
  settingsError: null,
  available: null,
  checking: false,
  lastCheck: null,
  checkError: null,
  checkedAt: null,
  installing: null,
  progress: null,
  installError: null,
  dismissed: null,

  async init() {
    if (started) return; // StrictMode runs effects twice in dev
    started = true;
    try {
      await onUpdateEvent(handleEvent);
    } catch {
      // Without the listener the card only misses the download's progress: the install still works.
    }
    await loadSettings(); // starts the automatic checks when they are on
  },

  check({ manual = false } = {}) {
    // A new check would replace, in the backend, the update being installed.
    if (get().installing) return Promise.resolve();
    if (manual) set({ dismissed: null });
    if (inflight) return inflight;

    set({ checking: true });
    inflight = runCheck(++checkSeq).finally(() => {
      inflight = null;
      set({ checking: false });
    });
    return inflight;
  },

  async install() {
    if (get().installing) return;
    // Let a running check finish first: it may change the update the backend keeps.
    if (inflight) await inflight;
    if (!get().available || get().installing) return;
    ++checkSeq;
    set({ installing: "downloading", progress: null, installError: null, dismissed: null });
    try {
      await api.updateInstall();
      // The app quits and restarts as the installer runs: this line is seldom reached.
      set({ installing: "installing" });
    } catch (error) {
      set({ installing: null, progress: null, installError: errorText(error) });
    }
  },

  async setAutoCheck(enabled) {
    const settings = get().settings;
    if (!settings || settings.autoCheck === enabled) return;
    const seq = ++autoSeq;
    set({ settings: { ...settings, autoCheck: enabled } });
    if (enabled) startAuto();
    else stopAuto();
    try {
      await api.updateSetAutoCheck(enabled);
    } catch (error) {
      if (seq === autoSeq) {
        set((s) => ({ settings: s.settings && { ...s.settings, autoCheck: !enabled } }));
        if (enabled) stopAuto();
        else startAuto();
      }
      useApp.getState().notify(error);
    }
  },

  dismiss() {
    const version = get().available?.version ?? null;
    if (version) set({ dismissed: version, installError: null });
  },
}));

// The backend writes its errors in the language of the moment: ask again when the language
// changes, so Settings never mixes two languages.
useI18n.subscribe(({ lang }, previous) => {
  if (lang === previous.lang) return;
  const { settingsError, lastCheck } = useUpdates.getState();
  if (!settingsError && lastCheck !== "error") return;
  void backendLanguage().then(() => {
    const updates = useUpdates.getState();
    if (updates.settingsError) void loadSettings();
    if (updates.lastCheck === "error") void updates.check();
  });
});
