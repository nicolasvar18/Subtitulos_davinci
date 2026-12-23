const isMac = typeof navigator !== "undefined" && navigator.platform.startsWith("Mac");

/** The names on the keys of this computer. */
export const KEYS = { modifier: isMac ? "⌘" : "Ctrl", alt: isMac ? "⌥" : "Alt", shift: isMac ? "⇧" : "Shift" };

/** A button's name followed by the keys that do the same. */
export const withKeys = (label: string, ...keys: string[]) => `${label} (${keys.join(" + ")})`;
