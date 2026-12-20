import { ask } from "@tauri-apps/plugin-dialog";
import { Boxes, Play, Power, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useEngines } from "../lib/engines";
import { bytes, contextLabel, params, since } from "../lib/format";
import { CONTEXTS, useHub } from "../lib/hub";
import { useApp } from "../lib/store";
import type { Device, LocalModel, OllamaModel, ServerInfo } from "../lib/types";
import { Button, DEVICE_HELP, DEVICE_LABEL, DEVICE_OPTIONS, Pill, Segmented, Select, Spinner } from "./controls";
import { useNow } from "./ui";

/** Models on disk (LampixIA library and Ollama) and the one loaded in the built-in server. */
export function InstalledModels() {
  const local = useEngines((s) => s.local);
  const loading = useEngines((s) => s.localLoading);
  const error = useEngines((s) => s.localError);
  const server = useEngines((s) => s.server);
  const setView = useApp((s) => s.setView);
  const now = useNow(60_000);

  const empty = local && local.lampix.length === 0 && local.ollama.length === 0;

  return (
    <section className="space-y-3">
      <div className="flex items-center gap-2">
        <h2 className="text-[13px] font-medium">Modèles installés</h2>
        {loading && <Spinner size={12} />}
        <Button variant="ghost" className="ml-auto" icon={<Boxes size={12} />} onClick={() => setView("hub")}>
          Trouver des modèles
        </Button>
      </div>

      {server && <LoadedServer server={server} />}

      {error && !local && <p className="selectable text-[12px] break-words text-red-300/90">{error}</p>}

      {empty && (
        <div className="rounded-xl border border-dashed border-line px-4 py-8 text-center text-[12.5px] text-muted">
          Aucun modèle installé pour l'instant.
          <br />
          Parcours les{" "}
          <button type="button" className="text-accent underline underline-offset-2" onClick={() => setView("hub")}>
            Modèles
          </button>{" "}
          pour en télécharger un qui tourne sur ta machine.
        </div>
      )}

      {local && local.lampix.length > 0 && (
        <Group title="Bibliothèque LampixIA" hint="Lancée par llama.cpp intégré">
          {local.lampix.map((model) => (
            <LampixModelRow key={model.id} model={model} now={now} />
          ))}
        </Group>
      )}

      {local && (local.ollama.length > 0 || !local.ollamaReachable) && (
        <Group title="Ollama" hint={local.ollamaReachable ? undefined : "injoignable"}>
          {!local.ollamaReachable && (
            <p className="px-3 py-3 text-[12px] text-faint">
              Ollama ne répond pas (non installé ou arrêté) : ses modèles n'apparaissent pas ici.
            </p>
          )}
          {local.ollama.map((model) => (
            <OllamaModelRow key={model.name} model={model} now={now} />
          ))}
        </Group>
      )}
    </section>
  );
}

function LoadedServer({ server }: { server: ServerInfo }) {
  const unload = useEngines((s) => s.unload);
  const model = useEngines((s) => s.local?.lampix.find((m) => m.id === server.modelId));
  const [busy, setBusy] = useState(false);

  return (
    <div className="flex items-center gap-3 rounded-xl border border-emerald-500/30 bg-emerald-500/[0.05] px-4 py-3">
      <span className="size-2 shrink-0 rounded-full bg-emerald-400" />
      <div className="min-w-0 flex-1">
        <div className="truncate text-[12.5px] text-text">
          Chargé : <span className="font-medium">{model ? `${shortRepo(model.repo)} ${model.quant}` : server.alias}</span>
        </div>
        <div className="mt-0.5 text-[11.5px] text-muted">
          {DEVICE_LABEL[server.device]} · contexte {contextLabel(server.context)} ·{" "}
          {server.gpuLayers > 0 ? `${server.gpuLayers} couches sur le GPU` : "100 % CPU"} · port {server.port}
        </div>
      </div>
      <Button
        icon={<Power size={12} />}
        busy={busy}
        onClick={() => {
          setBusy(true);
          void unload().finally(() => setBusy(false));
        }}
      >
        Décharger
      </Button>
    </div>
  );
}

function LampixModelRow({ model, now }: { model: LocalModel; now: number }) {
  const server = useEngines((s) => s.server);
  const loadingId = useEngines((s) => s.loading);
  const llama = useEngines((s) => s.runtimes.find((r) => r.id === "llama-cpp"));
  const load = useEngines((s) => s.load);
  const deleteModel = useEngines((s) => s.deleteModel);
  const hubDevice = useHub((s) => s.device);
  const hubContext = useHub((s) => s.context);
  const [form, setForm] = useState(false);

  const maxContext = model.meta?.contextLength ?? null;
  const fitting = CONTEXTS.filter((c) => maxContext === null || c <= maxContext);
  const contexts = fitting.length > 0 ? fitting : [maxContext ?? 4096];
  const [device, setDevice] = useState<Device>(hubDevice);
  const [context, setContext] = useState(() => (contexts.includes(hubContext) ? hubContext : (contexts.at(-1) ?? 4096)));

  const loaded = server?.modelId === model.id;
  const loading = loadingId === model.id;
  const noEngine = llama && !llama.installed ? "Installe d'abord llama.cpp ci-dessus." : null;

  async function remove() {
    const yes = await ask(`Supprimer ${shortRepo(model.repo)} ${model.quant} (${bytes(model.size)}) du disque ?`, {
      title: "LampixIA",
      kind: "warning",
      okLabel: "Supprimer",
      cancelLabel: "Annuler",
    });
    if (yes) await deleteModel("lampix", model.id);
  }

  return (
    <div className="px-3 py-2.5">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-[12.5px] text-text" title={model.repo}>
              {shortRepo(model.repo)}
            </span>
            <span className="shrink-0 font-mono text-[11px] text-muted">{model.quant}</span>
            {loaded && <Pill className="border-emerald-500/30 text-emerald-300">Chargé</Pill>}
          </div>
          <div className="mt-0.5 truncate text-[11px] text-faint">
            {[
              bytes(model.size),
              model.params !== null ? `${params(model.params)} paramètres` : null,
              maxContext !== null ? `contexte max ${contextLabel(maxContext)}` : null,
              `installé ${since(model.installedAt, now)}`,
            ]
              .filter(Boolean)
              .join(" · ")}
          </div>
        </div>
        {loading ? (
          <span className="flex items-center gap-1.5 text-[11.5px] text-muted">
            <Spinner size={12} /> Chargement…
          </span>
        ) : (
          !loaded && (
            <Button
              icon={<Play size={12} />}
              disabled={!!noEngine || !!loadingId}
              title={noEngine ?? "Charger ce modèle dans llama.cpp intégré"}
              onClick={() => setForm((v) => !v)}
            >
              Charger
            </Button>
          )
        )}
        <Button variant="danger" className="w-7 px-0" title="Supprimer du disque" disabled={loading} onClick={() => void remove()}>
          <Trash2 size={12} />
        </Button>
      </div>

      {form && !loaded && !loading && (
        <div className="mt-2 rounded-lg border border-line bg-bg p-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <Segmented label="Matériel" value={device} options={DEVICE_OPTIONS} onChange={setDevice} />
            <Select
              label="Taille du contexte"
              value={context}
              options={contexts.map((c) => ({ value: c, label: `Contexte ${contextLabel(c)}` }))}
              onChange={setContext}
            />
            <Button
              variant="primary"
              className="ml-auto"
              icon={<Play size={12} />}
              onClick={() => {
                setForm(false);
                void load(model.id, device, context);
              }}
            >
              {server ? "Remplacer le modèle chargé" : "Charger"}
            </Button>
          </div>
          <p className="mt-1.5 text-[11px] text-faint">
            {DEVICE_HELP[device]} Le chargement peut prendre jusqu'à une minute.
          </p>
        </div>
      )}
    </div>
  );
}

function OllamaModelRow({ model, now }: { model: OllamaModel; now: number }) {
  const deleteModel = useEngines((s) => s.deleteModel);

  async function remove() {
    const yes = await ask(`Supprimer ${model.name} (${bytes(model.size)}) d'Ollama ?`, {
      title: "LampixIA",
      kind: "warning",
      okLabel: "Supprimer",
      cancelLabel: "Annuler",
    });
    if (yes) await deleteModel("ollama", model.name);
  }

  return (
    <div className="flex items-center gap-3 px-3 py-2.5">
      <div className="min-w-0 flex-1">
        <div className="truncate text-[12.5px] text-text" title={model.name}>
          {model.name}
        </div>
        <div className="mt-0.5 truncate text-[11px] text-faint">
          {[
            bytes(model.size),
            model.parameterSize,
            model.quantization,
            model.modifiedAt ? `modifié ${since(model.modifiedAt, now)}` : null,
          ]
            .filter(Boolean)
            .join(" · ")}
        </div>
      </div>
      <Button variant="danger" className="w-7 px-0" title="Supprimer d'Ollama" onClick={() => void remove()}>
        <Trash2 size={12} />
      </Button>
    </div>
  );
}

function Group({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-panel">
      <div className="flex items-center gap-2 border-b border-line px-3 py-1.5 text-[11px] text-faint">
        <span className="font-medium text-muted">{title}</span>
        {hint && <span>· {hint}</span>}
      </div>
      <div className="divide-y divide-line">{children}</div>
    </div>
  );
}

/** "unsloth/Qwen3-8B-GGUF" → "Qwen3-8B-GGUF". */
const shortRepo = (repo: string) => repo.split("/").pop() ?? repo;
