// Settings → Hosts → a container's console (C5 Task 8): xterm.js on the page, relayed over a
// WebSocket to the machine. The first message is {"ticket","rows","cols"} (the ticket never goes in
// the address). Typing goes as binary pages; the size as {"rows","cols"}; the server
// sends output as binary and {"closed": why} when it ends. Nothing is kept by this script.
(function () {
  "use strict";
  var box = document.getElementById("console");
  if (!box || !window.Terminal) { return; }
  var state = document.getElementById("console-state");
  var closeButton = document.getElementById("console-close");
  var again = document.getElementById("console-again");
  var term = new window.Terminal({ cursorBlink: true, scrollback: 5000, convertEol: false });
  var fit = window.FitAddon ? new window.FitAddon.FitAddon() : null;
  if (fit) { term.loadAddon(fit); }
  term.open(box);
  if (fit) { fit.fit(); }
  term.focus();

  var scheme = window.location.protocol === "https:" ? "wss://" : "ws://";
  var socket = new WebSocket(scheme + window.location.host + box.getAttribute("data-socket"));
  socket.binaryType = "arraybuffer";
  var encoder = new TextEncoder();
  var ended = false;

  function sendSize() {
    if (socket.readyState === WebSocket.OPEN) {
      socket.send(JSON.stringify({ rows: term.rows, cols: term.cols }));
    }
  }
  function end(why) {
    if (ended) { return; }
    ended = true;
    if (state) { state.textContent = (box.getAttribute("data-ended") || "") + (why ? ": " + why : ""); }
    if (closeButton) { closeButton.hidden = true; }
    if (again) { again.hidden = false; }
    term.options.disableStdin = true;
  }

  socket.addEventListener("open", function () {
    socket.send(JSON.stringify({ ticket: box.getAttribute("data-ticket") || "", rows: term.rows, cols: term.cols }));
    if (state) { state.textContent = ""; }
    if (closeButton) { closeButton.hidden = false; }
  });
  socket.addEventListener("message", function (event) {
    if (typeof event.data === "string") {
      try {
        var said = JSON.parse(event.data);
        if (said && typeof said.closed === "string") { end(said.closed); }
      } catch (ignored) { /* not ours */ }
      return;
    }
    term.write(new Uint8Array(event.data));
  });
  socket.addEventListener("close", function () { end(""); });
  term.onData(function (data) {
    if (!ended && socket.readyState === WebSocket.OPEN) { socket.send(encoder.encode(data)); }
  });
  term.onBinary(function (data) {
    if (ended || socket.readyState !== WebSocket.OPEN) { return; }
    var bytes = new Uint8Array(data.length);
    for (var i = 0; i < data.length; i += 1) { bytes[i] = data.charCodeAt(i) & 255; }
    socket.send(bytes);
  });
  term.onResize(sendSize);
  var waiting = null;
  window.addEventListener("resize", function () {
    if (!fit) { return; }
    window.clearTimeout(waiting);
    waiting = window.setTimeout(function () { fit.fit(); }, 150);
  });
  if (closeButton) {
    closeButton.addEventListener("click", function () { socket.close(); });
  }
})();
