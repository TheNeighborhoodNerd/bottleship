// The stack editor's text boxes (containers C3): line numbers beside each
// box and the box growing with its text. Only an aid: the form works the
// same without it. The Tab key is never taken, so it still moves focus.
(function () {
  "use strict";
  var MOST_ROWS = 60;

  function lineCount(text) {
    return text.split("\n").length;
  }

  function fit(box) {
    box.rows = Math.min(MOST_ROWS, Math.max(6, lineCount(box.value) + 1));
  }

  function numbers(gutter, box) {
    var count = lineCount(box.value);
    if (gutter.dataset.count === String(count)) {
      return;
    }
    var lines = [];
    for (var n = 1; n <= count; n += 1) {
      lines.push(String(n));
    }
    gutter.textContent = lines.join("\n");
    gutter.dataset.count = String(count);
  }

  function enhance(box) {
    var wrap = document.createElement("div");
    wrap.className = "stack-editor-wrap";
    var gutter = document.createElement("div");
    gutter.className = "stack-gutter";
    gutter.setAttribute("aria-hidden", "true");
    box.parentNode.insertBefore(wrap, box);
    wrap.appendChild(gutter);
    wrap.appendChild(box);
    var update = function () {
      fit(box);
      numbers(gutter, box);
      gutter.scrollTop = box.scrollTop;
    };
    box.addEventListener("input", update);
    box.addEventListener("scroll", function () {
      gutter.scrollTop = box.scrollTop;
    });
    update();
  }

  var boxes = document.querySelectorAll("textarea.stack-editor");
  for (var i = 0; i < boxes.length; i += 1) {
    enhance(boxes[i]);
  }
})();
