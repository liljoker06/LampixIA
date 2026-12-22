import { ask } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  CircleArrowUp,
  Download,
  ExternalLink,
  Image,
  Mic,
  Play,
  RefreshCw,
  Server,
  Square,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { IMAGE_ENGINE, VOICE_ENGINE, isBuiltIn, runningFor, runtimeSubject, useEngines } from "../lib/engines";
import { bytes, shortDate } from "../lib/format";
import { useHub } from "../lib/hub";
import type { RuntimeStatus } from "../lib/types";
import { Button, EmptyState, Pill, Spinner } from "./controls";
import { HardwareChip } from "./Hardware";
import { InstalledModels } from "./LocalModels";
import { TaskProgress } from "./Tasks";
import { IconButton, cx } from "./ui";

/** Runtimes that run the models, and the models installed for them. */
export function RuntimesView() {
  const { t } = useT();
  const runtimes = useEngines((s) => s.runtimes);
  const loading = useEngines((s) => s.runtimesLoading);
  const error = useEngines((s) => s.runtimesError);
  const refreshRuntimes = useEngines((s) => s.refreshRuntimes);

  useEffect(() => {
    const engines = useEngines.getState();
    void engines.refreshRuntimes();
    void engines.refreshLocal();
    void engines.refreshServer();
    void useHub.getState().loadHardware();
  }, []);

  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <header className="view-header flex h-12 shrink-0 items-center gap-3 px-5">
        <span className="font-medium">{t("runtimes.title")}</span>
        <IconButton title={t("common.refresh")} onClick={() => void refreshRuntimes()}>
          <RefreshCw size={13} className={loading ? "animate-spin" : undefined} />
        </IconButton>
        <div className="ml-auto">
          <HardwareChip />
        </div>
      </header>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
        <div className="mx-auto max-w-4xl space-y-6">
          <p className="text-[12.5px] leading-relaxed text-muted">{t("runtimes.intro")}</p>

          {runtimes.length === 0 ? (
            error ? (
              <EmptyState
                icon={<TriangleAlert size={24} />}
                title={t("runtimes.loadError")}
                action={
                  <Button icon={<RefreshCw size={13} />} onClick={() => void refreshRuntimes()} busy={loading}>
                    {t("common.retry")}
                  </Button>
                }
              >
                {error}
              </EmptyState>
            ) : (
              <div className="flex items-center justify-center gap-2 py-10 text-muted">
                <Spinner /> {t("runtimes.detecting")}
              </div>
            )
          ) : (
            <div className="space-y-3">
              {runtimes.map((runtime) => (
                <RuntimeCard key={runtime.id} runtime={runtime} />
              ))}
            </div>
          )}

          <InstalledModels />
        </div>
      </div>
    </main>
  );
}

function RuntimeCard({ runtime }: { runtime: RuntimeStatus }) {
  const task = useEngines((s) => runningFor(s.tasks, runtimeSubject(runtime.id)));
  const pending = useEngines((s) => s.pending[runtime.id]);
  const { install, uninstall, update, start, stop } = useEngines.getState();
  const { t } = useT();
  // On a Mac, the one that takes dictation comes from Homebrew.
  const builtIn = isBuiltIn(runtime.id) && runtime.managed;
  const pictures = runtime.id === IMAGE_ENGINE;
  const voice = runtime.id === VOICE_ENGINE;
  const busy = !!task || !!pending;

  async function confirmInstall() {
    const yes = await ask(
      t(runtime.managed ? "runtimes.confirmInstall" : "runtimes.confirmInstallPackage", { name: runtime.name }),
      { title: "Djinio", kind: "info", okLabel: t("common.install"), cancelLabel: t("common.cancel") },
    );
    if (yes) await install(runtime.id);
  }

  async function confirmUninstall() {
    const message = t(builtIn ? "runtimes.confirmUninstallBuiltIn" : "runtimes.confirmUninstallSystem", {
      name: runtime.name,
    });
    const yes = await ask(message, {
      title: "Djinio",
      kind: "warning",
      okLabel: t("common.uninstall"),
      cancelLabel: t("common.cancel"),
    });
    if (yes) await uninstall(runtime.id);
  }

  const canUninstall = runtime.installed && (runtime.canInstall || runtime.managed);

  return (
    <section className={cx("rounded-xl border border-line bg-panel p-4", !runtime.supported && "opacity-80")}>
      <div className="flex items-start gap-3">
        <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-lg bg-elev text-muted">
          {pictures ? <Image size={15} /> : voice ? <Mic size={15} /> : <Server size={15} />}
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-[13.5px] font-medium">{runtime.name}</h3>
            <StatePill runtime={runtime} />
            {runtime.managed && (
              <Pill className="border-accent/40 text-accent" title={t("runtimes.builtInHint")}>
                {t("runtimes.builtIn")}
              </Pill>
            )}
            {pictures && <Pill title={t("runtimes.picturesHint")}>{t("runtimes.pictures")}</Pill>}
            {voice && <Pill title={t("runtimes.voiceHint")}>{t("runtimes.voice")}</Pill>}
            {runtime.version && <span className="text-[11.5px] text-faint">{/^\d/.test(runtime.version) ? `v${runtime.version}` : runtime.version}</span>}
            <IconButton className="ml-auto size-6" title={runtime.website} onClick={() => void openUrl(runtime.website)}>
              <ExternalLink size={12} />
            </IconButton>
          </div>
          <p className="mt-1 text-[12.5px] leading-relaxed text-muted">{runtime.summary}</p>
          {runtime.detail && <p className="mt-1 text-[11.5px] text-faint">{runtime.detail}</p>}
          {runtime.updateAvailable && (
            <p className="mt-1 flex items-center gap-1 text-[11.5px] text-accent">
              <CircleArrowUp size={12} /> {t("runtimes.updateAvailable", { version: runtime.updateAvailable })}
            </p>
          )}

          {!runtime.supported && runtime.unsupportedReason && (
            <p className="mt-2 rounded-lg border border-amber-500/30 bg-amber-500/[0.06] px-3 py-2 text-[12px] leading-relaxed text-amber-100/90">
              {runtime.unsupportedReason}
            </p>
          )}
          {runtime.supported && !runtime.installed && !runtime.canInstall && runtime.installHint && (
            <div className="mt-2 rounded-lg border border-line bg-bg px-3 py-2 text-[12px] text-muted">
              <p>{t("runtimes.manualInstall")}</p>
              <pre className="selectable mt-1 font-mono text-[11.5px] whitespace-pre-wrap text-text">{runtime.installHint}</pre>
            </div>
          )}

          {task && <TaskProgress task={task} className="mt-3" />}

          {builtIn && runtime.supported && <Builds runtime={runtime} busy={busy} />}

          <div className="mt-3 flex flex-wrap items-center gap-2 empty:hidden">
            {!builtIn && runtime.supported && !runtime.installed && runtime.canInstall && (
              <Button variant="primary" icon={<Download size={12} />} disabled={busy} onClick={() => void confirmInstall()}>
                {t("common.install")}
              </Button>
            )}
            {runtime.installed && runtime.updateAvailable && (runtime.canInstall || runtime.managed) && (
              <Button icon={<CircleArrowUp size={12} />} disabled={busy} onClick={() => void update(runtime.id)}>
                {t("common.update")}
              </Button>
            )}
            {runtime.installed && runtime.canStart && !runtime.running && (
              <Button icon={<Play size={12} />} disabled={!!task} busy={pending === "start"} onClick={() => void start(runtime.id)}>
                {t("common.start")}
              </Button>
            )}
            {/* A built-in one starts by loading a model. */}
            {runtime.installed && (runtime.canStart || builtIn) && runtime.running && (
              <Button icon={<Square size={11} />} disabled={!!task} busy={pending === "stop"} onClick={() => void stop(runtime.id)}>
                {t("common.stop")}
              </Button>
            )}
            {canUninstall && (
              <Button variant="danger" icon={<Trash2 size={12} />} disabled={busy} onClick={() => void confirmUninstall()}>
                {t("common.uninstall")}
              </Button>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}

function StatePill({ runtime }: { runtime: RuntimeStatus }) {
  const { t } = useT();
  if (!runtime.supported) return <Pill className="text-faint">{t("runtimes.unsupported")}</Pill>;
  if (!runtime.installed) return <Pill className="text-faint">{t("runtimes.notInstalled")}</Pill>;
  if (runtime.running) {
    return (
      <Pill className="border-emerald-500/30 text-emerald-300">
        <span className="size-1.5 rounded-full bg-emerald-400" /> {t("runtimes.running")}
      </Pill>
    );
  }
  return <Pill>{t(runtime.canStart ? "runtimes.stopped" : "runtimes.installed")}</Pill>;
}

/** The builds of a built-in runtime: pick the backend (CUDA, Vulkan, Metal, CPU…) before installing. */
function Builds({ runtime, busy }: { runtime: RuntimeStatus; busy: boolean }) {
  const { id } = runtime;
  const builds = useEngines((s) => s.variants[id]);
  const loading = useEngines((s) => s.variantsLoading[id]);
  const error = useEngines((s) => s.variantsError[id]);
  const loadVariants = useEngines((s) => s.loadVariants);
  const install = useEngines((s) => s.install);
  const update = useEngines((s) => s.update);
  const [choice, setChoice] = useState<string | null>(null);
  const [changing, setChanging] = useState(false);
  const { t } = useT();

  useEffect(() => {
    if (!useEngines.getState().variants[id]) void loadVariants(id);
  }, [id, loadVariants]);

  const installed = builds?.installed ?? null;
  const picking = !runtime.installed || changing;
  const fallback = builds?.variants.find((v) => v.recommended)?.id ?? builds?.variants[0]?.id ?? null;
  const selected = choice ?? (installed && builds?.variants.some((v) => v.id === installed.variant) ? installed.variant : fallback);
  const newer = installed && builds && builds.tag !== installed.tag && !runtime.updateAvailable;

  if (!picking) {
    return (
      <div className="mt-2 flex flex-wrap items-center gap-2 text-[12px] text-muted">
        {installed && (
          <span>
            {t("runtimes.build")} <span className="font-mono text-text">{installed.tag}</span> · {installed.backend}
          </span>
        )}
        {newer && (
          <>
            <span className="text-accent">{t("runtimes.newerBuild", { tag: builds?.tag ?? "" })}</span>
            <Button className="h-6 px-2" icon={<CircleArrowUp size={12} />} disabled={busy} onClick={() => void update(id)}>
              {t("common.update")}
            </Button>
          </>
        )}
        <Button variant="ghost" className="h-6 px-2" disabled={busy} onClick={() => setChanging(true)}>
          {t("runtimes.changeVariant")}
        </Button>
      </div>
    );
  }

  return (
    <div className="mt-3 rounded-lg border border-line bg-bg p-2">
      <div className="flex items-center px-1 pb-1.5 text-[11px] text-faint">
        <span>
          {!builds
            ? t("runtimes.variantToInstall")
            : builds.publishedAt
              ? t("runtimes.variantToInstallBuildDate", { tag: builds.tag, date: shortDate(builds.publishedAt) })
              : t("runtimes.variantToInstallBuild", { tag: builds.tag })}
        </span>
        {loading && <Spinner size={11} className="ml-2" />}
        {changing && (
          <button type="button" className="ml-auto hover:text-text" onClick={() => setChanging(false)}>
            {t("common.cancel")}
          </button>
        )}
      </div>

      {error && !builds && (
        <div className="flex items-center gap-2 px-1 py-2 text-[12px] text-red-300/90">
          <span className="selectable min-w-0 flex-1 break-words">{t("runtimes.buildsError", { error })}</span>
          <Button className="shrink-0" icon={<RefreshCw size={12} />} onClick={() => void loadVariants(id)}>
            {t("common.retry")}
          </Button>
        </div>
      )}
      {builds && builds.variants.length === 0 && (
        <p className="px-1 py-2 text-[12px] text-faint">{t("runtimes.noBuild")}</p>
      )}

      <div className="space-y-0.5">
        {builds?.variants.map((v) => (
          <label
            key={v.id}
            className={cx(
              "flex cursor-default items-start gap-2.5 rounded-md px-2 py-1.5",
              selected === v.id ? "bg-elev" : "hover:bg-hover/60",
            )}
          >
            <input
              type="radio"
              name={`${id}-variant`}
              className="mt-0.5 accent-accent"
              checked={selected === v.id}
              onChange={() => setChoice(v.id)}
            />
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-center gap-1.5 text-[12.5px] text-text">
                {v.label}
                {v.recommended && <Pill className="border-accent/40 text-accent">{t("runtimes.recommended")}</Pill>}
                {installed?.variant === v.id && <Pill className="border-emerald-500/30 text-emerald-300">{t("runtimes.variantInstalled")}</Pill>}
              </span>
              {v.note && <span className="mt-0.5 block text-[11.5px] leading-snug text-faint">{v.note}</span>}
            </span>
            <span className="shrink-0 text-[11.5px] text-muted">{bytes(v.size)}</span>
          </label>
        ))}
      </div>

      {builds && builds.variants.length > 0 && (
        <div className="flex justify-end px-1 pt-2">
          <Button
            variant="primary"
            icon={<Download size={12} />}
            disabled={busy || !selected}
            onClick={() => {
              if (!selected) return;
              setChanging(false);
              void install(id, selected);
            }}
          >
            {runtime.installed ? t("runtimes.installVariant") : t("runtimes.installNamed", { name: runtime.name })}
          </Button>
        </div>
      )}
    </div>
  );
}
