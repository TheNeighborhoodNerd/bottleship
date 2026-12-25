// A check's badge form (Status): the picture follows the choices before they
// are saved, the span shows only where it counts, and the usual words on the
// left follow what is shown until other words are typed. Without scripts the
// form works and shows the saved badge.
(function () {
  "use strict";
  var form = document.getElementById("badge-form");
  var picture = document.getElementById("badge-preview");
  if (!form || !picture) return;
  var shows = form.elements.shows;
  var label = form.elements.label;
  var span = document.getElementById("badge-days-field");
  var usual = shows.value;
  var waiting = 0;

  function spanShown() {
    span.hidden = shows.value !== "uptime" && shows.value !== "response";
  }

  function draw() {
    var asked = new URLSearchParams();
    ["address", "shows", "days", "label", "shape"].forEach(function (name) {
      asked.set(name, form.elements[name].value);
    });
    picture.src = form.getAttribute("data-preview") + "?" + asked.toString();
  }

  shows.addEventListener("change", function () {
    if (label.value.trim() === "" || label.value === usual) label.value = shows.value;
    usual = shows.value;
    spanShown();
    draw();
  });
  ["days", "shape"].forEach(function (name) {
    form.elements[name].addEventListener("change", draw);
  });
  label.addEventListener("input", function () {
    clearTimeout(waiting);
    waiting = setTimeout(draw, 250);
  });
  spanShown();
})();
