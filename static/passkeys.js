// Passkeys (step 39): adding one on the account page, signing in with one,
// and confirming it's you with one. Each place is an element with
// data-passkey="add|sign-in|confirm", data-start and data-finish (the
// server's two steps), a hidden button [data-passkey-go], a line for news
// [data-passkey-status], and a "needs a browser that supports passkeys" line
// [data-passkey-needs] shown until this script finds support. Words come in
// data-word-* attributes. Nothing here puts text into the page as HTML.
(function () {
  "use strict";
  if (!window.PublicKeyCredential || !navigator.credentials || !window.fetch) { return; }

  function toBase64url(buffer) {
    var bytes = new Uint8Array(buffer);
    var text = "";
    for (var i = 0; i < bytes.length; i += 1) { text += String.fromCharCode(bytes[i]); }
    return btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  function fromBase64url(text) {
    var plain = text.replace(/-/g, "+").replace(/_/g, "/");
    while (plain.length % 4) { plain += "="; }
    var raw = atob(plain);
    var bytes = new Uint8Array(raw.length);
    for (var i = 0; i < raw.length; i += 1) { bytes[i] = raw.charCodeAt(i); }
    return bytes;
  }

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
      return answer.ok && json ? answer.json() : { failed: true };
    });
  }

  function forCreate(options) {
    var key = options.publicKey;
    key.challenge = fromBase64url(key.challenge);
    key.user.id = fromBase64url(key.user.id);
    (key.excludeCredentials || []).forEach(function (one) { one.id = fromBase64url(one.id); });
    return key;
  }

  function forGet(options) {
    var key = options.publicKey;
    key.challenge = fromBase64url(key.challenge);
    (key.allowCredentials || []).forEach(function (one) { one.id = fromBase64url(one.id); });
    return key;
  }

  function extensions(credential) {
    try { return credential.getClientExtensionResults ? credential.getClientExtensionResults() : {}; } catch (e) { return {}; }
  }

  function made(credential) {
    var response = credential.response;
    return {
      id: credential.id,
      rawId: toBase64url(credential.rawId),
      type: credential.type,
      response: {
        attestationObject: toBase64url(response.attestationObject),
        clientDataJSON: toBase64url(response.clientDataJSON),
        transports: response.getTransports ? response.getTransports() : []
      },
      extensions: extensions(credential)
    };
  }

  function used(credential) {
    var response = credential.response;
    return {
      id: credential.id,
      rawId: toBase64url(credential.rawId),
      type: credential.type,
      response: {
        authenticatorData: toBase64url(response.authenticatorData),
        clientDataJSON: toBase64url(response.clientDataJSON),
        signature: toBase64url(response.signature),
        userHandle: response.userHandle ? toBase64url(response.userHandle) : null
      },
      extensions: extensions(credential)
    };
  }

  function value(form, name) {
    var field = form ? form.querySelector("[name='" + name + "']") : null;
    return field ? field.value : "";
  }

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
    button.addEventListener("click", function (event) {
      event.preventDefault();
      var fields = {};
      if (mode === "add") {
        fields.passkey_name = value(form, "passkey_name");
        fields.passkey_proof = value(form, "passkey_proof");
        if (!fields.passkey_name.trim()) { say(word("name")); return; }
      } else if (mode === "sign-in") {
        fields.username = value(form, "username");
        fields.next = value(form, "next");
        if (!fields.username.trim()) { say(word("username")); return; }
      }
      button.disabled = true;
      say(word("working"));
      var ceremony = "";
      post(box.getAttribute("data-start"), fields)
        .then(function (started) {
          if (started.next) { window.location.assign(started.next); return null; }
          if (started.failed || started.error) { throw new Error(started.error || word("failed")); }
          ceremony = started.ceremony;
          return mode === "add"
            ? navigator.credentials.create({ publicKey: forCreate(started.options) }).then(made)
            : navigator.credentials.get({ publicKey: forGet(started.options) }).then(used);
        }, function () { throw new Error(word("failed")); })
        .then(function (answer) {
          if (!answer) { return null; }
          var finish = { ceremony: ceremony, answer: JSON.stringify(answer) };
          if (mode === "sign-in") { finish.next = fields.next; }
          return post(box.getAttribute("data-finish"), finish);
        }, function (error) {
          // The browser's own refusal (cancelled, timed out) or ours.
          var refused = error && (error.name === "NotAllowedError" || error.name === "AbortError");
          throw new Error(refused ? word("cancelled") : ((error && error.message) || word("failed")));
        })
        .then(function (finished) {
          if (!finished) { return; }
          if (finished.next) { window.location.assign(finished.next); return; }
          if (finished.confirmed && form) { form.submit(); return; }
          throw new Error(finished.error || word("failed"));
        })
        .catch(function (error) {
          say(error.message || word("failed"));
          button.disabled = false;
        });
    });
  });
}());
