/* A press while a page comes in, for Chromium browsers (2026-12-25).
 *
 * Going from page to page, the browser lays a picture of the page over it. In
 * Firefox and LibreWolf clicks go through that (::view-transition in
 * bottleship.css); in Chromium they land on it and were lost for up to a
 * second. So a press that lands on it ends the animation, and the click is
 * passed on to what lies under the pointer.
 *
 * Only to what opens something: a link, a tab, a menu. Never to a button that
 * sends a form or does something, as the person may still have been aiming at
 * the page before; that click is dropped, and the next one is a normal one.
 *
 * Loaded before the first frame, not deferred. Does nothing on a page that
 * comes in without the animation. */
(() => {
  'use strict';
  const root = document.documentElement;
  const CONTROLS = 'a, button, input, select, textarea, label, summary, option, [role], [tabindex], [contenteditable]';
  const OPENS = 'a[href], summary, button[type="button"]:is([role="tab"], [aria-expanded], [aria-haspopup], [popovertarget])';

  /** The control there, if it is one that only opens something. */
  const opener = (event) => {
    const under = document.elementFromPoint(event.clientX, event.clientY);
    const control = under && under.closest(CONTROLS);
    return control && control.matches(OPENS) ? { under, control } : null;
  };

  addEventListener('pagereveal', (reveal) => {
    const transition = reveal.viewTransition;
    if (!transition) return;
    const stop = () => removeEventListener('pointerdown', press, true);
    const press = (down) => {
      // On anything but the browser's picture, it has reached the page.
      if (!down.isTrusted || down.target !== root) return;
      stop();
      transition.skipTransition();
      if (down.button !== 0 || !down.isPrimary) return;
      addEventListener('click', (click) => {
        if (!click.isTrusted || click.target !== root) return;
        // Pressed and let go on the same control, as for any click.
        const from = opener(down);
        const to = opener(click);
        if (!from || !to || from.control !== to.control) return;
        click.stopImmediatePropagation();
        to.control.focus({ preventScroll: true });
        to.under.dispatchEvent(new MouseEvent('click', {
          bubbles: true, cancelable: true, composed: true, view: window, detail: 1,
          clientX: click.clientX, clientY: click.clientY,
          ctrlKey: click.ctrlKey, shiftKey: click.shiftKey, altKey: click.altKey, metaKey: click.metaKey,
        }));
      }, { capture: true, once: true });
    };
    addEventListener('pointerdown', press, true);
    transition.finished.then(stop, stop);
  });
})();
