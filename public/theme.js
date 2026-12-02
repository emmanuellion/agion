/* Apply the last used theme before React boots, to avoid a dark flash. */
(function () {
  try {
    var theme = localStorage.getItem("agion-theme");
    if (theme === "light" || theme === "dark") {
      document.documentElement.setAttribute("data-theme", theme);
    }
  } catch (error) {
    /* localStorage can be unavailable */
  }
})();
