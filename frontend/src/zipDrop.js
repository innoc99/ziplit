export const mac = /^Mac/.test(globalThis.navigator?.platform ?? "");

export const primary = (event, apple = mac) => apple ? event.metaKey : event.ctrlKey;
export const shortcut = (label, apple = mac) => apple
  ? label.replaceAll("Ctrl+", "⌘").replaceAll("Ctrl", "⌘").replace("Alt+↑", "⌘↑").replace("Alt+F4", "⌘W")
  : label;

// Wry의 AppKit 좌표는 포인트, WebView2 좌표는 물리 픽셀이다.
export function dropPoint({ x, y }, ratio, isMac = mac) {
  const scale = isMac ? 1 : ratio;
  return [x / scale, y / scale];
}

export function zipTarget(hit, viewport, archive) {
  if (!hit || !viewport?.contains(hit)) return null;
  if (archive) {
    return archive.editable ? { element: viewport, path: archive.path } : null;
  }
  const element = hit.closest("[data-zip]");
  return element ? { element, path: element.dataset.zip } : null;
}
