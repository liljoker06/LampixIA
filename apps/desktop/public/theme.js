// Before the first frame: the opening screen and the app start in the chosen theme.
// Loaded from index.html; src/lib/theme.ts reads and writes the same key.
try {
  const theme = localStorage.getItem("lampix.theme");
  if (theme) document.documentElement.dataset.theme = theme;
} catch {
  // Storage unavailable: the default theme.
}
