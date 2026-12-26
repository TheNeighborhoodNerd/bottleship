// "Choose from a host" on Import (2026-12-25): opens its page in a window
// over Import. Without this script the button is a link to that page.
(function () {
  if (!window.fetch || !window.HTMLDialogElement) return;
  document.addEventListener("click", function (event) {
    var link = event.target.closest && event.target.closest("a[data-known-files]");
    if (!link || event.button || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    if (link.getAttribute("aria-busy")) return;
    link.setAttribute("aria-busy", "true");
    // A host may look for up to ten seconds.
    var name = link.textContent;
    link.textContent = link.getAttribute("data-busy");
    fetch(link.href, { credentials: "same-origin", redirect: "error" })
      .then(function (answer) {
        if (!answer.ok) throw new Error("no page");
        return answer.text();
      })
      .then(function (text) {
        var page = new DOMParser().parseFromString(text, "text/html");
        var files = page.querySelector(".known-files");
        var title = page.querySelector("main h1");
        if (!files || !title) throw new Error("not the page");
        show(link, title.textContent, document.importNode(files, true));
      })
      .catch(function () {
        location.href = link.href;
      })
      .then(function () {
        link.removeAttribute("aria-busy");
        link.textContent = name;
      });
  });

  function show(link, words, files) {
    var box = document.createElement("dialog");
    var head = document.createElement("div");
    var title = document.createElement("h2");
    var close = document.createElement("button");
    box.className = "known-window";
    head.className = "known-head";
    title.id = "known-title";
    title.textContent = words;
    close.type = "button";
    close.className = "button button-secondary";
    close.textContent = link.getAttribute("data-close");
    close.addEventListener("click", function () { box.close(); });
    head.append(title, close);
    box.setAttribute("aria-labelledby", "known-title");
    box.append(head, files);
    box.addEventListener("close", function () {
      box.remove();
      link.focus();
    });
    // In `main`, so it has the page's own colours, dark and light.
    (link.closest("main") || document.body).append(box);
    box.showModal();
  }
})();
