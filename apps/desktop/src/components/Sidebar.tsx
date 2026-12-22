import { Boxes, CircleArrowUp, type LucideIcon, PanelLeft, RefreshCw, Search, Server, Settings, SquarePen } from "lucide-react";
import { type Key, useT } from "../i18n";
import { SIDEBAR_SHORTCUT, useSidebar } from "../lib/sidebar";
import { type View, useApp } from "../lib/store";
import { cardVisible, useUpdates } from "../lib/updates";
import { TasksTray } from "./Tasks";
import { ThreadList } from "./ThreadList";
import { UpdateCard } from "./UpdateCard";
import { IconButton, cx } from "./ui";

export function Sidebar() {
  const updateCard = useUpdates(cardVisible);
  const newDraft = useApp((s) => s.newDraft);
  const { t } = useT();

  return (
    <aside className="flex flex-col border-r border-line bg-bg">
      <div className="flex h-12 shrink-0 items-center gap-2 pr-3 pl-2.5">
        <IconButton
          title={t("sidebar.hide", { shortcut: SIDEBAR_SHORTCUT })}
          onClick={() => useSidebar.getState().toggle()}
        >
          <PanelLeft size={15} />
        </IconButton>
        <img src="/logo.svg" alt="" className="size-5" />
        <span className="text-[13.5px] font-semibold tracking-tight">Djinio</span>
      </div>

      <div className="shrink-0 space-y-1 px-2 pb-2">
        {/* Outside any project: each folder has its own button. */}
        <button
          type="button"
          onClick={() => newDraft(null)}
          className="flex h-8 w-full items-center gap-2 rounded-lg border border-line bg-elev px-2.5 text-left text-[12.5px] font-medium text-text hover:bg-hover"
        >
          <SquarePen size={14} className="shrink-0 text-accent" />
          {t("sidebar.newThread")}
        </button>
        <SearchBox />
      </div>

      <ThreadList />

      {updateCard && (
        <div className="shrink-0 px-2 pt-1 pb-2">
          <UpdateCard />
        </div>
      )}
      <TasksTray />
      <Footer />
    </aside>
  );
}

function SearchBox() {
  const search = useApp((s) => s.search);
  const setSearch = useApp((s) => s.setSearch);
  const { t } = useT();
  return (
    <label className="flex h-7 items-center gap-2 rounded-md px-2.5 text-muted focus-within:bg-hover hover:bg-hover">
      <Search size={14} className="shrink-0" />
      <input
        value={search}
        onChange={(e) => setSearch(e.target.value)}
        onKeyDown={(e) => e.key === "Escape" && setSearch("")}
        placeholder={t("sidebar.search")}
        aria-label={t("sidebar.search")}
        spellCheck={false}
        className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-muted"
      />
    </label>
  );
}

const VIEWS: { view: View; label: Key; Icon: LucideIcon }[] = [
  { view: "settings", label: "sidebar.settings", Icon: Settings },
  { view: "hub", label: "sidebar.models", Icon: Boxes },
  { view: "runtimes", label: "sidebar.runtimes", Icon: Server },
];

/** The other views, the model servers and the update: icons, named by their tooltips. */
function Footer() {
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const { t } = useT();
  return (
    <div className="flex h-11 shrink-0 items-center gap-0.5 px-2">
      <nav className="flex shrink-0 gap-0.5">
        {VIEWS.map(({ view: target, label, Icon }) => (
          <IconButton
            key={target}
            title={t(label)}
            aria-label={t(label)}
            aria-current={view === target ? "page" : undefined}
            className={view === target ? "bg-elev" : undefined}
            onClick={() => setView(target)}
          >
            <Icon size={15} className={view === target ? "text-accent" : undefined} />
          </IconButton>
        ))}
      </nav>
      <ServerStatus />
      <UpdateIndicator />
    </div>
  );
}

function ServerStatus() {
  const endpoints = useApp((s) => s.endpoints);
  const discovering = useApp((s) => s.discovering);
  const discover = useApp((s) => s.discover);
  const { t, tn } = useT();
  const online = endpoints.filter((e) => e.online);
  const models = online.reduce((n, e) => n + e.models.length, 0);

  return (
    <div className="flex min-w-0 flex-1 items-center gap-1.5 pl-1.5 text-[11px] text-muted">
      <span className={cx("size-1.5 shrink-0 rounded-full", online.length ? "bg-emerald-400" : "bg-faint")} />
      <span
        title={
          online.length
            ? online.map((e) => `${e.endpoint.name} · ${tn("chat.models", e.models.length)}`).join("\n")
            : t("sidebar.noServersHint")
        }
        className="min-w-0 truncate"
      >
        {online.length ? tn("chat.models", models) : t(discovering ? "sidebar.discovering" : "sidebar.noServers")}
      </span>
      <IconButton className="size-6" title={t("sidebar.scan")} aria-label={t("sidebar.scan")} onClick={() => void discover()}>
        <RefreshCw size={12} className={discovering ? "animate-spin" : undefined} />
      </IconButton>
    </div>
  );
}

/** A new version of Djinio is out: shows its card again after "Later", or puts it away. */
function UpdateIndicator() {
  const version = useUpdates((s) => s.available?.version);
  const installing = useUpdates((s) => s.installing !== null);
  const shown = useUpdates(cardVisible);
  const { t } = useT();
  if (!version) return null;
  const title = t("updates.available", { version });
  return (
    <IconButton
      title={title}
      aria-label={title}
      aria-expanded={shown}
      onClick={() => {
        if (installing) return; // its progress stays in sight
        if (shown) useUpdates.getState().dismiss();
        else useUpdates.setState({ dismissed: null });
      }}
    >
      <CircleArrowUp size={16} className="text-accent" />
    </IconButton>
  );
}
