(() => {
  const storageKey = "pkms-theme";
  const systemTheme = window.matchMedia("(prefers-color-scheme: dark)");
  const root = document.documentElement;
  let preference;

  try {
    preference = localStorage.getItem(storageKey);
  } catch {
    // The toggle still works if browser storage is blocked.
  }

  function applyTheme() {
    const dark = preference === "dark" || (preference !== "light" && systemTheme.matches);
    root.dataset.theme = dark ? "dark" : "light";
    for (const toggle of document.querySelectorAll(".theme-toggle")) {
      const label = dark ? "Switch to light theme" : "Switch to dark theme";
      if (toggle.classList.contains("workspace-icon")) {
        toggle.setAttribute("aria-pressed", String(dark));
      } else {
        toggle.setAttribute("aria-label", label);
        toggle.title = label;
      }
      toggle.hidden = false;
    }
  }

  applyTheme();
  systemTheme.addEventListener("change", applyTheme);

  document.addEventListener("DOMContentLoaded", applyTheme);
  window.addEventListener("pkms:navigate", applyTheme);
  document.addEventListener("click", (event) => {
    if (!event.target.closest?.(".theme-toggle")) return;
    preference = root.dataset.theme === "dark" ? "light" : "dark";
    applyTheme();
    try {
      localStorage.setItem(storageKey, preference);
    } catch {
      // Keep the current page's selection.
    }
  });
})();
