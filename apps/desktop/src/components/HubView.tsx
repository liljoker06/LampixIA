import { Download, Heart, Lock, RefreshCw, Search, SearchX, WifiOff } from "lucide-react";
import { useEffect } from "react";
import { type Key, useT } from "../i18n";
import { useEngines } from "../lib/engines";
import { activeParams, bytes, contextLabel, count, params, since } from "../lib/format";
import { CONTEXTS, useHub } from "../lib/hub";
import type { HubHit, SortBy } from "../lib/types";
import {
  Button,
  EmptyState,
  FitBadge,
  Pill,
  Segmented,
  Select,
  Spinner,
  contextOptions,
  deviceHelp,
  deviceOptions,
} from "./controls";
import { HardwareChip } from "./Hardware";
import { ModelDrawer } from "./ModelDrawer";
import { cx, useNow } from "./ui";

const SORTS: { value: SortBy; label: Key }[] = [
  { value: "trending", label: "hub.sortTrending" },
  { value: "downloads", label: "hub.sortDownloads" },
  { value: "recent", label: "hub.sortRecent" },
  { value: "likes", label: "hub.sortLikes" },
];

/**
 * Whether a search error is an answer from Hugging Face ("Hugging Face returned 503: …")
 * rather than no answer at all, which means the network works. The backend writes the
 * status right after a short verb in every language ("a répondu", "respondió").
 */
const answered = (error: string) => /Hugging Face(?:\s+[^\s\d:]+){1,3}\s+\d{3}\b/.test(error);

/** The model hub: live search on Hugging Face, with what runs on this machine. */
export function HubView() {
  const { t } = useT();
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
        <span className="font-medium">{t("hub.title")}</span>
        <span className="truncate text-[12px] text-faint">{t("hub.subtitle")}</span>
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
              placeholder={t("hub.searchPlaceholder")}
              className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-faint"
            />
          </label>
          <Segmented
            label={t("hub.sortBy")}
            value={sort}
            options={SORTS.map((o) => ({ value: o.value, label: t(o.label) }))}
            onChange={setSort}
          />
          <Select label={t("controls.contextSize")} value={context} options={contextOptions(t, CONTEXTS)} onChange={setContext} />
          <Segmented label={t("controls.hardware")} value={device} options={deviceOptions(t)} onChange={setDevice} />
        </div>
        <p className="text-[11.5px] text-faint">
          {deviceHelp(t, device)} {t("hub.deviceNote")}
        </p>
      </div>

      <Results />

      {openId && <ModelDrawer />}
    </main>
  );
}

function Results() {
  const { t } = useT();
  const hits = useHub((s) => s.hits);
  const searching = useHub((s) => s.searching);
  const searched = useHub((s) => s.searched);
  const error = useHub((s) => s.searchError);
  const text = useHub((s) => s.text);
  const search = useHub((s) => s.search);
  const now = useNow(60_000);

  if (error) {
    const refused = answered(error);
    return (
      <EmptyState
        icon={<WifiOff size={26} />}
        title={t(refused ? "hub.refusedTitle" : "hub.unreachableTitle")}
        action={
          <Button icon={<RefreshCw size={13} />} onClick={() => void search()} busy={searching}>
            {t("common.retry")}
          </Button>
        }
      >
        {t(refused ? "hub.refusedHint" : "hub.unreachableHint")} {t("hub.offlineOk")}
        <span className="mt-2 block text-[11.5px] text-faint">{error}</span>
      </EmptyState>
    );
  }

  if (!searched) {
    return (
      <div className="flex flex-1 items-center justify-center gap-2 text-muted">
        <Spinner /> {t("hub.searching")}
      </div>
    );
  }

  if (hits.length === 0) {
    return (
      <EmptyState icon={<SearchX size={26} />} title={t("hub.noResults")}>
        {text.trim() ? t("hub.noMatch", { text: text.trim() }) : t("hub.noModels")}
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
  const { t, tn } = useT();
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
          <span title={t("hub.gated")} className="mt-0.5 text-amber-300">
            <Lock size={13} />
          </span>
        )}
      </div>

      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {model.params !== null && (
          <Pill title={t("hub.params")}>
            {params(model.params)}
            {model.activeParams !== null && model.activeParams < model.params && (
              <span className="text-faint">· {activeParams(model.activeParams)}</span>
            )}
          </Pill>
        )}
        {model.contextLength !== null && <Pill title={t("hub.maxContext")}>ctx {contextLabel(model.contextLength)}</Pill>}
        {model.architecture && <Pill title={t("hub.architecture")}>{model.architecture}</Pill>}
        {model.license && (
          <Pill title={t("hub.license")} className="max-w-36">
            <span className="truncate">{model.license}</span>
          </Pill>
        )}
      </div>

      <div className="mt-2.5 flex items-center gap-3 text-[11.5px] text-muted">
        <span className="flex items-center gap-1" title={tn("hub.downloads", model.downloads)}>
          <Download size={12} />
          {count(model.downloads)}
        </span>
        <span className="flex items-center gap-1" title={t("hub.likes")}>
          <Heart size={12} />
          {count(model.likes)}
        </span>
        <span className="ml-auto truncate text-faint" title={t("hub.lastUpdated")}>
          {since(model.lastModified, now)}
        </span>
      </div>

      <div className="mt-3 flex w-full flex-wrap items-center gap-x-2 gap-y-1 border-t border-line pt-3">
        <FitBadge fit={hit.fit} />
        {hit.estimatedSize !== null && (
          <span className="ml-auto shrink-0 text-[11px] text-faint" title={t("hub.estimateHint")}>
            ≈ {bytes(hit.estimatedSize)} ({t("common.estimate")})
          </span>
        )}
      </div>
    </button>
  );
}
