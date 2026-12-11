/** Keep the stored accelerator portable; render native modifier names on macOS. */
export function shortcutLabel(shortcut: string) {
  if (!/Mac/i.test(navigator.platform)) return shortcut;
  return shortcut.split("+").map((key) => ({ Super: "⌘", Meta: "⌘", Cmd: "⌘", Command: "⌘", Ctrl: "⌃", Control: "⌃", Shift: "⇧", Alt: "⌥", Space: "Space" }[key] ?? key)).join(" ");
}

export function hotkeyFrom(event: Pick<KeyboardEvent, "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">) {
  const code = event.code;
  if (!/^(Key[A-Z]|Digit[0-9]|F([1-9]|1[0-9]|2[0-4])|Space|Enter|Tab|Backspace|Delete|Insert|Home|End|PageUp|PageDown|Arrow(Up|Down|Left|Right)|Backquote|Minus|Equal|BracketLeft|BracketRight|Backslash|Semicolon|Quote|Comma|Period|Slash)$/.test(code)) return null;
  const key = code.startsWith("Key") ? code.slice(3) : code.startsWith("Digit") ? code.slice(5) : code;
  const parts = [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift", event.metaKey && "Super"].filter(Boolean);
  if (parts.length === 0 && !/^F\d+$/.test(key)) return null;
  return [...parts, key].join("+");
}
