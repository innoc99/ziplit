import React, { useState } from "react";
import { t, items } from "./language.js";
import { Button } from "./ui.jsx";

export default function CreateOptions({ count, onSave }) {
  const [password, setPassword] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const protectedZip = password.length > 0;
  const mismatch = password !== confirmation;
  return <>
    <details className="create-options">
      <summary>{t("고급 옵션")}{protectedZip && <small>{t("암호 설정됨")}</small>}</summary>
      <div className="unlock">
        <label>{t("암호 (선택)")}<input type="password" autoComplete="new-password"
          value={password} onChange={e => setPassword(e.target.value)} /></label>
        <label>{t("암호 확인")}<input type="password" autoComplete="new-password"
          value={confirmation} onChange={e => setConfirmation(e.target.value)}
          aria-invalid={Boolean(confirmation && mismatch)} /></label>
        {confirmation && mismatch && <p role="alert">{t("두 암호가 달라요.")}</p>}
        <p>{t("AES-256으로 파일 내용을 보호해요. 파일 이름은 보여요.")}</p>
      </div>
    </details>
    <div className="modal-foot">
      <span>{items(count)}</span>
      <Button variant="default" disabled={!count || mismatch}
        onClick={() => onSave(protectedZip ? password : undefined)}>{t("저장 위치 선택")}</Button>
    </div>
  </>;
}
