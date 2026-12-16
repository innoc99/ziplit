import React, { useEffect, useRef, useState } from "react";
import { Button, Modal } from "./ui.jsx";
import { t } from "./language.js";
import { bytes } from "./FileList.jsx";

export function extension(name) {
  const point = name.lastIndexOf(".");
  return point > 0 ? name.slice(point + 1).toLowerCase() : "";
}

export function EditDialog({ dialog, close, submit }) {
  const [value, setValue] = useState(dialog.value ?? "");
  const isText = dialog.action === "comment";
  const needsName = ["rename", "folder"].includes(dialog.action);
  return <Modal title={t(dialog.title)} onClose={close}>
    <form onSubmit={e => { e.preventDefault(); submit(value); }}>
      {dialog.detail && <p className="entry-detail">{dialog.detail}</p>}
      {isText && <textarea className="entry-edit" aria-label={t("코멘트")} value={value} autoFocus onChange={e => setValue(e.target.value)} />}
      {needsName && <input className="entry-edit" aria-label={t("이름")} value={value} required autoFocus onFocus={e => e.target.select()} onChange={e => setValue(e.target.value)} />}
      <div className="modal-foot"><Button type="button" onClick={close}>{t("취소")}</Button>
        <Button type="submit" variant="default" disabled={needsName && !value.trim()}>{t(dialog.button || "저장")}</Button></div>
    </form>
  </Modal>;
}

export function PropertyDialog({ info, close }) {
  return <Modal title={t("압축 속성")} onClose={close}>
    <dl className="archive-properties">{[["압축 형식", info.format], ["파일", info.files], ["폴더", info.folders], ["크기", bytes(info.bytes)], ["압축 크기", bytes(info.packed)], ["암호", t(info.encrypted ? "설정됨" : "없음")]].map(([key,value]) =>
      <React.Fragment key={key}><dt>{t(key)}</dt><dd>{value}</dd></React.Fragment>)}</dl>
    <Button onClick={close}>{t("닫기")}</Button>
  </Modal>;
}

export function RowMenu({ menu, actions, close }) {
  const ref = useRef(null), previousFocus = useRef(null);
  useEffect(() => {
    const el = ref.current;
    el.style.left = Math.max(0, Math.min(menu.x, innerWidth - el.offsetWidth)) + "px";
    el.style.top = Math.max(0, Math.min(menu.y, innerHeight - el.offsetHeight)) + "px";
    const before = document.activeElement;
    previousFocus.current = before;
    el.querySelector("button:enabled")?.focus();
    const outside = e => { if (!el.contains(e.target)) close(); };
    window.addEventListener("pointerdown", outside, true);
    return () => { window.removeEventListener("pointerdown", outside, true); if (el.contains(document.activeElement)) before?.focus(); };
  }, [menu]);
  return <div role="menu" ref={ref} className="row-menu menu" onKeyDown={e => {
    const choices = [...ref.current.querySelectorAll("button:enabled")];
    if (e.key === "Escape") {
      e.preventDefault();
      previousFocus.current?.focus();
      close();
      return;
    }
    if (e.key === "Tab") { close(); return; }
    if (["ArrowDown","ArrowUp"].includes(e.key) && choices.length) {
      e.preventDefault(); choices[(choices.indexOf(document.activeElement)+(e.key === "ArrowUp" ? -1 : 1)+choices.length)%choices.length].focus();
    }
  }}>{actions.map(a => <button role="menuitem" key={a.label} disabled={a.disabled} onClick={() => { close(); a.run(); }}>{a.label}</button>)}</div>;
}
