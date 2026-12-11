import test from "node:test";
import assert from "node:assert/strict";
import { hotkeyFrom, shortcutLabel } from "../src/shortcuts.ts";

const event = (code, modifiers = {}) => ({ code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...modifiers });

test("macOS Command, Option and Control combinations", () => {
  assert.equal(hotkeyFrom(event("Space", { metaKey: true, shiftKey: true })), "Shift+Super+Space");
  assert.equal(hotkeyFrom(event("KeyD", { altKey: true })), "Alt+D");
  assert.equal(hotkeyFrom(event("KeyD", { ctrlKey: true, shiftKey: true })), "Ctrl+Shift+D");
});

test("physical key codes work independently of the input language", () => {
  assert.equal(hotkeyFrom({ ...event("KeyF", { metaKey: true }), key: "а" }), "Super+F");
  assert.equal(hotkeyFrom(event("Digit1", { altKey: true })), "Alt+1");
  assert.equal(hotkeyFrom(event("ArrowDown", { ctrlKey: true })), "Ctrl+ArrowDown");
});

test("ignore modifiers, unsupported keys and unmodified typing", () => {
  for (const code of ["MetaLeft", "ShiftRight", "ControlLeft", "AltRight", "", "Fn", "CapsLock", "KeyA", "Space", "F25"]) {
    assert.equal(hotkeyFrom(event(code)), null, code);
  }
  assert.equal(hotkeyFrom(event("F12")), "F12");
});

test("native macOS shortcut labels", () => {
  const original = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { platform: "MacIntel" } });
  try { assert.equal(shortcutLabel("Shift+Super+Space"), "⇧ ⌘ Space"); }
  finally {
    if (original) Object.defineProperty(globalThis, "navigator", original);
    else delete globalThis.navigator;
  }
});
