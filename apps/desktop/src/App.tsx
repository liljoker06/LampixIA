import { useEffect } from "react";
import { HubView } from "./components/HubView";
import { RightPanel } from "./components/RightPanel";
import { RuntimesView } from "./components/RuntimesView";
import { Sidebar } from "./components/Sidebar";
import { ThreadView } from "./components/ThreadView";
import { Toasts } from "./components/Toasts";
import { useEngines } from "./lib/engines";
import { useApp } from "./lib/store";

export default function App() {
  const ready = useApp((s) => s.ready);
  const showPanel = useApp((s) => s.showPanel);
  const view = useApp((s) => s.view);
  const init = useApp((s) => s.init);
  const initEngines = useEngines((s) => s.init);

  useEffect(() => {
    void init();
    void initEngines(); // tasks keep running and reporting whatever the view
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
          {showPanel && <RightPanel />}
        </>
      )}
      {view === "hub" && <HubView />}
      {view === "runtimes" && <RuntimesView />}
      <Toasts />
    </div>
  );
}
