import { Download, Heart, Lock, RefreshCw, Search, SearchX, WifiOff } from "lucide-react";
import { useEffect } from "react";
import { useEngines } from "../lib/engines";
import { activeParams, bytes, contextLabel, count, params, since } from "../lib/format";
import { CONTEXTS, useHub } from "../lib/hub";
import type { HubHit, SortBy } from "../lib/types";
import {
  Button,
  DEVICE_HELP,
  DEVICE_OPTIONS,
  EmptyState,
  FitBadge,
  Pill,
  Segmented,
  Select,
  Spinner,
} from "./controls";
import { HardwareChip } from "./Hardware";
import { ModelDrawer } from "./ModelDrawer";
import { cx, useNow } from "./ui";

const SORT_OPTIONS: { value: SortBy; label: string }[] = [
  { value: "trending", label: "Tendances" },
  { value: "downloads", label: "Téléchargements" },
  { value: "recent", label: "Récents" },
  { value: "likes", label: "J'aime" },
];

const CONTEXT_OPTIONS = CONTEXTS.map((c) => ({ value: c, label: `Contexte ${contextLabel(c)}` }));

/** The model hub: live search on Hugging Face, with what runs on this machine. */
export function HubView() {
  const text = useHub((s) => s.text);
  const sort = useHub((s) => s.sort);
  const context = useHub((s) => s.context);
  const device = useHub((s) => s.device);
  const setText = useHub((s) => s.setText);
  const setSort = useHub((s) => s.setSort);
  const setContext = useHub((s) => s.setContext);
  const setDevice = useHub((s) => s.setDevice);
  const search = useHub((s) => s.search);
  const openId = useHub((s) => s.openId);
  const open = useHub((s) => s.open);

  useEffect(() => {
    if (!useHub.getState().searched) void search();
    // Installed marks and the Ollama target depend on these.
    void useEngines.getState().refreshLocal();
    void useEngines.getState().refreshRuntimes();
  }, [search]);

  useEffect(() => {
    if (!openId) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && open(null);
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [openId, open]);

  return (
    <main className="relative flex min-w-0 flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-3 px-5">
        <span className="font-medium">Modèles</span>
        <span className="truncate text-[12px] text-faint">Les derniers modèles open-weight, en direct de Hugging Face</span>
        <div className="ml-auto">
          <HardwareChip />
        </div>
      </header>

      <div className="shrink-0 space-y-2 px-5 pb-3">
        <div className="flex flex-wrap items-center gap-2">
          <label className="flex h-8 min-w-60 flex-1 items-center gap-2 rounded-lg border border-line bg-panel px-2.5 text-muted focus-within:border-faint">
            <Search size={14} className="shrink-0" />
            <input
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && void search()}
              placeholder="Rechercher un modèle (qwen, llama, coder…)"
              className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-faint"
            />
          </label>
          <Segmented label="Trier par" value={sort} options={SORT_OPTIONS} onChange={setSort} />
          <Select label="Taille du contexte" value={context} options={CONTEXT_OPTIONS} onChange={setContext} />
          <Segmented label="Matériel" value={device} options={DEVICE_OPTIONS} onChange={setDevice} />
        </div>
        <p className="text-[11.5px] text-faint">
          {DEVICE_HELP[device]} Le GPU n'est jamais imposé. Les verdicts tiennent compte du contexte choisi.
        </p>
      </div>

      <Results />

      {openId && <ModelDrawer />}
    </main>
  );
}

function Results() {
  const hits = useHub((s) => s.hits);
  const searching = useHub((s) => s.searching);
  const searched = useHub((s) => s.searched);
  const error = useHub((s) => s.searchError);
  const text = useHub((s) => s.text);
  const search = useHub((s) => s.search);
  const now = useNow(60_000);

  if (error) {
    // "Hugging Face a répondu 4xx/5xx" means the network works: the request failed.
    const answered = /a répondu \d{3}/.test(error);
    return (
      <EmptyState
        icon={<WifiOff size={26} />}
        title={answered ? "Hugging Face a refusé la recherche" : "Impossible de joindre Hugging Face"}
        action={
          <Button icon={<RefreshCw size={13} />} onClick={() => void search()} busy={searching}>
            Réessayer
          </Button>
        }
      >
        {answered
          ? "Réessaie dans un instant : le service peut être surchargé. "
          : "Vérifie ta connexion internet. "}
        Les modèles déjà installés restent utilisables hors ligne.
        <span className="mt-2 block text-[11.5px] text-faint">{error}</span>
      </EmptyState>
    );
  }

  if (!searched) {
    return (
      <div className="flex flex-1 items-center justify-center gap-2 text-muted">
        <Spinner /> Recherche des modèles…
      </div>
    );
  }

  if (hits.length === 0) {
    return (
      <EmptyState icon={<SearchX size={26} />} title="Aucun modèle trouvé">
        {text.trim()
          ? `Aucun modèle GGUF ne correspond à « ${text.trim()} ». Essaie un autre nom ou une famille (qwen, gemma, mistral…).`
          : "Aucun modèle GGUF pour l'instant."}
      </EmptyState>
    );
  }

  return (
    <div className={cx("min-h-0 flex-1 overflow-y-auto px-5 pb-5 transition-opacity", searching && "opacity-60")}>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(270px,1fr))] gap-3">
        {hits.map((hit) => (
          <ModelCard key={hit.model.id} hit={hit} now={now} />
        ))}
      </div>
    </div>
  );
}

function ModelCard({ hit, now }: { hit: HubHit; now: number }) {
  const open = useHub((s) => s.open);
  const selected = useHub((s) => s.openId === hit.model.id);
  const { model } = hit;

  return (
    <button
      type="button"
      onClick={() => open(model.id)}
      className={cx(
        "flex min-w-0 flex-col rounded-xl border bg-panel p-3.5 text-left transition-colors",
        selected ? "border-accent/50" : "border-line hover:border-faint/60 hover:bg-elev/50",
      )}
    >
      <div className="flex w-full items-start gap-2">
        <div className="min-w-0 flex-1">
          <div className="truncate text-[11px] text-faint">{model.author}</div>
          <div className="mt-0.5 truncate text-[13.5px] font-medium text-text" title={model.id}>
            {model.name}
          </div>
        </div>
        {model.gated && (
          <span title="Accès restreint : conditions à accepter sur Hugging Face et jeton à ajouter dans Paramètres" className="mt-0.5 text-amber-300">
            <Lock size={13} />
          </span>
        )}
      </div>

      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {model.params !== null && (
          <Pill title="Paramètres">
            {params(model.params)}
            {model.activeParams !== null && model.activeParams < model.params && (
              <span className="text-faint">· {activeParams(model.activeParams)}</span>
            )}
          </Pill>
        )}
        {model.contextLength !== null && <Pill title="Contexte maximal">ctx {contextLabel(model.contextLength)}</Pill>}
        {model.architecture && <Pill title="Architecture">{model.architecture}</Pill>}
        {model.license && (
          <Pill title="Licence" className="max-w-36">
            <span className="truncate">{model.license}</span>
          </Pill>
        )}
      </div>

      <div className="mt-2.5 flex items-center gap-3 text-[11.5px] text-muted">
        <span className="flex items-center gap-1" title={`${model.downloads.toLocaleString("fr-FR")} téléchargements`}>
          <Download size={12} />
          {count(model.downloads)}
        </span>
        <span className="flex items-center gap-1" title="J'aime">
          <Heart size={12} />
          {count(model.likes)}
        </span>
        <span className="ml-auto truncate text-faint" title="Dernière mise à jour">
          {since(model.lastModified, now)}
        </span>
      </div>

      <div className="mt-3 flex w-full items-center gap-2 border-t border-line pt-3">
        <FitBadge fit={hit.fit} />
        {hit.estimatedSize !== null && (
          <span className="ml-auto shrink-0 text-[11px] text-faint" title="Estimation pour une quantification Q4, avant de lire les fichiers">
            ≈ {bytes(hit.estimatedSize)} (estimation)
          </span>
        )}
      </div>
    </button>
  );
}
