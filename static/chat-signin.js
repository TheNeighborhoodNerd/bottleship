// The sign-in card on a Matrix or Mastodon app (#525, #526): what is typed
// goes into the lines, and the buttons copy what is showing. Without this
// script the choices still work and the lines show examples to replace.
(function () {
  var card = document.querySelector(".chat-signin");
  if (!card) return;

  card.querySelectorAll("input[data-input]").forEach(function (input) {
    var name = input.getAttribute("data-input");
    var example = input.value;
    var fill = function () {
      var typed = input.value.trim();
      if (name === "site") typed = typed.replace(/\/+$/, "");
      card.querySelectorAll('[data-fill="' + name + '"]').forEach(function (slot) {
        slot.textContent = typed || example;
      });
    };
    input.addEventListener("input", fill);
    fill();
  });

  card.querySelectorAll("button[data-copy-shown]").forEach(function (button) {
    var source = document.getElementById(button.getAttribute("data-copy-shown"));
    if (!source || !window.bsCopy) return;
    var label = button.textContent;
    button.hidden = false;
    button.addEventListener("click", function () {
      // innerText leaves out what the choices hide.
      window.bsCopy(source.innerText).then(function (copied) {
        if (!copied) return;
        button.textContent = button.getAttribute("data-copied") || label;
        setTimeout(function () {
          button.textContent = label;
        }, 2000);
      });
    });
  });
})();
