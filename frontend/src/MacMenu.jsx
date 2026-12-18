import React, { useEffect, useRef, useState } from "react";
import { Menu } from "@tauri-apps/api/menu";
import DocumentMenu from "./DocumentMenu.jsx";
import { shortcut } from "./zipDrop.js";

// 메뉴 모양이 바뀔 때만 교체하고 클릭 시점의 선택과 작업 상태를 사용해요.
export default function MacMenu({ groups, disabled }) {
  const current = useRef();
  const queue = useRef(Promise.resolve());
  const [fallback, setFallback] = useState(false);
  current.current = { groups, disabled };
  const signature = JSON.stringify(groups);
  useEffect(() => {
    let active = true;
    queue.current = queue.current.then(async () => {
      if (!active || fallback) return;
      const items = groups.map(({ key, label, items }, group) => {
        const entries = items.map((item, index) => !item ? { item: "Separator" } : {
          text: item.label,
          enabled: !(item.disabled || disabled),
          accelerator: item.shortcut?.replace("Ctrl+", "Cmd+").replace("Alt+F4", "Cmd+W"),
          action: () => {
            const entry = current.current.groups[group]?.items[index];
            if (!entry || entry.disabled || current.current.disabled || item.label !== entry.label) return;
            if (entry.shortcut === "Ctrl+A" && document.activeElement?.matches("input, textarea")) {
              document.activeElement.select();
              return;
            }
            entry.run();
          },
        });
        if (key === "e") entries.unshift(...["Undo","Redo","Separator","Cut","Copy","Paste","Separator"].map(item => ({item})));
        return { text: label, items: entries };
      });
      items.unshift({ text: "ZipLit", items: ["Services","Separator","Hide","HideOthers","ShowAll","Separator","Quit"].map(item => ({item})) });
      const menu = await Menu.new({ items });
      try {
        if (active) {
          const previous = await menu.setAsAppMenu();
          await previous?.close();
        }
      } finally {
        await menu.close();
      }
    }).catch(() => { if (active) setFallback(true); });
    return () => { active = false; };
  }, [signature, disabled, fallback]);
  if (!fallback) return null;
  return <DocumentMenu disabled={disabled} groups={groups.map(group => ({ ...group,
    items: group.items.map(item => item && ({ ...item, shortcut: item.shortcut && shortcut(item.shortcut) })),
  }))} />;
}
