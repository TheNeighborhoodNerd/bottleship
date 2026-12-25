// "What is changing": the Update button says how many boxes are ticked, and
// is off with none. Without this it still works; it just keeps its first words.
(function () {
  "use strict";
  var button = document.querySelector("[data-change-go]");
  if (!button) return;
  var picks = document.querySelectorAll("[data-change-pick]");
  var say = function () {
    var count = 0;
    picks.forEach(function (pick) { if (pick.checked) count += 1; });
    button.textContent = count === 1
      ? button.getAttribute("data-one")
      : button.getAttribute("data-many").replace("#", String(count));
    button.disabled = count === 0;
  };
  picks.forEach(function (pick) { pick.addEventListener("change", say); });
  say();
})();
