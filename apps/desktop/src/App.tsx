import { PanelLeft } from "lucide-react";
import { useEffect } from "react";
import { ArtifactPanel } from "./components/ArtifactPanel";
import { HubView } from "./components/HubView";
import { RightPanel } from "./components/RightPanel";
import { RuntimesView } from "./components/RuntimesView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { ThreadView } from "./components/ThreadView";
import { Toasts } from "./components/Toasts";
import { IconButton } from "./components/ui";
import { Welcome } from "./components/Welcome";
import { useT } from "./i18n";
import { useArtifacts } from "./lib/artifacts";
import { useBackground } from "./lib/background";
import { useEngines } from "./lib/engines";
import { useKnowledge } from "./lib/knowledge";
import { useSettings } from "./lib/settings";
import { SIDEBAR_SHORTCUT, isSidebarShortcut, useSidebar } from "./lib/sidebar";
import { leaveSplash } from "./lib/splash";
import { useApp } from "./lib/store";
import { useUpdates } from "./lib/updates";
import { useWelcome } from "./lib/welcome";
import "./layout.css";

export default function App() {
  const ready = useApp((s) => s.ready);
  const showPanel = useApp((s) => s.showPanel);
  const showArtifact = useArtifacts((s) => s.shown !== null);
  const view = useApp((s) => s.view);
  const init = useApp((s) => s.init);
  const initEngines = useEngines((s) => s.init);
  const welcomed = useWelcome((s) => s.done);
  const sidebar = useSidebar((s) => s.open);

  useEffect(() => {
    void init();
    void useBackground.getState().init();
    void initEngines(); // tasks keep running and reporting whatever the view
    void useKnowledge.getState().init(); // what catalog models can do, for the model picker
  }, [init, initEngines]);

  useEffect(() => {
    // Nothing goes online on its own before the first-launch choices are made.
    if (!welcomed) return;
    void useUpdates.getState().init(); // checks a few seconds later, if allowed
    // The hub needs to know whether a token is set: Hugging Face is asked whose it is.
    void useSettings.getState().loadHf();
  }, [welcomed]);

  useEffect(() => {
    if (ready) leaveSplash();
  }, [ready]);

  useEffect(() => {
    // A file dropped outside a message must not open in place of the app.
    const stay = (event: DragEvent) => {
      if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
    };
    window.addEventListener("dragover", stay);
    window.addEventListener("drop", stay);
    return () => {
      window.removeEventListener("dragover", stay);
      window.removeEventListener("drop", stay);
    };
  }, []);

  useEffect(() => {
    if (!welcomed) return; // the welcome screen has no sidebar
    const onKeyDown = (e: KeyboardEvent) => {
      if (!isSidebarShortcut(e)) return;
      e.preventDefault();
      useSidebar.getState().toggle();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [welcomed]);

  if (!ready) return null; // the opening screen covers the window (index.html)

  if (!welcomed) {
    return (
      <div className="flex h-full">
        <Welcome />
        <Toasts />
      </div>
    );
  }

  return (
    <div className="relative flex h-full" data-sidebar={sidebar ? "shown" : "hidden"}>
      {!sidebar && <ShowSidebar />}
      <div className="sidebar-slot">
        <Sidebar />
      </div>
      {view === "threads" && (
        <>
          {/* A running code block takes the place of the right panel until it is closed. */}
          <ThreadView panel={showPanel && !showArtifact && <RightPanel />} />
          {showArtifact && <ArtifactPanel />}
        </>
      )}
      {view === "hub" && <HubView />}
      {view === "runtimes" && <RuntimesView />}
      {view === "settings" && (
        <div className="view-slot flex min-w-0 flex-1">
          <SettingsView />
        </div>
      )}
      <Toasts />
    </div>
  );
}

/** While the sidebar is away: at the left of each view's header, which leaves room for it (layout.css). */
function ShowSidebar() {
  const waiting = useApp((s) => s.threads.some((thread) => thread.waiting));
  const { t } = useT();
  const title = t("sidebar.show", { shortcut: SIDEBAR_SHORTCUT });
  return (
    <IconButton
      className="absolute top-2.5 left-2.5 z-10"
      title={title}
      aria-label={waiting ? `${title} · ${t("files.needsYouHint")}` : title}
      onClick={() => useSidebar.getState().toggle()}
    >
      <PanelLeft size={15} />
      {/* A thread waits for the user, out of sight. */}
      {waiting && <span className="absolute top-1 right-1 size-1.5 rounded-full bg-accent" />}
    </IconButton>
  );
}
