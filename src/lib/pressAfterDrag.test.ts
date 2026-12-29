// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { installPressAfterDrag } from "./pressAfterDrag";

// jsdom has no PointerEvent: a MouseEvent that carries the pointer's fields.
class FakePointerEvent extends MouseEvent {
  readonly pointerId: number;
  readonly pointerType: string;
  constructor(type: string, init: PointerEventInit = {}) {
    super(type, init);
    this.pointerId = init.pointerId ?? 0;
    this.pointerType = init.pointerType ?? "";
  }
}
if (typeof globalThis.PointerEvent === "undefined") {
  (globalThis as { PointerEvent: unknown }).PointerEvent = FakePointerEvent;
}

/** Stands in for a press from the device: the shim ignores scripted ones. */
const fromDevice = new WeakSet<Event>();
function trusted<E extends Event>(event: E): E {
  fromDevice.add(event);
  return event;
}

describe("installPressAfterDrag", () => {
  let remove = () => {};
  afterEach(() => remove());

  function setup() {
    remove = installPressAfterDrag(window, (event) => fromDevice.has(event));
    const target = document.createElement("div");
    document.body.append(target);
    const seen: string[] = [];
    target.addEventListener("pointerdown", (event) => seen.push(`pointerdown@${event.clientX}:${event.pointerId}`));
    target.addEventListener("mousedown", () => seen.push("mousedown"));
    return { target, seen };
  }

  it("leaves a press that has its pointerdown alone", () => {
    const { target, seen } = setup();
    target.dispatchEvent(trusted(new PointerEvent("pointerdown", { bubbles: true, pointerId: 7, pointerType: "mouse", clientX: 5 })));
    target.dispatchEvent(trusted(new MouseEvent("mousedown", { bubbles: true, clientX: 5 })));
    expect(seen).toEqual(["pointerdown@5:7", "mousedown"]);
  });

  it("supplies the pointerdown the press after a drag came without, once", () => {
    const { target, seen } = setup();
    // A press that turned into a drag: it ends with dragend, no mouseup.
    target.dispatchEvent(trusted(new PointerEvent("pointerdown", { bubbles: true, pointerId: 7, pointerType: "mouse" })));
    target.dispatchEvent(trusted(new MouseEvent("mousedown", { bubbles: true })));
    target.dispatchEvent(new Event("dragend", { bubbles: true }));
    seen.length = 0;
    // The next press: mousedown only.
    target.dispatchEvent(trusted(new MouseEvent("mousedown", { bubbles: true, clientX: 42 })));
    expect(seen).toEqual(["pointerdown@42:7", "mousedown"]);
    target.dispatchEvent(trusted(new MouseEvent("mouseup", { bubbles: true })));
    seen.length = 0;
    // And the one after that is whole again: nothing is added.
    target.dispatchEvent(trusted(new PointerEvent("pointerdown", { bubbles: true, pointerId: 7, pointerType: "mouse", clientX: 9 })));
    target.dispatchEvent(trusted(new MouseEvent("mousedown", { bubbles: true, clientX: 9 })));
    expect(seen).toEqual(["pointerdown@9:7", "mousedown"]);
  });
});
