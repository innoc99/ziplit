import { t } from "./language.js";
import React, { useEffect, useRef, useState } from "react";
import * as Menu from "@radix-ui/react-menubar";

export default function DocumentMenu({ groups, disabled }) {
  const [value, setValue] = useState("");
  const [hints, setHints] = useState(false);
  const bar = useRef(null);
  const previousFocus = useRef(null);
  const accessKey = useRef(null);

  useEffect(() => {
    if (disabled) return;
    let altAlone = false;
    function dismiss() {
      setHints(false);
      setValue("");
      previousFocus.current?.focus();
    }
    function keyDown(event) {
      if (event.key === "Alt") {
        if (!event.repeat) altAlone = true;
        event.preventDefault();
        return;
      }
      altAlone = false;
      if (event.key === "Escape" && hints && !value) {
        event.preventDefault();
        dismiss();
        return;
      }
      if (!(event.altKey || (hints && bar.current?.contains(document.activeElement))) || event.ctrlKey || event.metaKey) return;
      const key = event.key.toLowerCase();
      const trigger = Array.from(bar.current.querySelectorAll("[data-key]")).find(el => el.dataset.key === key);
      if (!trigger) return;
      event.preventDefault();
      if (!hints) previousFocus.current = document.activeElement;
      accessKey.current = key;
      setHints(true);
      trigger.focus();
      setValue(key);
    }
    function keyUp(event) {
      if (event.key !== "Alt" || !altAlone) return;
      altAlone = false;
      if (hints || value) return dismiss();
      previousFocus.current = document.activeElement;
      setHints(true);
      bar.current.querySelector("[data-key]")?.focus();
    }
    function clearHints() { altAlone = false; setHints(false); }
    window.addEventListener("keydown", keyDown);
    window.addEventListener("keyup", keyUp);
    window.addEventListener("pointerdown", clearHints);
    window.addEventListener("blur", clearHints);
    return () => {
      window.removeEventListener("keydown", keyDown);
      window.removeEventListener("keyup", keyUp);
      window.removeEventListener("pointerdown", clearHints);
      window.removeEventListener("blur", clearHints);
    };
  }, [disabled, hints, value]);

  return <Menu.Root ref={bar} className="menubar" aria-label={t("주 메뉴")} loop value={value}
    onBlur={event => { if (!event.relatedTarget?.closest('[role="menu"], [role="menubar"]')) setHints(false); }}
    onValueChange={setValue}>
    {groups.map(({ key, label, items }) => <Menu.Menu key={key} value={key}>
      <Menu.Trigger data-key={key} aria-keyshortcuts={"Alt+" + key.toUpperCase()}>{label}{hints && <span>(<u>{key.toUpperCase()}</u>)</span>}</Menu.Trigger>
      <Menu.Portal><Menu.Content className="menu" align="start" sideOffset={3} collisionPadding={6}
        onCloseAutoFocus={event => {
          if (document.querySelector('[role="dialog"]')) event.preventDefault();
        }}
        onOpenAutoFocus={event => {
          if (accessKey.current !== key) return;
          accessKey.current = null;
          event.preventDefault();
          event.currentTarget.querySelector('[role="menuitem"]:not([data-disabled])')?.focus();
        }}>
        {items.map((item, i) => item ? <Menu.Item key={item.label} disabled={item.disabled}
          onSelect={() => { setHints(false); requestAnimationFrame(item.run); }}>
          {item.label}{item.shortcut && <kbd>{item.shortcut}</kbd>}
        </Menu.Item> : <Menu.Separator key={i} className="menu-separator" />)}
      </Menu.Content></Menu.Portal>
    </Menu.Menu>)}
  </Menu.Root>;
}
