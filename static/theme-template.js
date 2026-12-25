// The theme template's live sample (0.0.5, stage 1): as a colour box
// changes, the sample beside the form follows. Easy mode's thirteen colours
// are worked out by Bottleship, so the rules exist once; the page works
// without this script, and saving checks everything again.
(function () {
  "use strict";
  function paint(side, colours) {
    var sample = document.querySelector('[data-sample="' + side + '"]');
    if (!sample) { return; }
    Object.keys(colours).forEach(function (name) {
      if (/^[a-z-]+$/.test(name) && /^#[0-9a-f]{6}$/.test(colours[name])) {
        sample.style.setProperty("--" + name, colours[name]);
      }
    });
  }
  function boxes(group) {
    return Array.prototype.slice.call(group.querySelectorAll('input[type="color"]'));
  }

  var easy = document.querySelector("[data-template-easy]");
  if (easy) {
    Array.prototype.slice.call(easy.querySelectorAll("fieldset[data-side]")).forEach(function (group) {
      var live = group.querySelector("[data-live]");
      var waiting = null;
      var asked = 0;
      group.addEventListener("input", function () {
        window.clearTimeout(waiting);
        waiting = window.setTimeout(function () {
          var mine = ++asked;
          var query = boxes(group).map(function (box) {
            return box.getAttribute("data-part") + "=" + encodeURIComponent(box.value);
          }).join("&");
          fetch(easy.getAttribute("data-colours") + "?" + query, { credentials: "same-origin", cache: "no-store" })
            .then(function (answer) { return answer.ok ? answer.json() : null; })
            .then(function (found) {
              // An older answer that comes late is dropped.
              if (!found || mine !== asked) { return; }
              if (found.colours) { paint(group.getAttribute("data-side"), found.colours); }
              if (live) { live.textContent = found.words || ""; }
            })
            .catch(function () {});
        }, 120);
      });
    });
  }

  var all = document.querySelector("[data-template-all]");
  if (all) {
    Array.prototype.slice.call(all.querySelectorAll("fieldset[data-side]")).forEach(function (group) {
      group.addEventListener("input", function (event) {
        var part = event.target.getAttribute("data-part");
        if (!part) { return; }
        var one = {};
        one[part] = event.target.value;
        paint(group.getAttribute("data-side"), one);
      });
    });
  }
})();
