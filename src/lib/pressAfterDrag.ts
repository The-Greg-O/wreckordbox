/**
 * The press after a drag and drop, given back its `pointerdown`.
 *
 * WebKitGTK ends an HTML drag (a track row carried to the player, a playlist
 * or a Stick) without a `pointerup` or `pointercancel`, so it still counts
 * the pointer as down: the next press arrives as a `mousedown` with no
 * `pointerdown` before it, and its release as a `pointerup` alone. Everything
 * here that answers a press by pointer events (the overview, the expanded
 * wave, the list's own handlers, "click elsewhere" listeners) missed that one
 * press, which is why the first click on a waveform after dragging a track in
 * did nothing and the second worked [OBS: the dev build on WebKitGTK 2.54.1,
 * real pointer input, 2026-11-28: `drop`, `dragend`, then `mousedown` with no
 * `pointerdown`].
 *
 * So the missing event is supplied: a `mousedown` that no `pointerdown`
 * preceded dispatches one at the same target, with the mouse's own pointer id
 * so `setPointerCapture` holds for the real moves and release that follow.
 * A browser that sends both is untouched.
 */
export function installPressAfterDrag(
  win: Window = window,
  /** Whether an event came from the device rather than a script; a test's own answer. */
  real: (event: Event) => boolean = (event) => event.isTrusted,
): () => void {
  /** Whether the press now under way has had its `pointerdown`. */
  let pressed = false;
  /** The mouse's pointer id, learned from any real pointer event. */
  let mouseId = 1;

  const onPointerDown = (event: PointerEvent) => {
    if (event.pointerType === "mouse" || event.pointerType === "") {
      pressed = true;
      if (real(event)) mouseId = event.pointerId;
    }
  };
  const onPointerMove = (event: PointerEvent) => {
    if (real(event) && event.pointerType === "mouse") mouseId = event.pointerId;
  };
  const released = () => { pressed = false; };
  const onMouseDown = (event: MouseEvent) => {
    if (!real(event) || pressed) return;
    pressed = true;
    const target = event.target;
    if (!(target instanceof Element)) return;
    target.dispatchEvent(new PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, composed: true,
      pointerId: mouseId, pointerType: "mouse", isPrimary: true,
      button: event.button, buttons: event.buttons,
      clientX: event.clientX, clientY: event.clientY, screenX: event.screenX, screenY: event.screenY,
      ctrlKey: event.ctrlKey, shiftKey: event.shiftKey, altKey: event.altKey, metaKey: event.metaKey,
    }));
  };

  win.addEventListener("pointerdown", onPointerDown, true);
  win.addEventListener("pointermove", onPointerMove, true);
  win.addEventListener("mousedown", onMouseDown, true);
  // A press is over at its release, or when it turned into a drag (which
  // ends with neither `mouseup` nor `pointerup`).
  win.addEventListener("mouseup", released, true);
  win.addEventListener("dragend", released, true);
  win.addEventListener("drop", released, true);
  return () => {
    win.removeEventListener("pointerdown", onPointerDown, true);
    win.removeEventListener("pointermove", onPointerMove, true);
    win.removeEventListener("mousedown", onMouseDown, true);
    win.removeEventListener("mouseup", released, true);
    win.removeEventListener("dragend", released, true);
    win.removeEventListener("drop", released, true);
  };
}
