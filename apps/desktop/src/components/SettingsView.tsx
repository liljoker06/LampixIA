import { openUrl } from "@tauri-apps/plugin-opener";
import {
  CircleCheck,
  CircleFadingArrowUp,
  ExternalLink,
  Eye,
  EyeOff,
  Globe,
  KeyRound,
  Languages,
  LogOut,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
} from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Key, LANGS, type Lang, useI18n, useT } from "../i18n";
import { errorText, shortDate, since } from "../lib/format";
import { useHub } from "../lib/hub";
import { useSettings } from "../lib/settings";
import { useApp } from "../lib/store";
import type { WebSettings, WebSource } from "../lib/types";
import { useUpdates } from "../lib/updates";
import { useWeb } from "../lib/web";
import { Button, type Option, Segmented, Slotted, Spinner } from "./controls";
import { IconButton, cx, useNow } from "./ui";

const TOKENS_URL = "https://huggingface.co/settings/tokens";

/**
 * Settings: the UI language, LampixIA's updates, where web searches go, and the optional
 * Hugging Face token for gated models.
 */
export function SettingsView() {
  const { t } = useT();
  useEffect(() => {
    void useSettings.getState().loadHf();
    void useHub.getState().loadHardware();
    void useWeb.getState().load();
  }, []);

  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-3 px-5">
        <span className="font-medium">{t("settings.title")}</span>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
        <div className="mx-auto max-w-2xl space-y-6">
          <LanguageSection />
          <UpdatesSection />
          <WebSection />
          <HuggingFaceSection />
        </div>
      </div>
    </main>
  );
}

const LANG_OPTIONS = LANGS.map(({ code, name }) => ({
  value: code,
  label: <span lang={code}>{name}</span>,
}));

function LanguageSection() {
  const { t } = useT();
  const lang = useI18n((s) => s.lang);

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <Languages size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("settings.languageTitle")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("settings.languageHint")}</p>
        </div>
      </div>

      <div className="px-4 py-4">
        <Segmented<Lang>
          label={t("settings.languageTitle")}
          value={lang}
          options={LANG_OPTIONS}
          onChange={(code) => useI18n.getState().setLang(code)}
        />
      </div>
    </section>
  );
}

function UpdatesSection() {
  const { t } = useT();
  const settings = useUpdates((s) => s.settings);
  const settingsError = useUpdates((s) => s.settingsError);
  const checking = useUpdates((s) => s.checking);
  const installing = useUpdates((s) => s.installing);
  const check = useUpdates((s) => s.check);
  const setAutoCheck = useUpdates((s) => s.setAutoCheck);

  const autoOptions: Option<"on" | "off">[] = [
    { value: "on", label: t("updates.on"), disabled: !settings },
    { value: "off", label: t("updates.off"), disabled: !settings },
  ];

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <CircleFadingArrowUp size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("updates.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("updates.intro")}</p>
        </div>
      </div>

      <div className="space-y-4 px-4 py-4">
        <div className="space-y-2">
          <div className="flex flex-wrap items-center gap-2">
            {settings && (
              <span className="inline-flex h-6 items-center rounded-full border border-line px-2.5 text-[12px] text-muted">
                {t("updates.version", { version: settings.currentVersion })}
              </span>
            )}
            <Button
              className="ml-auto"
              icon={<RefreshCw size={12} />}
              busy={checking}
              disabled={installing !== null}
              onClick={() => void check({ manual: true })}
            >
              {t("updates.checkNow")}
            </Button>
          </div>
          <CheckResult />
        </div>

        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1">
            <p className="text-[12.5px] text-text">{t("updates.autoCheck")}</p>
            <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted">{t("updates.autoCheckHint")}</p>
          </div>
          <Segmented<"on" | "off">
            label={t("updates.autoCheck")}
            value={settings?.autoCheck ? "on" : "off"}
            options={autoOptions}
            onChange={(value) => void setAutoCheck(value === "on")}
          />
        </div>

        {settingsError && !settings && (
          <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
            <TriangleAlert size={13} className="mt-0.5 shrink-0" />
            {t("updates.settingsError", { error: settingsError })}
          </p>
        )}

        <ul className="space-y-1.5 text-[11.5px] leading-relaxed text-faint">
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>{t("updates.privacy")}</span>
          </li>
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>{t("updates.signed")}</span>
          </li>
        </ul>
      </div>
    </section>
  );
}

/** What the last check found: a newer version to install, "up to date", or why it failed. */
function CheckResult() {
  const { t } = useT();
  const available = useUpdates((s) => s.available);
  const lastCheck = useUpdates((s) => s.lastCheck);
  const checkError = useUpdates((s) => s.checkError);
  const checkedAt = useUpdates((s) => s.checkedAt);
  const installing = useUpdates((s) => s.installing);
  const install = useUpdates((s) => s.install);
  const now = useNow(30_000);

  return (
    <>
      {available && (
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[12px]">
          <span className="text-text">{t("updates.available", { version: available.version })}</span>
          {available.date !== null && (
            <span className="text-faint">· {t("updates.released", { date: shortDate(available.date * 1000) })}</span>
          )}
          <Button
            variant="primary"
            className="ml-auto"
            busy={installing !== null}
            onClick={() => void install()}
          >
            {t("updates.updateAndRestart")}
          </Button>
        </div>
      )}
      {lastCheck === "upToDate" && (
        <p className="flex flex-wrap items-center gap-x-1.5 text-[12px] text-emerald-300/90">
          <CircleCheck size={13} className="shrink-0" />
          {t("updates.upToDate")}
          {checkedAt !== null && (
            <span className="text-faint">· {t("updates.checkedAgo", { when: since(checkedAt, now) })}</span>
          )}
        </p>
      )}
      {lastCheck === "error" && (
        <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {/* The backend's sentence already says the check failed, and why. */}
          {checkError}
        </p>
      )}
    </>
  );
}

/** What the last Test or Save said, shown under the source choice. */
type WebResult = { kind: "tested" } | { kind: "saved"; source: WebSource } | { kind: "error"; text: string };

/** Where web searches go: the built-in metasearch engine, or the user's own SearXNG instance. */
function WebSection() {
  const { t } = useT();
  const lang = useI18n((s) => s.lang);
  const settings = useWeb((s) => s.settings);
  const loading = useWeb((s) => s.loading);
  const loadError = useWeb((s) => s.loadError);
  const saving = useWeb((s) => s.saving);
  const load = useWeb((s) => s.load);
  const save = useWeb((s) => s.save);
  const test = useWeb((s) => s.test);
  // Picking SearXNG with no address saved yet is a choice of this form only: searches keep
  // using the built-in engine until the address is saved.
  const [picked, setPicked] = useState<WebSource | null>(null);
  /** The address typed; `null` shows the saved one. */
  const [draft, setDraft] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<WebResult | null>(null);
  /** Bumped when the address changes, so a test still answering can't speak for a new address. */
  const testSeq = useRef(0);

  // The backend writes its reasons in the language of the moment: don't leave one in another.
  useEffect(() => setResult(null), [lang]);

  const source = picked ?? settings?.source ?? "builtIn";
  const savedUrl = settings?.searxngUrl ?? "";
  const address = draft ?? savedUrl;
  const trimmed = address.trim();
  const dirty = settings?.source !== "searxng" || trimmed !== savedUrl;
  const busy = saving || testing;

  async function persist(next: WebSettings) {
    setResult(null);
    try {
      await save(next);
      setPicked(null);
      setDraft(null);
      setResult({ kind: "saved", source: next.source });
    } catch (error) {
      // A refused switch back to the built-in engine: show what is really in use.
      if (next.source === "builtIn") setPicked(null);
      setResult({ kind: "error", text: errorText(error) });
    }
  }

  function pick(value: WebSource) {
    setResult(null);
    setPicked(value);
    if (!settings || value === settings.source) return;
    // The built-in engine needs nothing more; SearXNG takes over at once with an address saved before.
    if (value === "builtIn") void persist({ source: "builtIn", searxngUrl: settings.searxngUrl ?? null });
    else if (settings.searxngUrl) void persist({ source: "searxng", searxngUrl: settings.searxngUrl });
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!trimmed || !dirty || busy) return;
    void persist({ source: "searxng", searxngUrl: trimmed });
  }

  async function runTest() {
    if (!trimmed || busy) return;
    const seq = ++testSeq.current;
    setResult(null);
    setTesting(true);
    try {
      await test(trimmed);
      if (seq === testSeq.current) setResult({ kind: "tested" });
    } catch (error) {
      if (seq === testSeq.current) setResult({ kind: "error", text: errorText(error) });
    } finally {
      setTesting(false);
    }
  }

  const options: Option<WebSource>[] = [
    { value: "builtIn", label: t("web.builtIn"), disabled: !settings || busy },
    { value: "searxng", label: t("web.searxng"), disabled: !settings || busy },
  ];

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <Globe size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("web.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("web.intro")}</p>
        </div>
      </div>

      <div className="space-y-4 px-4 py-4">
        {!settings && loading && (
          <div className="flex items-center gap-2 text-[12px] text-muted">
            <Spinner size={13} /> {t("common.loading")}
          </div>
        )}
        {!settings && !loading && loadError && (
          <div className="flex flex-wrap items-start gap-2">
            <p className="selectable flex min-w-0 flex-1 items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
              <TriangleAlert size={13} className="mt-0.5 shrink-0" />
              {t("web.loadError", { error: loadError })}
            </p>
            <Button icon={<RefreshCw size={12} />} onClick={() => void load()}>
              {t("common.retry")}
            </Button>
          </div>
        )}

        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1">
            <p className="text-[12.5px] text-text">{t("web.sourceLabel")}</p>
            <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted">
              {source === "searxng" ? t("web.searxngHint") : t("web.builtInHint")}
            </p>
          </div>
          <Segmented<WebSource> label={t("web.sourceLabel")} value={source} options={options} onChange={pick} />
        </div>

        {source === "searxng" && settings && (
          <form onSubmit={submit} className="space-y-2">
            <label className="block text-[11.5px] text-muted" htmlFor="searxng-url">
              {t("web.addressLabel")}
            </label>
            <div className="flex gap-2">
              <input
                id="searxng-url"
                type="text"
                inputMode="url"
                value={address}
                onChange={(e) => {
                  testSeq.current++;
                  setDraft(e.target.value);
                  setResult(null);
                }}
                placeholder="http://localhost:8888"
                autoComplete="off"
                spellCheck={false}
                disabled={saving}
                className="h-7 min-w-0 flex-1 rounded-md border border-line bg-bg px-2 font-mono text-[12px] text-text outline-none placeholder:text-faint focus:border-faint disabled:opacity-60"
              />
              <Button busy={testing} disabled={!trimmed || saving} onClick={() => void runTest()}>
                {t("web.test")}
              </Button>
              <Button type="submit" variant="primary" busy={saving} disabled={!trimmed || !dirty || testing}>
                {t("common.save")}
              </Button>
            </div>
            <p className="text-[11.5px] leading-relaxed text-muted">
              <Slotted
                text={t("web.jsonHint")}
                slots={{ file: <Code>settings.yml</Code>, setting: <Code>search: formats: [html, json]</Code> }}
              />
            </p>
            {settings.source !== "searxng" && (
              <p className="text-[11.5px] leading-relaxed text-faint">{t("web.notSavedYet")}</p>
            )}
          </form>
        )}

        {result && <WebResultLine result={result} />}

        <ul className="space-y-1.5 text-[11.5px] leading-relaxed text-faint">
          <ShieldLine>{t("web.privacySearch")}</ShieldLine>
          <ShieldLine>{t("web.privacyPages")}</ShieldLine>
          <ShieldLine>
            <Slotted
              text={t("web.privacyToggle")}
              slots={{ globe: <Globe size={11} className="inline-block align-[-1px] text-muted" /> }}
            />
          </ShieldLine>
        </ul>
      </div>
    </section>
  );
}

function WebResultLine({ result }: { result: WebResult }) {
  const { t } = useT();
  if (result.kind === "error") {
    return (
      <p role="alert" className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
        <TriangleAlert size={13} className="mt-0.5 shrink-0" />
        {/* The backend's sentence says what is wrong, e.g. that JSON is not enabled on the instance. */}
        {result.text}
      </p>
    );
  }
  return (
    <p className="flex items-start gap-1.5 text-[12px] leading-relaxed text-emerald-300/90">
      <CircleCheck size={13} className="mt-0.5 shrink-0" />
      {result.kind === "tested"
        ? t("web.testOk")
        : result.source === "searxng"
          ? t("web.savedSearxng")
          : t("web.savedBuiltIn")}
    </p>
  );
}

function Code({ children }: { children: ReactNode }) {
  return (
    <code className="selectable rounded border border-line bg-elev px-1 font-mono text-[11px] text-text">{children}</code>
  );
}

/** One privacy line, in the style of the other sections. */
function ShieldLine({ children }: { children: ReactNode }) {
  return (
    <li className="flex gap-1.5">
      <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
      <span>{children}</span>
    </li>
  );
}

function HuggingFaceSection() {
  const { t } = useT();
  const hf = useSettings((s) => s.hf);
  const loading = useSettings((s) => s.hfLoading);
  const loadError = useSettings((s) => s.hfError);
  const saving = useSettings((s) => s.hfSaving);
  const loadHf = useSettings((s) => s.loadHf);
  const os = useHub((s) => s.hardware?.hardware.os ?? "");

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <KeyRound size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("settings.hfTitle")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("settings.hfIntro")}</p>
        </div>
        <IconButton title={t("common.refresh")} onClick={() => void loadHf()}>
          <RefreshCw size={13} className={loading ? "animate-spin" : undefined} />
        </IconButton>
      </div>

      <div className="space-y-4 px-4 py-4">
        <Status />
        {loadError && !hf && (
          <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
            <TriangleAlert size={13} className="mt-0.5 shrink-0" />
            {t("settings.loadError", { error: loadError })}
          </p>
        )}
        <TokenForm replacing={!!hf?.set} disabled={saving} />

        <ul className="space-y-1.5 text-[11.5px] leading-relaxed text-faint">
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>{t("settings.storedIn", { keychain: t(keychainName(os)) })}</span>
          </li>
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>
              {t("settings.readOnly")}{" "}
              <button
                type="button"
                onClick={() => void openUrl(TOKENS_URL)}
                className="inline-flex items-center gap-0.5 text-accent underline underline-offset-2"
              >
                huggingface.co/settings/tokens <ExternalLink size={10} />
              </button>
              .
            </span>
          </li>
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>{t("settings.acceptTerms")}</span>
          </li>
        </ul>
      </div>
    </section>
  );
}

function Status() {
  const { t } = useT();
  const hf = useSettings((s) => s.hf);
  const loading = useSettings((s) => s.hfLoading);
  const saving = useSettings((s) => s.hfSaving);
  const clearHf = useSettings((s) => s.clearHf);
  const notify = useApp((s) => s.notify);
  const inform = useApp((s) => s.inform);

  if (!hf) {
    return loading ? (
      <div className="flex items-center gap-2 text-[12px] text-muted">
        <Spinner size={13} /> {t("settings.readingKeychain")}
      </div>
    ) : null;
  }

  async function remove() {
    try {
      await clearHf();
      inform(t("settings.removed"));
    } catch (error) {
      notify(error);
    }
  }

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <span
          className={cx(
            "inline-flex h-6 items-center gap-1.5 rounded-full border px-2.5 text-[12px]",
            hf.set ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300" : "border-line text-muted",
          )}
        >
          {hf.set && <CircleCheck size={12} />}
          {hf.set ? (hf.user ? t("settings.signedInAs", { user: hf.user }) : t("settings.saved")) : t("settings.none")}
        </span>
        {hf.set && (
          <Button variant="danger" icon={<LogOut size={12} />} busy={saving} onClick={() => void remove()}>
            {t("settings.remove")}
          </Button>
        )}
      </div>
      {hf.error && (
        <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-amber-200/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {hf.error}
        </p>
      )}
    </div>
  );
}

function TokenForm({ replacing, disabled }: { replacing: boolean; disabled: boolean }) {
  const { t } = useT();
  const saveHf = useSettings((s) => s.saveHf);
  const inform = useApp((s) => s.inform);
  // Local to this form only: cleared as soon as the backend has it.
  const [token, setToken] = useState("");
  const [visible, setVisible] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const saving = useSettings((s) => s.hfSaving);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const value = token.trim();
    if (!value) return;
    setError(null);
    try {
      const status = await saveHf(value);
      setToken("");
      setVisible(false);
      inform(status.user ? t("settings.savedToastUser", { user: status.user }) : t("settings.savedToast"));
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <form onSubmit={(e) => void submit(e)} className="space-y-2">
      <label className="block text-[11.5px] text-muted" htmlFor="hf-token">
        {replacing ? t("settings.replace") : t("settings.accessToken")}
      </label>
      <div className="flex gap-2">
        <div className="flex min-w-0 flex-1 items-center rounded-md border border-line bg-bg focus-within:border-faint">
          <input
            id="hf-token"
            type={visible ? "text" : "password"}
            value={token}
            onChange={(e) => {
              setToken(e.target.value);
              setError(null);
            }}
            placeholder="hf_…"
            autoComplete="off"
            spellCheck={false}
            disabled={disabled}
            className="h-7 min-w-0 flex-1 bg-transparent px-2 font-mono text-[12px] text-text outline-none placeholder:text-faint"
          />
          <IconButton
            className="mr-0.5 size-6"
            title={visible ? t("settings.hide") : t("settings.show")}
            onClick={() => setVisible((v) => !v)}
          >
            {visible ? <EyeOff size={13} /> : <Eye size={13} />}
          </IconButton>
        </div>
        <Button type="submit" variant="primary" busy={saving} disabled={!token.trim()}>
          {t("settings.checkAndSave")}
        </Button>
      </div>
      {error && (
        <p role="alert" className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {error}
        </p>
      )}
    </form>
  );
}

/** Where the backend keeps the token, in the words of each OS. */
function keychainName(os: string): Key {
  if (/win/i.test(os)) return "settings.keychainWindows";
  if (/mac|darwin|os x/i.test(os)) return "settings.keychainMac";
  if (/linux|ubuntu|debian|fedora|arch/i.test(os)) return "settings.keychainLinux";
  return "settings.keychainAny";
}
