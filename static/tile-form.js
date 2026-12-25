// Add a tile (#644): choosing a connected app sets "Which app" to match, and
// choosing another app lets the connected one go. Without this script both
// are chosen by hand and a mismatch is said.
(function () {
  var form = document.querySelector(".add-tile-form");
  if (!form) return;
  var connected = form.querySelector('select[name="connection"]');
  var service = form.querySelector('select[name="service"]');
  if (!connected || !service) return;
  var appOf = function () {
    var option = connected.options[connected.selectedIndex];
    return option ? option.getAttribute("data-app") : null;
  };
  connected.addEventListener("change", function () {
    if (appOf()) service.value = appOf();
  });
  service.addEventListener("change", function () {
    if (appOf() && appOf() !== service.value) connected.value = "";
  });
})();
