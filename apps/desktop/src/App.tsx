import { useEffect } from "react";
import { RightPanel } from "./components/RightPanel";
import { Sidebar } from "./components/Sidebar";
import { ThreadView } from "./components/ThreadView";
import { Toasts } from "./components/Toasts";
import { useApp } from "./lib/store";

export default function App() {
  const ready = useApp((s) => s.ready);
  const showPanel = useApp((s) => s.showPanel);
  const init = useApp((s) => s.init);

  useEffect(() => {
    void init();
  }, [init]);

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
      <ThreadView />
      {showPanel && <RightPanel />}
      <Toasts />
    </div>
  );
}
