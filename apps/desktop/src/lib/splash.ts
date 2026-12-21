/** How long the opening screen (index.html, public/splash.css) plays, in ms: until the name has appeared. */
const PLAYS_FOR = 2100;
/** Its fade-out, as in public/splash.css. */
const FADES_FOR = 450;

/**
 * Takes the opening screen away once the app is ready behind it: when its animation has
 * played, or at the first click or key for someone in a hurry.
 */
export function leaveSplash() {
  const splash = document.getElementById("splash");
  if (!splash || splash.dataset.ready) return;
  splash.dataset.ready = "yes";

  const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const timer = setTimeout(leave, still ? 0 : Math.max(0, PLAYS_FOR - performance.now()));
  window.addEventListener("pointerdown", leave);
  window.addEventListener("keydown", leave);

  function leave() {
    clearTimeout(timer);
    window.removeEventListener("pointerdown", leave);
    window.removeEventListener("keydown", leave);
    // The class goes once the app is in place: a transform left on it would move its overlays.
    document.documentElement.classList.add("revealing");
    splash!.classList.add("leaving");
    setTimeout(() => {
      splash!.remove();
      document.documentElement.classList.remove("revealing");
    }, FADES_FOR + 100);
  }
}
