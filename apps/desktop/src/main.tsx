import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { initI18n, useI18n } from "./i18n";
import { applyTheme } from "./lib/theme";
import "./index.css";

initI18n();
applyTheme();

/**
 * Renders the whole app again when the language changes, so texts formatted
 * outside `useT` (dates, sizes) follow too.
 */
function Root() {
  useI18n((s) => s.lang);
  return <App />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
