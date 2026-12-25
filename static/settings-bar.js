// The settings save bar (#524): shows how many things changed since the page
// loaded, offers Undo, and warns before leaving with unsaved changes. The page
// works without this: Save is always there.
(function () {
  var bar = document.querySelector(".save-bar");
  if (!bar) return;
  var form = bar.closest("form");
  if (!form) return;
  var note = bar.querySelector(".save-bar-note");
  var undo = bar.querySelector(".save-bar-undo");
  var start = snapshot();
  var saving = false;

  function snapshot() {
    var out = {};
    Array.prototype.forEach.call(form.elements, function (el) {
      if (!el.name || el.type === "hidden" || el.disabled) return;
      var key = el.name + (el.type === "radio" ? "" : "#" + (el.id || ""));
      if (el.type === "radio") {
        if (el.checked) out[key] = el.value;
        else if (!(key in out)) out[key] = "";
      } else if (el.type === "checkbox") {
        out[key] = el.checked ? "1" : "0";
      } else {
        out[key] = el.value;
      }
    });
    return out;
  }

  function changes() {
    var now = snapshot();
    var n = 0;
    Object.keys(now).forEach(function (k) {
      if (now[k] !== start[k]) n++;
    });
    return n;
  }

  function update() {
    var n = changes();
    bar.classList.toggle("save-bar-dirty", n > 0);
    if (note) {
      note.hidden = n === 0;
      note.textContent = n + " " + (n === 1 ? note.dataset.one || "change not saved" : note.dataset.many || "changes not saved");
    }
    if (undo) undo.hidden = n === 0;
  }

  form.addEventListener("input", update);
  form.addEventListener("change", update);
  form.addEventListener("reset", function () { setTimeout(update, 0); });
  form.addEventListener("submit", function () { saving = true; });
  window.addEventListener("beforeunload", function (event) {
    if (!saving && changes() > 0) {
      event.preventDefault();
      event.returnValue = "";
    }
  });
})();
