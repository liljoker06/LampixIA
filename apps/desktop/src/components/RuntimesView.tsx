import { ask } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  CircleArrowUp,
  Download,
  ExternalLink,
  Play,
  RefreshCw,
  Server,
  Square,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import { useEffect, useState } from "react";
import { runningFor, runtimeSubject, useEngines } from "../lib/engines";
import { bytes, shortDate } from "../lib/format";
import { useHub } from "../lib/hub";
import type { RuntimeStatus } from "../lib/types";
import { Button, EmptyState, Pill, Spinner } from "./controls";
import { HardwareChip } from "./Hardware";
import { InstalledModels } from "./LocalModels";
import { TaskProgress } from "./Tasks";
import { IconButton, cx } from "./ui";

/** Runtimes ("moteurs") that run the models, and the models installed for them. */
export function RuntimesView() {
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
      <header className="flex h-12 shrink-0 items-center gap-3 px-5">
        <span className="font-medium">Moteurs</span>
        <IconButton title="Actualiser" onClick={() => void refreshRuntimes()}>
          <RefreshCw size={13} className={loading ? "animate-spin" : undefined} />
        </IconButton>
        <div className="ml-auto">
          <HardwareChip />
        </div>
      </header>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
        <div className="mx-auto max-w-4xl space-y-6">
          <p className="text-[12.5px] leading-relaxed text-muted">
            Les moteurs font tourner les modèles. LampixIA embarque llama.cpp (rien à installer sur le système, CPU
            ou GPU au choix) et sait aussi installer et piloter Ollama, LM Studio et vLLM.
          </p>

          {runtimes.length === 0 ? (
            error ? (
              <EmptyState
                icon={<TriangleAlert size={24} />}
                title="Impossible de lire l'état des moteurs"
                action={
                  <Button icon={<RefreshCw size={13} />} onClick={() => void refreshRuntimes()} busy={loading}>
                    Réessayer
                  </Button>
                }
              >
                {error}
              </EmptyState>
            ) : (
              <div className="flex items-center justify-center gap-2 py-10 text-muted">
                <Spinner /> Détection des moteurs…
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
  const llama = runtime.id === "llama-cpp";
  const busy = !!task || !!pending;

  async function confirmInstall() {
    const yes = await ask(
      `LampixIA va installer ${runtime.name} sur ce système${runtime.managed ? "" : " avec le gestionnaire de paquets"}. Continuer ?`,
      { title: "LampixIA", kind: "info", okLabel: "Installer", cancelLabel: "Annuler" },
    );
    if (yes) await install(runtime.id);
  }

  async function confirmUninstall() {
    const what = llama
      ? "llama.cpp sera retiré du dossier de LampixIA. Tes modèles téléchargés sont conservés."
      : `${runtime.name} sera désinstallé de ce système. Les modèles qu'il a téléchargés peuvent rester sur le disque.`;
    const yes = await ask(`Désinstaller ${runtime.name} ? ${what}`, {
      title: "LampixIA",
      kind: "warning",
      okLabel: "Désinstaller",
      cancelLabel: "Annuler",
    });
    if (yes) await uninstall(runtime.id);
  }

  const canUninstall = runtime.installed && (runtime.canInstall || runtime.managed);

  return (
    <section className={cx("rounded-xl border border-line bg-panel p-4", !runtime.supported && "opacity-80")}>
      <div className="flex items-start gap-3">
        <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-lg bg-elev text-muted">
          <Server size={15} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-[13.5px] font-medium">{runtime.name}</h3>
            <StatePill runtime={runtime} />
            {runtime.managed && (
              <Pill className="border-accent/40 text-accent" title="Installé dans le dossier de LampixIA, sans toucher au système">
                Intégré
              </Pill>
            )}
            {runtime.version && <span className="text-[11.5px] text-faint">{/^\d/.test(runtime.version) ? `v${runtime.version}` : runtime.version}</span>}
            <IconButton className="ml-auto size-6" title={runtime.website} onClick={() => void openUrl(runtime.website)}>
              <ExternalLink size={12} />
            </IconButton>
          </div>
          <p className="mt-1 text-[12.5px] leading-relaxed text-muted">{runtime.summary}</p>
          {runtime.detail && <p className="mt-1 text-[11.5px] text-faint">{runtime.detail}</p>}
          {runtime.updateAvailable && (
            <p className="mt-1 flex items-center gap-1 text-[11.5px] text-accent">
              <CircleArrowUp size={12} /> Mise à jour disponible : {runtime.updateAvailable}
            </p>
          )}

          {!runtime.supported && runtime.unsupportedReason && (
            <p className="mt-2 rounded-lg border border-amber-500/30 bg-amber-500/[0.06] px-3 py-2 text-[12px] leading-relaxed text-amber-100/90">
              {runtime.unsupportedReason}
            </p>
          )}
          {runtime.supported && !runtime.installed && !runtime.canInstall && runtime.installHint && (
            <div className="mt-2 rounded-lg border border-line bg-bg px-3 py-2 text-[12px] text-muted">
              <p>Installation manuelle :</p>
              <pre className="selectable mt-1 font-mono text-[11.5px] whitespace-pre-wrap text-text">{runtime.installHint}</pre>
            </div>
          )}

          {task && <TaskProgress task={task} className="mt-3" />}

          {llama && runtime.supported && <LlamaBuilds runtime={runtime} busy={busy} />}

          <div className="mt-3 flex flex-wrap items-center gap-2 empty:hidden">
            {!llama && runtime.supported && !runtime.installed && runtime.canInstall && (
              <Button variant="primary" icon={<Download size={12} />} disabled={busy} onClick={() => void confirmInstall()}>
                Installer
              </Button>
            )}
            {runtime.installed && runtime.updateAvailable && (runtime.canInstall || runtime.managed) && (
              <Button icon={<CircleArrowUp size={12} />} disabled={busy} onClick={() => void update(runtime.id)}>
                Mettre à jour
              </Button>
            )}
            {runtime.installed && runtime.canStart && !runtime.running && (
              <Button icon={<Play size={12} />} disabled={!!task} busy={pending === "start"} onClick={() => void start(runtime.id)}>
                Démarrer
              </Button>
            )}
            {runtime.installed && runtime.canStart && runtime.running && (
              <Button icon={<Square size={11} />} disabled={!!task} busy={pending === "stop"} onClick={() => void stop(runtime.id)}>
                Arrêter
              </Button>
            )}
            {canUninstall && (
              <Button variant="danger" icon={<Trash2 size={12} />} disabled={busy} onClick={() => void confirmUninstall()}>
                Désinstaller
              </Button>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}

function StatePill({ runtime }: { runtime: RuntimeStatus }) {
  if (!runtime.supported) return <Pill className="text-faint">Non pris en charge ici</Pill>;
  if (!runtime.installed) return <Pill className="text-faint">Non installé</Pill>;
  if (runtime.running) {
    return (
      <Pill className="border-emerald-500/30 text-emerald-300">
        <span className="size-1.5 rounded-full bg-emerald-400" /> En marche
      </Pill>
    );
  }
  return <Pill>{runtime.canStart ? "Arrêté" : "Installé"}</Pill>;
}

/** llama.cpp builds: pick the backend (CUDA, Vulkan, Metal, CPU…) before installing. */
function LlamaBuilds({ runtime, busy }: { runtime: RuntimeStatus; busy: boolean }) {
  const llama = useEngines((s) => s.llama);
  const loading = useEngines((s) => s.llamaLoading);
  const error = useEngines((s) => s.llamaError);
  const loadVariants = useEngines((s) => s.loadVariants);
  const install = useEngines((s) => s.install);
  const update = useEngines((s) => s.update);
  const [choice, setChoice] = useState<string | null>(null);
  const [changing, setChanging] = useState(false);

  useEffect(() => {
    if (!useEngines.getState().llama) void loadVariants();
  }, [loadVariants]);

  const installed = llama?.installed ?? null;
  const picking = !runtime.installed || changing;
  const fallback = llama?.variants.find((v) => v.recommended)?.id ?? llama?.variants[0]?.id ?? null;
  const selected = choice ?? (installed && llama?.variants.some((v) => v.id === installed.variant) ? installed.variant : fallback);
  const newer = installed && llama && llama.tag !== installed.tag && !runtime.updateAvailable;

  if (!picking) {
    return (
      <div className="mt-2 flex flex-wrap items-center gap-2 text-[12px] text-muted">
        {installed && (
          <span>
            Build <span className="font-mono text-text">{installed.tag}</span> · {installed.backend}
          </span>
        )}
        {newer && (
          <>
            <span className="text-accent">· build {llama?.tag} disponible</span>
            <Button className="h-6 px-2" icon={<CircleArrowUp size={12} />} disabled={busy} onClick={() => void update("llama-cpp")}>
              Mettre à jour
            </Button>
          </>
        )}
        <Button variant="ghost" className="h-6 px-2" disabled={busy} onClick={() => setChanging(true)}>
          Changer de variante
        </Button>
      </div>
    );
  }

  return (
    <div className="mt-3 rounded-lg border border-line bg-bg p-2">
      <div className="flex items-center px-1 pb-1.5 text-[11px] text-faint">
        <span>
          Variante à installer{llama ? ` · build ${llama.tag}` : ""}
          {llama?.publishedAt ? ` du ${shortDate(llama.publishedAt)}` : ""}
        </span>
        {loading && <Spinner size={11} className="ml-2" />}
        {changing && (
          <button type="button" className="ml-auto hover:text-text" onClick={() => setChanging(false)}>
            Annuler
          </button>
        )}
      </div>

      {error && !llama && (
        <div className="flex items-center gap-2 px-1 py-2 text-[12px] text-red-300/90">
          <span className="selectable min-w-0 flex-1 break-words">Impossible de lister les builds : {error}</span>
          <Button className="shrink-0" icon={<RefreshCw size={12} />} onClick={() => void loadVariants()}>
            Réessayer
          </Button>
        </div>
      )}
      {llama && llama.variants.length === 0 && (
        <p className="px-1 py-2 text-[12px] text-faint">Aucune build disponible pour ce système.</p>
      )}

      <div className="space-y-0.5">
        {llama?.variants.map((v) => (
          <label
            key={v.id}
            className={cx(
              "flex cursor-default items-start gap-2.5 rounded-md px-2 py-1.5",
              selected === v.id ? "bg-elev" : "hover:bg-hover/60",
            )}
          >
            <input
              type="radio"
              name="llama-variant"
              className="mt-0.5 accent-accent"
              checked={selected === v.id}
              onChange={() => setChoice(v.id)}
            />
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-center gap-1.5 text-[12.5px] text-text">
                {v.label}
                {v.recommended && <Pill className="border-accent/40 text-accent">Conseillé</Pill>}
                {installed?.variant === v.id && <Pill className="border-emerald-500/30 text-emerald-300">Installé</Pill>}
              </span>
              {v.note && <span className="mt-0.5 block text-[11.5px] leading-snug text-faint">{v.note}</span>}
            </span>
            <span className="shrink-0 text-[11.5px] text-muted">{bytes(v.size)}</span>
          </label>
        ))}
      </div>

      {llama && llama.variants.length > 0 && (
        <div className="flex justify-end px-1 pt-2">
          <Button
            variant="primary"
            icon={<Download size={12} />}
            disabled={busy || !selected}
            onClick={() => {
              if (!selected) return;
              setChanging(false);
              void install("llama-cpp", selected);
            }}
          >
            {runtime.installed ? "Installer cette variante" : "Installer llama.cpp"}
          </Button>
        </div>
      )}
    </div>
  );
}
