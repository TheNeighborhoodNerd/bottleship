// A step can ask that "Next" waits until its own button was used. This is a
// reminder in the browser, not a lock: without a script the Next button works.
(function () {
  var next = document.querySelector('[data-must-click]');
  var action = document.querySelector('[data-step-action]');
  if (!next || !action) return;
  next.setAttribute('aria-disabled', 'true');
  next.classList.add('is-waiting');
  next.addEventListener('click', function (event) {
    if (next.getAttribute('aria-disabled') === 'true') event.preventDefault();
  });
  action.addEventListener('click', function () {
    next.removeAttribute('aria-disabled');
    next.classList.remove('is-waiting');
  });
})();
