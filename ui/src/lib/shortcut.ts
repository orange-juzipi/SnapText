import type { DesktopPlatform } from "@/lib/tauri";

/** 按操作系统显示快捷键，同时保留后端配置的原始值。 */
export function formatShortcutForPlatform(value: string, platform: DesktopPlatform) {
  return value
    .split("+")
    .map((token) => formatShortcutTokenForPlatform(token, platform))
    .join("+");
}

/** 将单个键名转换为当前平台的可读名称。 */
function formatShortcutTokenForPlatform(
  token: string,
  platform: DesktopPlatform,
) {
  const trimmed = token.trim();
  const normalized = shortcutTokenLookupKey(trimmed);
  const modifier = formatShortcutModifierForPlatform(normalized, platform);
  if (modifier) return modifier;
  const key = formatShortcutKeyForPlatform(normalized, platform);
  if (key) return key;
  if (trimmed.length === 1) return trimmed.toUpperCase();
  return trimmed;
}

/** 解析修饰键及跨平台修饰键的别名。 */
function formatShortcutModifierForPlatform(
  token: string,
  platform: DesktopPlatform,
) {
  switch (token) {
    case "alt":
    case "option":
      return platform === "macos" ? "Option" : "Alt";
    case "cmd":
    case "command":
    case "meta":
    case "super":
      if (platform === "macos") return "Command";
      return platform === "windows" ? "Win" : "Super";
    case "cmdorctrl":
    case "commandorcontrol":
    case "commandorctrl":
    case "cmdorcontrol":
      return platform === "macos" ? "Command" : "Ctrl";
    case "control":
    case "ctrl":
      return platform === "macos" ? "Control" : "Ctrl";
    case "shift":
      return "Shift";
    default:
      return "";
  }
}

/** 为导航键和编辑键选择对应平台的名称。 */
function formatShortcutKeyForPlatform(
  token: string,
  platform: DesktopPlatform,
) {
  switch (token) {
    case "arrowdown":
    case "down":
      return "Down";
    case "arrowleft":
    case "left":
      return "Left";
    case "arrowright":
    case "right":
      return "Right";
    case "arrowup":
    case "up":
      return "Up";
    case "backspace":
      return platform === "macos" ? "Delete" : "Backspace";
    case "delete":
      return platform === "macos" ? "Forward Delete" : "Delete";
    case "enter":
    case "return":
      return platform === "macos" ? "Return" : "Enter";
    case "esc":
    case "escape":
      return "Esc";
    case "pagedown":
      return "Page Down";
    case "pageup":
      return "Page Up";
    case "space":
      return "Space";
    default:
      return "";
  }
}

/** 将输入框里的快捷键还原为原生配置使用的格式。 */
export function normalizeShortcutForConfig(value: string) {
  return value
    .split("+")
    .map(normalizeShortcutTokenForConfig)
    .join("+");
}

/** 规范化一个修饰键或按键并保留未知键名。 */
function normalizeShortcutTokenForConfig(token: string) {
  const trimmed = token.trim();
  if (!trimmed) return "";
  const normalized = shortcutTokenLookupKey(trimmed);
  const configName = SHORTCUT_CONFIG_TOKEN_NAMES[normalized];
  if (configName) return configName;
  if (/^f\d{1,2}$/.test(normalized)) return normalized.toUpperCase();
  if (trimmed.length === 1) return trimmed.toUpperCase();
  return trimmed;
}

/** 忽略键名的大小写和空格以匹配配置别名。 */
function shortcutTokenLookupKey(token: string) {
  return token.toLowerCase().replace(/\s+/g, "");
}

const SHORTCUT_CONFIG_TOKEN_NAMES: Record<string, string> = {
  alt: "Alt",
  arrowdown: "Down",
  arrowleft: "Left",
  arrowright: "Right",
  arrowup: "Up",
  backspace: "Backspace",
  cmd: "Cmd",
  cmdorcontrol: "CmdOrCtrl",
  cmdorctrl: "CmdOrCtrl",
  command: "Cmd",
  commandorcontrol: "CmdOrCtrl",
  commandorctrl: "CmdOrCtrl",
  control: "Ctrl",
  ctrl: "Ctrl",
  delete: "Delete",
  down: "Down",
  end: "End",
  enter: "Enter",
  esc: "Escape",
  escape: "Escape",
  forwarddelete: "Delete",
  home: "Home",
  insert: "Insert",
  left: "Left",
  meta: "Super",
  option: "Alt",
  pagedown: "PageDown",
  pageup: "PageUp",
  return: "Enter",
  right: "Right",
  shift: "Shift",
  space: "Space",
  super: "Super",
  tab: "Tab",
  up: "Up",
  win: "Super",
  windows: "Super",
};
