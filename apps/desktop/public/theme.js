// Before the first frame: the opening screen and the app start in the chosen theme.
// Loaded from index.html; src/lib/theme.ts reads and writes the same key.
try {
  // The app was called LampixIA up to version 0.1.4: its settings carry on under the new name.
  for (const old of Object.keys(localStorage)) {
    if (!old.startsWith("lampix.")) continue;
    const key = `djinio.${old.slice("lampix.".length)}`;
    if (localStorage.getItem(key) === null) localStorage.setItem(key, localStorage.getItem(old));
    localStorage.removeItem(old);
  }
  const theme = localStorage.getItem("djinio.theme");
  if (theme) document.documentElement.dataset.theme = theme;
} catch {
  // Storage unavailable: the default theme.
}
