// Join pages editor: the preview beside the list follows what is typed in the
// step that is open. Without this script the preview still shows the saved
// step and the page works the same.
(function () {
  var form = document.querySelector('[data-preview-form]');
  var screen = document.getElementById('jp-card');
  if (!form || !screen) return;
  var url = screen.getAttribute('data-preview-url');
  var timer = null;
  var latest = 0;
  function value(name) {
    var box = form.querySelector('[name="' + name + '"]');
    return box ? box.value : '';
  }
  function refresh() {
    var query = new URLSearchParams({
      title: value('title'),
      body: value('body'),
      label: value('label'),
      for: value('for'),
      n: form.getAttribute('data-n') || '1',
      of: form.getAttribute('data-of') || '1'
    });
    var mine = ++latest;
    fetch(url + '?' + query.toString(), { credentials: 'same-origin' })
      .then(function (answer) { return answer.ok ? answer.text() : null; })
      .then(function (html) {
        // The server draws it with its own safe formatting; only the newest
        // answer is shown.
        if (html !== null && mine === latest) screen.innerHTML = html;
      })
      .catch(function () {});
  }
  form.addEventListener('input', function () {
    clearTimeout(timer);
    timer = setTimeout(refresh, 250);
  });
  form.addEventListener('change', refresh);
})();

// Load steps from a file: the chosen file's text goes into the box below it.
(function () {
  var chooser = document.getElementById('jp-file');
  var box = document.getElementById('jp-file-text');
  if (!chooser || !box) return;
  chooser.addEventListener('change', function () {
    var file = chooser.files && chooser.files[0];
    if (!file || file.size > 400000) return;
    file.text().then(function (text) { box.value = text; });
  });
})();
