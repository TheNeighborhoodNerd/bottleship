// Passkeys (step 39): adding one on the account page, signing in with one,
// and confirming it's you with one. Each place is an element with
// data-passkey="add|sign-in|confirm", data-start and data-finish (the
// server's two steps), a hidden button [data-passkey-go], a line for news
// [data-passkey-status], and a "needs a browser that supports passkeys" line
// [data-passkey-needs] shown until this script finds support. Words come in
// data-word-* attributes. Nothing here puts text into the page as HTML.
//
// The browser's own part (turning the server's options into the call, the
// answer back into text, and telling apart why a call failed) is
// SimpleWebAuthn's, vendored in static/vendor/simplewebauthn/ (MIT, no CDN).
// The sign-in box may also carry data-auto-start and data-auto-finish: the
// username field then offers the passkeys the browser holds by itself
// (passkey autofill), without a name typed first.
(function () {
  "use strict";
  var lib = window.SimpleWebAuthnBrowser;
  if (!lib || !lib.browserSupportsWebAuthn || !lib.browserSupportsWebAuthn() || !window.fetch) { return; }

  function post(url, fields) {
    var body = new URLSearchParams();
    Object.keys(fields).forEach(function (key) { body.append(key, fields[key]); });
    return fetch(url, {
      method: "POST",
      credentials: "same-origin",
      cache: "no-store",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body
    }).then(function (answer) {
      var json = (answer.headers.get("content-type") || "").indexOf("application/json") === 0;
      if (answer.ok && json) { return answer.json(); }
      // Not the passkey's fault, and the page says which it is: sent to
      // choose a password first, or the server could not answer.
      var first = answer.redirected && answer.url.indexOf("notice=choose_password") !== -1;
      return { failed: true, why: first ? "password" : answer.status >= 500 ? "server" : "failed" };
    });
  }

  // What the server reads: only the fields it knows, the library's names
  // for them mapped to its own ("clientExtensionResults" is "extensions").
  function made(result) {
    return {
      id: result.id,
      rawId: result.rawId,
      type: result.type,
      response: {
        attestationObject: result.response.attestationObject,
        clientDataJSON: result.response.clientDataJSON,
        transports: result.response.transports || []
      },
      extensions: result.clientExtensionResults || {}
    };
  }

  function used(result) {
    return {
      id: result.id,
      rawId: result.rawId,
      type: result.type,
      response: {
        authenticatorData: result.response.authenticatorData,
        clientDataJSON: result.response.clientDataJSON,
        signature: result.response.signature,
        userHandle: result.response.userHandle || null
      },
      extensions: result.clientExtensionResults || {}
    };
  }

  function value(form, name) {
    var field = form ? form.querySelector("[name='" + name + "']") : null;
    return field ? field.value : "";
  }

  // An error with words of ours (shown as they are).
  function ours(text) {
    var error = new Error(text);
    error.plain = true;
    return error;
  }

  // Whether the browser ended the call because nobody answered, or the
  // person (or a newer call) cancelled it.
  function cancelled(error) {
    return !!error && (error.name === "NotAllowedError" || error.name === "AbortError" ||
      error.code === "ERROR_CEREMONY_ABORTED");
  }

  // A host's permissions (#610): the passkey signs the ticked list, the form
  // carries the answer to the host, and the host checks it.
  document.querySelectorAll("[data-approve]").forEach(function (box) {
    var form = box.closest("form");
    var dialog = box.querySelector("dialog");
    if (!form || !dialog || !dialog.showModal) { return; }
    var status = box.querySelector("[data-approve-status]");
    var bar = box.closest(".save-bar");
    var others = bar ? Array.prototype.filter.call(bar.children, function (child) {
      return child !== box && !child.classList.contains("save-bar-note");
    }) : [];
    others.forEach(function (child) { child.hidden = true; });
    box.hidden = false;
    function say(text) { status.textContent = text; status.hidden = !text; }
    function part(name) { return box.querySelector("[data-approve-" + name + "]"); }
    part("code").addEventListener("click", function () {
      others.forEach(function (child) { child.hidden = false; });
      box.hidden = true;
    });
    function changed(wasTicked) {
      return Array.prototype.filter.call(
        form.querySelectorAll("input[type=checkbox][name=allow]:not(:disabled)"),
        function (tick) { return tick.checked !== tick.defaultChecked && tick.defaultChecked === wasTicked; }
      ).map(function (tick) {
        var label = form.querySelector("label[for='" + tick.id + "']");
        return label ? label.textContent : tick.value;
      });
    }
    function list(name, words) {
      var line = part(name);
      line.hidden = !words.length;
      line.querySelector("span").textContent = words.join(", ");
    }
    part("go").addEventListener("click", function () {
      var allow = changed(false);
      var stop = changed(true);
      if (!allow.length && !stop.length) { say(box.getAttribute("data-nothing")); return; }
      say("");
      list("allow", allow);
      list("stop", stop);
      dialog.showModal();
    });
    part("no").addEventListener("click", function () { dialog.close(); });
    part("yes").addEventListener("click", function () {
      dialog.close();
      var body = new URLSearchParams(new FormData(form));
      body.delete("code");
      fetch(box.getAttribute("data-approve"), {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: body
      }).then(function (answer) { return answer.json(); }).then(function (started) {
        if (!started.options) { throw ours(started.error || ""); }
        return lib.startAuthentication({ optionsJSON: started.options.publicKey });
      }).then(function (result) {
        form.elements.authenticator_data.value = result.response.authenticatorData;
        form.elements.client_data.value = result.response.clientDataJSON;
        form.elements.signature.value = result.response.signature;
        form.elements.code.value = "";
        form.requestSubmit();
      }).catch(function (error) {
        say(error && error.plain ? error.message : String((error && error.message) || error));
      });
    });
  });

  document.querySelectorAll("[data-passkey]").forEach(function (box) {
    var mode = box.getAttribute("data-passkey");
    var button = box.querySelector("[data-passkey-go]");
    var status = box.querySelector("[data-passkey-status]");
    var needs = box.querySelector("[data-passkey-needs]");
    var form = box.closest("form");
    if (!button) { return; }
    button.hidden = false;
    if (needs) { needs.hidden = true; }
    function word(name) { return box.getAttribute("data-word-" + name) || ""; }
    // Enter in the add form runs the passkey step (the form itself is only
    // the place for its fields).
    if (mode === "add" && form) {
      form.addEventListener("submit", function (event) { event.preventDefault(); button.click(); });
    }
    function say(text) {
      if (!status) { return; }
      status.textContent = text;
      status.hidden = !text;
    }
    // Why a call failed, in the page's words.
    function why(error) {
      if (error && error.plain) { return error.message || word("failed"); }
      var code = error && error.code;
      if (code === "ERROR_AUTHENTICATOR_PREVIOUSLY_REGISTERED") { return word("registered"); }
      if (code === "ERROR_INVALID_DOMAIN" || code === "ERROR_INVALID_RP_ID") { return word("site"); }
      return cancelled(error) ? word("cancelled") : word("failed");
    }

    // Whether a sign-in is under way, and what offers passkeys again after it
    // (passkey autofill, below).
    var busy = false;
    var offer = null;

    button.addEventListener("click", function (event) {
      event.preventDefault();
      var fields = {};
      if (mode === "add") {
        fields.passkey_name = value(form, "passkey_name");
        fields.passkey_proof = value(form, "passkey_proof");
        fields.passkey_code = value(form, "passkey_code");
        if (!fields.passkey_name.trim()) { say(word("name")); return; }
      } else if (mode === "sign-in") {
        fields.username = value(form, "username");
        fields.next = value(form, "next");
        if (!fields.username.trim()) { say(word("username")); return; }
      }
      button.disabled = true;
      busy = true;
      say(word("working"));
      var ceremony = "";
      post(box.getAttribute("data-start"), fields)
        .catch(function () { throw ours(word("server")); })
        .then(function (started) {
          if (started.next) { window.location.assign(started.next); return null; }
          if (started.failed || started.error || !started.options || !started.options.publicKey) {
            throw ours(started.error || word(started.why || "failed"));
          }
          ceremony = started.ceremony;
          var optionsJSON = started.options.publicKey;
          return mode === "add"
            ? lib.startRegistration({ optionsJSON: optionsJSON }).then(made)
            : lib.startAuthentication({ optionsJSON: optionsJSON }).then(used);
        })
        .then(function (answer) {
          if (!answer) { return null; }
          var finish = { ceremony: ceremony, answer: JSON.stringify(answer) };
          if (mode === "sign-in") { finish.next = fields.next; }
          return post(box.getAttribute("data-finish"), finish);
        })
        .then(function (finished) {
          if (!finished) { return; }
          if (finished.next) { window.location.assign(finished.next); return; }
          if (finished.confirmed && form) { form.submit(); return; }
          throw ours(finished.error || word(finished.why || "failed"));
        })
        .catch(function (error) {
          say(why(error));
          button.disabled = false;
          busy = false;
          if (offer) { offer(); }
        });
    });

    // Passkey autofill: the browser offers the passkeys it holds for this
    // site on the username field, and one choice signs in. The server's
    // options for it name nobody; the call waits until a passkey is chosen
    // (or the button above starts a call of its own, which ends this one).
    // The options last five minutes, so a page left open asks for new ones
    // before that; the library ends the older call by itself.
    var autoStart = box.getAttribute("data-auto-start");
    var autoFinish = box.getAttribute("data-auto-finish");
    var FRESH = 4 * 60 * 1000;
    var offeredAt = 0;
    function offerPasskeys() {
      if (busy) { return; }
      offeredAt = Date.now();
      var ceremony = "";
      var chosen = false;
      post(autoStart, {})
        .then(function (started) {
          if (busy || started.failed || started.error || !started.options || !started.options.publicKey) {
            return null;
          }
          ceremony = started.ceremony;
          return lib.startAuthentication({
            optionsJSON: started.options.publicKey,
            useBrowserAutofill: true
          }).then(used);
        })
        .then(function (answer) {
          if (!answer) { return null; }
          chosen = true;
          busy = true;
          say(word("working"));
          return post(autoFinish, {
            ceremony: ceremony,
            answer: JSON.stringify(answer),
            next: value(form, "next")
          });
        })
        .then(function (finished) {
          if (!finished) { return; }
          if (finished.next) { window.location.assign(finished.next); return; }
          busy = false;
          say(finished.error || word(finished.why || "failed"));
          offerPasskeys();
        })
        .catch(function (error) {
          // Nobody chose a passkey (a newer call ended this one, or there is
          // no network): nothing to say, and nothing of the button's to touch.
          if (!chosen || cancelled(error)) { return; }
          busy = false;
          say(word("failed"));
        });
    }
    function offerWhenOld() {
      if (!document.hidden && Date.now() - offeredAt >= FRESH) { offerPasskeys(); }
    }
    if (mode === "sign-in" && autoStart && autoFinish && lib.browserSupportsWebAuthnAutofill) {
      lib.browserSupportsWebAuthnAutofill().then(function (supported) {
        if (!supported || !form || !form.querySelector("input[autocomplete~='webauthn']")) { return; }
        offer = offerPasskeys;
        offerPasskeys();
        window.setInterval(offerWhenOld, 15 * 1000);
        document.addEventListener("visibilitychange", offerWhenOld);
      }).catch(function () { /* No autofill here: the button is enough. */ });
    }
  });
}());
