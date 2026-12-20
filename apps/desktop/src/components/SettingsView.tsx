import { openUrl } from "@tauri-apps/plugin-opener";
import {
  CircleCheck,
  CircleFadingArrowUp,
  ExternalLink,
  Eye,
  EyeOff,
  KeyRound,
  Languages,
  LogOut,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
} from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { type Key, LANGS, type Lang, useI18n, useT } from "../i18n";
import { errorText, shortDate, since } from "../lib/format";
import { useHub } from "../lib/hub";
import { useSettings } from "../lib/settings";
import { useApp } from "../lib/store";
import { useUpdates } from "../lib/updates";
import { Button, type Option, Segmented, Spinner } from "./controls";
import { IconButton, cx, useNow } from "./ui";

const TOKENS_URL = "https://huggingface.co/settings/tokens";

/** Settings: the UI language, LampixIA's updates, and the optional Hugging Face token for gated models. */
export function SettingsView() {
  const { t } = useT();
  useEffect(() => {
    void useSettings.getState().loadHf();
    void useHub.getState().loadHardware();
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
