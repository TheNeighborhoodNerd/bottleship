// Putting a settings list in order (Pages, Subdomains, Menu): hold a row's
// handle and drag it, or use its arrows without the page loading again. The
// arrows are plain buttons in a form, so they work without this.
(function () {
  var said = document.querySelector("[data-order-said]");
  var say = function (words) { if (said) said.textContent = words; };

  var rowsOf = function (list) {
    return Array.prototype.filter.call(list.rows, function (row) { return row.querySelector(".order-form"); });
  };

  // The first row can't go up, the last can't go down.
  var refresh = function (list) {
    var rows = rowsOf(list);
    rows.forEach(function (row, at) {
      row.querySelector('.order-form [value="up"]').disabled = at === 0;
      row.querySelector('.order-form [value="down"]').disabled = at === rows.length - 1;
    });
  };

  // Moves are sent one after the other, so two quick ones can't cross.
  var queue = Promise.resolve();
  var save = function (row) {
    var form = row.querySelector(".order-form");
    var place = rowsOf(row.parentNode).indexOf(row) + 1;
    refresh(row.parentNode);
    queue = queue.then(function () {
      return fetch(form.action, {
        method: "POST",
        credentials: "same-origin",
        redirect: "manual",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({ id: form.elements.id.value, place: String(place) }).toString(),
      });
    }).then(function (answer) {
      // Only "204 No Content" means it was saved.
      if (answer.status !== 204) throw new Error("not saved");
      say(form.dataset.name + ": " + said.dataset.moved + " " + place);
    }).catch(function () {
      say(said.dataset.failed);
      setTimeout(function () { location.reload(); }, 1500);
    });
  };

  var drag = null;

  // The rows around it step aside; the dragged row itself is never taken out
  // of the page, so the pointer stays with it.
  var follow = function (event) {
    if (!drag || event.pointerId !== drag.pointer) return;
    event.preventDefault();
    var row = drag.row, list = row.parentNode, rows = rowsOf(list), at = rows.indexOf(row);
    var middle = function (other) { var box = other.getBoundingClientRect(); return box.top + box.height / 2; };
    while (at > 0 && event.clientY < middle(rows[at - 1])) {
      list.insertBefore(rows[at - 1], row.nextSibling);
      rows = rowsOf(list); at = rows.indexOf(row);
    }
    while (at < rows.length - 1 && event.clientY > middle(rows[at + 1])) {
      list.insertBefore(rows[at + 1], row);
      rows = rowsOf(list); at = rows.indexOf(row);
    }
    // Near the top or bottom edge the page scrolls along.
    if (event.clientY < 80) window.scrollBy(0, -12);
    else if (event.clientY > window.innerHeight - 60) window.scrollBy(0, 12);
  };

  var finish = function (keep) {
    if (!drag) return;
    var row = drag.row, list = row.parentNode, before = drag.before;
    drag = null;
    row.classList.remove("is-dragged");
    document.documentElement.classList.remove("is-ordering");
    if (!keep) {
      before.forEach(function (one) { list.appendChild(one); });
      refresh(list);
    } else if (rowsOf(list).indexOf(row) !== before.indexOf(row)) {
      save(row);
    }
  };

  document.querySelectorAll(".order-grip").forEach(function (grip) {
    grip.hidden = false;
    grip.addEventListener("pointerdown", function (event) {
      if (event.button !== 0 || drag) return;
      event.preventDefault();
      var row = grip.closest("tr");
      drag = { row: row, pointer: event.pointerId, before: rowsOf(row.parentNode) };
      row.classList.add("is-dragged");
      document.documentElement.classList.add("is-ordering");
    });
  });
  document.addEventListener("pointermove", follow);
  document.addEventListener("pointerup", function (event) { if (drag && event.pointerId === drag.pointer) finish(true); });
  document.addEventListener("pointercancel", function (event) { if (drag && event.pointerId === drag.pointer) finish(false); });
  document.addEventListener("keydown", function (event) { if (drag && event.key === "Escape") finish(false); });

  document.querySelectorAll(".order-form").forEach(function (form) {
    form.addEventListener("submit", function (event) {
      var button = event.submitter;
      if (!button) return;
      event.preventDefault();
      var row = form.closest("tr"), list = row.parentNode, rows = rowsOf(list), at = rows.indexOf(row);
      var up = button.value === "up", other = rows[up ? at - 1 : at + 1];
      if (!other) return;
      if (up) list.insertBefore(other, row.nextSibling); else list.insertBefore(other, row);
      save(row);
      // At an end this arrow is switched off: keep the keyboard on the row.
      (button.disabled ? form.querySelector("button:not(:disabled)") : button).focus();
    });
  });
})();
