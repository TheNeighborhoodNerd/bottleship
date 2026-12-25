// The globe's sliders (Admin, Look) say their number as they move, and
// picking a colour of one's own picks "My own".
(function () {
  "use strict";
  document.querySelectorAll(".look-range input[type=range]").forEach(function (slider) {
    var said = slider.parentNode.querySelector("output");
    slider.addEventListener("input", function () { if (said) { said.textContent = slider.value + "%"; } });
  });
  var picker = document.getElementById("globe_own");
  var own = document.getElementById("globe_colour-own");
  if (picker && own) {
    picker.addEventListener("input", function () { own.checked = true; });
  }
})();
// The Look page's live help (roadmap step 24, task 8): as an accent colour is
// typed, or another theme is picked, say whether the accent can be read on
// that theme's background and boxes. Only a help: the server checks again
// when the look is applied, and the page works without this script.
// The formula is WCAG's, the same as `src/theme/contrast.rs`.
(function () {
  "use strict";
  var field = document.getElementById("accent");
  var live = document.getElementById("accent-live");
  var words = document.getElementById("accent-words");
  if (!field || !live || !words) {
    return;
  }

  function luminance(colour) {
    if (!/^#[0-9a-fA-F]{6}$/.test(colour)) {
      return null;
    }
    var total = 0;
    var weights = [0.2126, 0.7152, 0.0722];
    for (var i = 0; i < 3; i++) {
      var value = parseInt(colour.substr(1 + i * 2, 2), 16) / 255;
      value = value <= 0.04045 ? value / 12.92 : Math.pow((value + 0.055) / 1.055, 2.4);
      total += weights[i] * value;
    }
    return total;
  }

  function contrast(first, second) {
    var a = luminance(first);
    var b = luminance(second);
    if (a === null || b === null) {
      return null;
    }
    var light = Math.max(a, b);
    var dark = Math.min(a, b);
    return (light + 0.05) / (dark + 0.05);
  }

  function grounds() {
    // The theme in use (#442: a hidden field; each theme has its own Apply).
    // Its own side's background and surface, then (after ";") its other
    // side's, when it has one (#478).
    var chosen = document.getElementById("look-theme");
    var list = chosen ? chosen.getAttribute("data-grounds") || "" : "";
    return list.split(";").map(function (side) {
      return side.split(",").filter(function (colour) { return colour; });
    }).filter(function (side) { return side.length; });
  }
  function readsOn(colour, side) {
    return side.every(function (ground) {
      var ratio = contrast(colour, ground);
      return ratio !== null && ratio >= 4.5;
    });
  }

  function update() {
    var accent = field.value.trim().toLowerCase();
    if (!/^#[0-9a-f]{6}$/.test(accent)) {
      live.textContent = "";
      return;
    }
    // Readable on either side is enough: the other side gets a readable
    // shade of it by itself.
    var readable = grounds().some(function (side) { return readsOn(accent, side); });
    live.textContent = words.getAttribute(readable ? "data-good" : "data-bad");
  }

  field.addEventListener("input", update);
  // The colour picker (#201): shown only with scripts, kept in step with
  // the box both ways; the box is what the form sends.
  var picker = document.getElementById("accent-picker");
  if (picker) {
    picker.hidden = false;
    picker.addEventListener("input", function () {
      field.value = picker.value;
      update();
    });
    field.addEventListener("input", function () {
      var typed = field.value.trim().toLowerCase();
      if (/^#[0-9a-f]{6}$/.test(typed)) { picker.value = typed; }
    });
  }

  // The ready-made colours (#257): each has a deep shade for light pages and
  // a pale one for dark pages. Show and use the one that reads here.
  var presets = document.getElementById("accent-presets");
  var buttons = presets ? Array.prototype.slice.call(presets.querySelectorAll("button")) : [];
  function shade(button) {
    var pale = button.getAttribute("data-pale");
    var deep = button.getAttribute("data-deep");
    var sides = grounds();
    for (var i = 0; i < sides.length; i++) {
      if (readsOn(pale, sides[i])) { return pale; }
      if (readsOn(deep, sides[i])) { return deep; }
    }
    return deep;
  }
  function showPresets() {
    var typed = field.value.trim().toLowerCase();
    buttons.forEach(function (button) {
      var colour = shade(button);
      var circle = button.querySelector("circle");
      if (circle) { circle.setAttribute("fill", colour); }
      button.setAttribute("aria-pressed", typed === colour ? "true" : "false");
    });
  }
  buttons.forEach(function (button) {
    button.addEventListener("click", function () {
      field.value = shade(button);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
  });
  if (presets) { presets.hidden = false; }
  field.addEventListener("input", showPresets);
  if (picker) { picker.addEventListener("input", showPresets); }
  update();
  showPresets();
})();
