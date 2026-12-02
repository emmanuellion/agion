/* Applies the saved theme before React starts, to avoid a flash. */
(function () {
  var theme = "system";
  try {
    theme = localStorage.getItem("agion-theme") || "system";
  } catch (error) {
    /* storage can be unavailable */
  }
  var dark =
    theme === "dark" ||
    (theme !== "light" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
})();
