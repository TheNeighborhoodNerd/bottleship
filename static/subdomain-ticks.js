// Subdomains list: a box in the head that ticks every shown row, and the
// number ticked in the bar. Without this script the "Tick all shown" link
// does the first, and the number is not shown; the rest works the same.
(function () {
  var boxes = Array.prototype.slice.call(
    document.querySelectorAll('input.pick-box[form="organise-subdomains"]')
  );
  if (!boxes.length) return;
  var all = document.getElementById("tick-all");
  var count = document.getElementById("ticked-count");
  var link = document.getElementById("tick-all-link");

  var refresh = function () {
    var ticked = boxes.filter(function (box) { return box.checked; }).length;
    if (all) {
      all.checked = ticked === boxes.length;
      all.indeterminate = ticked > 0 && ticked < boxes.length;
    }
    if (count) count.textContent = count.dataset.words.replace("{}", String(ticked));
  };

  if (all) {
    all.hidden = false;
    all.addEventListener("change", function () {
      boxes.forEach(function (box) { box.checked = all.checked; });
      refresh();
    });
  }
  if (count) count.hidden = false;
  if (link) link.hidden = true;
  boxes.forEach(function (box) { box.addEventListener("change", refresh); });
  refresh();
})();
