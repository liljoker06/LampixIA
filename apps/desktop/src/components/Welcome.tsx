import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLink, FolderOpen, Globe, HardDrive, RefreshCw } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { useT } from "../i18n";
import { api } from "../lib/api";
import { bytes, errorText } from "../lib/format";
import { useApp } from "../lib/store";
import { type Drive, type StorageInfo, useStorage } from "../lib/storage";
import { useWeb } from "../lib/web";
import { useWelcome } from "../lib/welcome";
import { Button, Spinner } from "./controls";
import { SpaceBar } from "./StorageSettings";
import { cx } from "./ui";

const PRIVACY_URL = "https://github.com/liljoker06/LampixIA/blob/main/PRIVACY.md";

/**
 * The first-launch screen. Until it is answered, nothing reaches the network on its own:
 * the update checks start only once the user chose. It also asks where the models go,
 * showing the free space of each drive.
 */
export function Welcome() {
  const { t } = useT();
  const info = useStorage((s) => s.info);
  const loadError = useStorage((s) => s.loadError);
  const loading = useStorage((s) => s.loading);
  const [updates, setUpdates] = useState(true);
  const [web, setWeb] = useState(() => useWeb.getState().enabled);
  /** The folder the models go to; `null` until the storage is read (then: where they are). */
  const [target, setTarget] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void useStorage.getState().load();
    // The saved choice (on by default): reading it is local, no check is made.
    api
      .updateSettings()
      .then((s) => setUpdates(s.autoCheck))
      .catch(() => {});
  }, []);
  useEffect(() => {
    if (info && target === null) setTarget(info.modelsDir);
  }, [info, target]);

  /** A folder chosen by hand, rather than one of the drives. */
  const picked =
    !!info && !!target && target !== info.modelsDir && !info.drives.some((d) => d.suggested === target);

  async function pickFolder() {
    const path = await open({ directory: true, title: t("storage.pickTitle") });
    if (typeof path === "string") setTarget(path);
  }

  async function start() {
    setBusy(true);
    const app = useApp.getState();
    try {
      await api.updateSetAutoCheck(updates);
    } catch (error) {
      app.notify(error);
    }
    useWeb.getState().setEnabled(web);
    if (info && target && target !== info.modelsDir) {
      try {
        await useStorage.getState().move(target);
        if (hasModels(info)) app.inform(t("storage.moving"));
      } catch (error) {
        app.notify(t("storage.moveRefused", { error: errorText(error) }));
        setBusy(false);
        return; // stays here: another drive can be chosen
      }
    }
    useWelcome.getState().finish();
  }

  return (
    <main className="flex h-full min-w-0 flex-1 justify-center overflow-y-auto px-5 py-10">
      <div className="w-full max-w-xl space-y-6">
        <header className="flex items-start gap-3">
          <img src="/logo.svg" alt="" className="size-9 shrink-0" />
          <div>
            <h1 className="text-[18px] font-medium text-text">{t("welcome.title")}</h1>
            <p className="mt-1 text-[12.5px] leading-relaxed text-muted">{t("welcome.intro")}</p>
          </div>
        </header>

        <section className="rounded-xl border border-line bg-panel">
          <h2 className="border-b border-line px-4 py-3 text-[13.5px] font-medium text-text">
            {t("welcome.onlineTitle")}
          </h2>
          <div className="space-y-4 px-4 py-4">
            <Choice
              icon={<RefreshCw size={14} />}
              title={t("welcome.updates")}
              hint={t("welcome.updatesHint")}
              value={updates}
              onChange={setUpdates}
            />
            <Choice
              icon={<Globe size={14} />}
              title={t("welcome.web")}
              hint={t("welcome.webHint")}
              value={web}
              onChange={setWeb}
            />
            <p className="text-[11.5px] leading-relaxed text-faint">{t("welcome.onDemand")}</p>
          </div>
        </section>

        <section className="rounded-xl border border-line bg-panel">
          <div className="border-b border-line px-4 py-3">
            <h2 className="text-[13.5px] font-medium text-text">{t("welcome.storageTitle")}</h2>
            <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("welcome.storageHint")}</p>
          </div>
          <div className="space-y-3 px-4 py-4">
            {info ? (
              <Drives info={info} target={target} onPick={setTarget} />
            ) : loadError ? (
              // No reason to stay stuck here: the models stay where they are, Settings can move them.
              <div className="flex flex-wrap items-center gap-2 text-[12px] leading-relaxed text-red-300/90">
                <span className="selectable min-w-0 flex-1 break-words">{t("storage.loadError", { error: loadError })}</span>
                <Button icon={<RefreshCw size={12} />} busy={loading} onClick={() => void useStorage.getState().load()}>
                  {t("common.retry")}
                </Button>
              </div>
            ) : (
              <Spinner />
            )}
            <div className="flex flex-wrap items-center gap-2">
              <Button icon={<FolderOpen size={12} />} onClick={() => void pickFolder()} disabled={!info}>
                {t("welcome.otherFolder")}
              </Button>
              {picked && (
                <span className="selectable min-w-0 break-all font-mono text-[11.5px] text-muted">{target}</span>
              )}
            </div>
            {picked && <p className="text-[11.5px] leading-relaxed text-faint">{t("storage.pickedHint")}</p>}
            {info && target && target !== info.modelsDir && hasModels(info) && (
              <p className="text-[12px] leading-relaxed text-amber-300/90">
                {t("welcome.willMove", { size: bytes(info.modelsSize) })}
              </p>
            )}
          </div>
        </section>

        <footer className="flex flex-wrap items-center gap-3">
          <button
            type="button"
            className="inline-flex items-center gap-1 text-[12px] text-muted underline-offset-2 hover:text-text hover:underline"
            onClick={() => void openUrl(PRIVACY_URL)}
          >
            {t("welcome.privacy")}
            <ExternalLink size={11} />
          </button>
          <span className="text-[11.5px] text-faint">{t("welcome.later")}</span>
          <Button variant="primary" className="ml-auto" busy={busy} disabled={!info && !loadError} onClick={() => void start()}>
            {t("welcome.start")}
          </Button>
        </footer>
      </div>
    </main>
  );
}

function hasModels(info: StorageInfo): boolean {
  return info.modelsSize > 0 || info.unfinished.length > 0;
}

function Choice({
  icon,
  title,
  hint,
  value,
  onChange,
}: {
  icon: ReactNode;
  title: string;
  hint: string;
  value: boolean;
  onChange: (value: boolean) => void;
}) {
  const { t } = useT();
  return (
    <div className="flex items-start gap-3">
      <span className="mt-0.5 text-accent">{icon}</span>
      <div className="min-w-0 flex-1">
        <p className="text-[12.5px] text-text">{title}</p>
        <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted">{hint}</p>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={value}
        aria-label={title}
        onClick={() => onChange(!value)}
        className={cx(
          "inline-flex h-6 shrink-0 items-center rounded-full border px-2.5 text-[12px] transition-colors",
          value ? "border-accent/50 bg-accent/15 text-accent" : "border-line text-muted hover:text-text",
        )}
      >
        {value ? t("welcome.on") : t("welcome.off")}
      </button>
    </div>
  );
}

function Drives({ info, target, onPick }: { info: StorageInfo; target: string | null; onPick: (path: string) => void }) {
  const { t } = useT();
  const most = info.drives.reduce<Drive | null>((best, d) => (!best || d.available > best.available ? d : best), null)?.mount;
  return (
    <ul className="space-y-2" role="radiogroup" aria-label={t("welcome.storageTitle")}>
      {info.drives.map((drive) => {
        const isCurrent = info.drive?.mount === drive.mount;
        const path = isCurrent ? info.modelsDir : drive.suggested;
        const chosen = target === path;
        return (
          <li key={drive.mount}>
            <button
              type="button"
              role="radio"
              aria-checked={chosen}
              onClick={() => onPick(path)}
              className={cx(
                "flex w-full items-start gap-3 rounded-lg border px-3 py-2 text-left transition-colors",
                chosen ? "border-accent/60 bg-accent/10" : "border-line hover:bg-hover",
              )}
            >
              <HardDrive size={14} className={cx("mt-0.5 shrink-0", chosen ? "text-accent" : "text-muted")} />
              <div className="min-w-0 flex-1 space-y-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-mono text-[12px] text-text">{drive.mount}</span>
                  {isCurrent && <span className="text-[11px] text-faint">{t("welcome.current")}</span>}
                  {most === drive.mount && info.drives.length > 1 && (
                    <span className="rounded-full bg-emerald-500/15 px-1.5 text-[10.5px] text-emerald-300">
                      {t("welcome.mostRoom")}
                    </span>
                  )}
                </div>
                <p className="truncate font-mono text-[11px] text-faint" title={path}>
                  {path}
                </p>
                <SpaceBar space={drive} />
              </div>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
