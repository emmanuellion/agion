/* Applies the saved theme before React starts, to avoid a flash. */
(function () {
  var theme = "system";
  var palette = "sable";
  try {
    theme = localStorage.getItem("agion-theme") || "system";
    palette = localStorage.getItem("agion-palette") || palette;
  } catch (error) {
    /* storage can be unavailable */
  }
  var dark =
    theme === "dark" ||
    (theme !== "light" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
  document.documentElement.setAttribute("data-palette", palette);
})();
