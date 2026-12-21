import { openUrl } from "@tauri-apps/plugin-opener";
import { CircleCheck, Download, History, RefreshCw, ShieldCheck, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { i18n, useT } from "../i18n";
import { runningFor, useEngines } from "../lib/engines";
import { bytes, since } from "../lib/format";
import { KNOWLEDGE_SUBJECT, useKnowledge } from "../lib/knowledge";
import { useApp } from "../lib/store";
import type { DataSource } from "../lib/types";
import { Button, type Option, Segmented } from "./controls";
import { TaskProgress } from "./Tasks";
import { useNow } from "./ui";

/**
 * "2026-12-21" as a date of the UI language. Read as a local day: parsing it as an instant
 * would show the day before west of Greenwich.
 */
function day(iso: string): string {
  const [y, m, d] = iso.split("-").map(Number);
  if (!y || !m || !d) return iso;
  return new Date(y, m - 1, d).toLocaleDateString(i18n().locale, { day: "numeric", month: "short", year: "numeric" });
}

/**
 * Settings → Software versions: the table models check before stating a version. Downloaded
 * only when the user asks, then kept up to date in the background if they leave that on.
 */
export function VersionsSection() {
  const { t, tn } = useT();
  const status = useKnowledge((s) => s.status);
  const loadError = useKnowledge((s) => s.loadError);
  const checking = useKnowledge((s) => s.checking);
  const upToDate = useKnowledge((s) => s.upToDate);
  const task = useEngines((s) => runningFor(s.tasks, KNOWLEDGE_SUBJECT));
  const notify = useApp((s) => s.notify);
  const inform = useApp((s) => s.inform);
  const now = useNow(30_000);

  const installed = status?.installed ?? null;
  useEffect(() => {
    // Without a table, the manifest says how big the download is (the backend skips it when
    // automatic updates are off).
    void useKnowledge.getState().load(!useKnowledge.getState().status?.installed);
  }, []);

  const busy = task !== undefined || !!status?.updating;
  const latest = status?.latest ?? null;
  const sources = installed?.sources.length ? installed.sources : (latest?.sources ?? []);

  const run = (action: () => Promise<void>) => () => void action().catch(notify);
  const install = run(() => useKnowledge.getState().install());
  const update = run(() => useKnowledge.getState().update());
  const remove = run(async () => {
    await useKnowledge.getState().remove();
    inform(t("versions.removed"));
  });
  const setSetting = (change: { autoUpdate?: boolean; enabled?: boolean }) =>
    void useKnowledge.getState().setSettings(change).catch(notify);

  const onOff = (disabled: boolean): Option<"on" | "off">[] => [
    { value: "on", label: t("versions.on"), disabled },
    { value: "off", label: t("versions.off"), disabled },
  ];

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <History size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("versions.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("versions.intro")}</p>
        </div>
      </div>

      <div className="space-y-4 px-4 py-4">
        <div className="space-y-2">
          <div className="flex flex-wrap items-center gap-2">
            {installed ? (
              <>
                <Chip>{t("versions.tableOf", { date: day(installed.version) })}</Chip>
                <span className="text-[12px] text-faint">
                  {tn("versions.products", installed.products)} · {bytes(installed.size)}
                </span>
                <div className="ml-auto flex items-center gap-1.5">
                  <Button icon={<RefreshCw size={12} />} busy={checking} disabled={busy} onClick={update}>
                    {t("versions.checkUpdate")}
                  </Button>
                  <Button variant="ghost" icon={<Trash2 size={12} />} disabled={busy || checking} onClick={remove}>
                    {t("versions.remove")}
                  </Button>
                </div>
              </>
            ) : (
              <>
                {status && <Chip>{t("versions.notInstalled")}</Chip>}
                {latest?.size != null && (
                  <span className="text-[12px] text-faint">{t("versions.toDownload", { size: bytes(latest.size) })}</span>
                )}
                {/* Opening Settings asked for nothing: no error in red. Download tries again, and says why. */}
                {status && !latest && status.checkedAt !== null && !status.checkError && !busy && (
                  <span className="text-[12px] text-faint">{t("versions.unreachable")}</span>
                )}
                <Button
                  variant="primary"
                  className="ml-auto"
                  icon={<Download size={12} />}
                  busy={busy}
                  disabled={!status}
                  onClick={install}
                >
                  {t("versions.download")}
                </Button>
              </>
            )}
          </div>

          {task && <TaskProgress task={task} />}
          {!task && status?.updating && <p className="text-[12px] text-muted">{t("versions.updatingBackground")}</p>}

          {installed && status?.updateAvailable && latest && !busy && (
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[12px]">
              <span className="text-text">{t("versions.newer", { date: day(latest.version) })}</span>
              <Button variant="primary" className="ml-auto" disabled={checking} onClick={update}>
                {t("versions.update")}
              </Button>
            </div>
          )}
          {installed && upToDate && !status?.updateAvailable && (
            <p className="flex flex-wrap items-center gap-x-1.5 text-[12px] text-emerald-300/90">
              <CircleCheck size={13} className="shrink-0" />
              {t("versions.upToDate")}
              {status?.checkedAt != null && (
                <span className="text-faint">· {t("versions.checkedAgo", { when: since(status.checkedAt, now) })}</span>
              )}
            </p>
          )}
          {status?.checkError && !busy && <ErrorLine>{status.checkError}</ErrorLine>}
          {loadError && !status && <ErrorLine>{t("versions.loadError", { error: loadError })}</ErrorLine>}
        </div>

        <Toggle
          label={t("versions.autoUpdate")}
          hint={t("versions.autoUpdateHint")}
          value={status?.autoUpdate ?? true}
          options={onOff(!status)}
          onChange={(on) => setSetting({ autoUpdate: on })}
        />
        <Toggle
          label={t("versions.enabled")}
          hint={t("versions.enabledHint")}
          value={status?.enabled ?? true}
          options={onOff(!status)}
          onChange={(on) => setSetting({ enabled: on })}
        />

        {sources.length > 0 && (
          <div>
            <p className="text-[12px] text-muted">{t("versions.sources")}</p>
            <ul className="mt-1 space-y-0.5">
              {sources.map((source) => (
                <SourceLine key={source.id} source={source} />
              ))}
            </ul>
          </div>
        )}

        <ul className="space-y-1.5 text-[11.5px] leading-relaxed text-faint">
          <ShieldLine>
            {status?.baseUrl ? t("versions.mirror", { url: status.baseUrl }) : t("versions.privacyPages")}
          </ShieldLine>
          <ShieldLine>{t("versions.privacyLocal")}</ShieldLine>
          {!installed && <ShieldLine>{t("versions.privacyClick")}</ShieldLine>}
        </ul>
      </div>
    </section>
  );
}

function Toggle({
  label,
  hint,
  value,
  options,
  onChange,
}: {
  label: string;
  hint: string;
  value: boolean;
  options: Option<"on" | "off">[];
  onChange: (on: boolean) => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-3">
      <div className="min-w-0 flex-1">
        <p className="text-[12.5px] text-text">{label}</p>
        <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted">{hint}</p>
      </div>
      <Segmented<"on" | "off">
        label={label}
        value={value ? "on" : "off"}
        options={options}
        onChange={(v) => onChange(v === "on")}
      />
    </div>
  );
}

/** A source of the table, credited with its license: "endoflife.date — MIT · 412 items". */
function SourceLine({ source }: { source: DataSource }) {
  const { tn } = useT();
  const details = [source.license, source.items != null && tn("versions.items", source.items)].filter(Boolean);
  const link = source.url && /^https?:\/\//i.test(source.url) ? source.url : null;
  return (
    <li className="flex min-w-0 items-baseline gap-2 text-[12px]">
      {link ? (
        <button
          type="button"
          title={link}
          onClick={() => void openUrl(link)}
          className="truncate text-text underline-offset-2 hover:underline"
        >
          {source.name}
        </button>
      ) : (
        <span className="truncate text-text">{source.name}</span>
      )}
      {details.length > 0 && <span className="shrink-0 text-faint">{details.join(" · ")}</span>}
    </li>
  );
}

function Chip({ children }: { children: ReactNode }) {
  return (
    <span className="inline-flex h-6 items-center rounded-full border border-line px-2.5 text-[12px] text-muted">
      {children}
    </span>
  );
}

function ErrorLine({ children }: { children: ReactNode }) {
  return (
    <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
      <TriangleAlert size={13} className="mt-0.5 shrink-0" />
      {children}
    </p>
  );
}

function ShieldLine({ children }: { children: ReactNode }) {
  return (
    <li className="flex gap-1.5">
      <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
      <span>{children}</span>
    </li>
  );
}
