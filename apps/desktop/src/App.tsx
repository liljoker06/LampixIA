import { useEffect } from "react";
import { ArtifactPanel } from "./components/ArtifactPanel";
import { HubView } from "./components/HubView";
import { RightPanel } from "./components/RightPanel";
import { RuntimesView } from "./components/RuntimesView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { ThreadView } from "./components/ThreadView";
import { Toasts } from "./components/Toasts";
import { useArtifacts } from "./lib/artifacts";
import { useEngines } from "./lib/engines";
import { useSettings } from "./lib/settings";
import { useApp } from "./lib/store";
import { useUpdates } from "./lib/updates";

export default function App() {
  const ready = useApp((s) => s.ready);
  const showPanel = useApp((s) => s.showPanel);
  const showArtifact = useArtifacts((s) => s.shown !== null);
  const view = useApp((s) => s.view);
  const init = useApp((s) => s.init);
  const initEngines = useEngines((s) => s.init);

  useEffect(() => {
    void init();
    void initEngines(); // tasks keep running and reporting whatever the view
    void useSettings.getState().loadHf(); // the hub needs to know whether a token is set
    void useUpdates.getState().init(); // checks for a new LampixIA a few seconds later, if allowed
  }, [init, initEngines]);

  if (!ready) {
    return (
      <div className="flex h-full items-center justify-center">
        <img src="/logo.svg" alt="" className="size-10 animate-pulse" />
      </div>
    );
  }

  return (
    <div className="flex h-full">
      <Sidebar />
      {view === "threads" && (
        <>
          <ThreadView />
          {/* A running code block takes the place of the right panel until it is closed. */}
          {showArtifact ? <ArtifactPanel /> : showPanel && <RightPanel />}
        </>
      )}
      {view === "hub" && <HubView />}
      {view === "runtimes" && <RuntimesView />}
      {view === "settings" && <SettingsView />}
      <Toasts />
    </div>
  );
}
