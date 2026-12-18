import { mac, shortcut } from "./zipDrop.js";
import React, { useRef, useState } from "react";
import { t, items } from "./language.js";
import { Button } from "./ui.jsx";

export default function CreateOptions({ count, onSave }) {
  const [format, setFormat] = useState("zip");
  const [level, setLevel] = useState("");
  const [volume, setVolume] = useState("0");
  const [separate, setSeparate] = useState(false);
  const [password, setPassword] = useState("");
  const [verifyAfter, setVerifyAfter] = useState(false);
  const [confirmation, setConfirmation] = useState("");
  const [generated, setGenerated] = useState(false);
  const [notice, setNotice] = useState("");
  const passwordField = useRef(null);

  function generatePassword() {
    const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    const bytes = crypto.getRandomValues(new Uint8Array(32));
    const value = Array.from(bytes, byte => alphabet[byte & 63]).join("");
    setPassword(value);
    setConfirmation(value);
    setGenerated(true);
    setNotice("");
  }

  async function copyPassword() {
    try {
      await navigator.clipboard.writeText(password);
      setNotice("암호를 복사했어요.");
    } catch {
      passwordField.current?.select();
      setNotice("선택된 암호를 Ctrl+C로 복사해 주세요.");
    }
  }

  const protectedArchive = password.length > 0;
  const mismatch = password !== confirmation;
  const unsupportedSplit = format === "zip" && protectedArchive && Number(volume) > 0;
  const build = { format, level: level === "" ? null : Number(level), volumeMib: Number(volume), separate };

  function changeFormat(event) {
    const next = event.target.value;
    setFormat(next);
    if (next === "sfx") setVolume("0");
  }
  return <>
    <label className="archive-setting">{t("압축 형식")}<select value={format} onChange={changeFormat}>
      <option value="zip">ZIP</option><option value="7z">7Z</option>{!mac && <option value="sfx">{t("자동 풀림 파일 (.exe)")}</option>}
    </select></label>
    <details className="create-options">
      <summary>{t("고급 옵션")}{protectedArchive && <small>{t("암호 설정됨")}</small>}</summary>
      <label className="archive-setting">{t("압축률")}<select value={level} onChange={e=>setLevel(e.target.value)}>
        {[["","기본 설정"],["0","저장만"],["1","빠르게"],["5","보통"],["9","최대 압축"]].map(([value,key])=><option key={value} value={value}>{t(key)}</option>)}
      </select></label>
      {format!=="sfx" && <label className="archive-setting">{t("분할 크기")}<select value={volume} onChange={e=>setVolume(e.target.value)}>
        <option value="0">{t("분할 안 함")}</option>{[1,10,100,512,1024,4096].map(n=><option key={n} value={n}>{n} MiB</option>)}
      </select></label>}
      <label className="verify-option"><input type="checkbox" checked={separate} onChange={e=>setSeparate(e.target.checked)} />{t("항목별로 각각 압축")}</label>
      <div className="unlock">
        <label>{t("암호 (선택)")}<input ref={passwordField} type={generated ? "text" : "password"} spellCheck={false} autoComplete="new-password"
          value={password} onChange={e => {
            setPassword(e.target.value);
            setGenerated(false);
            setNotice("");
          }} /></label>
        <div className="password-actions">
          <Button type="button" onClick={generatePassword}>{t("무작위 암호 생성")}</Button>
          {generated && <Button type="button" onClick={copyPassword}>{t("암호 복사")}</Button>}
        </div>
        {notice && <p role="status">{shortcut(t(notice))}</p>}
        <label>{t("암호 확인")}<input type="password" autoComplete="new-password"
          value={confirmation} onChange={e => setConfirmation(e.target.value)}
          aria-invalid={Boolean(confirmation && mismatch)} /></label>
        {confirmation && mismatch && <p role="alert">{t("두 암호가 달라요.")}</p>}
        <p>{t("AES-256으로 파일 내용을 보호해요. 파일 이름은 보여요.")}</p>
        {unsupportedSplit && <p role="alert">{t("암호 분할 압축은 7Z를 선택해 주세요.")}</p>}
      </div>
      <label className="verify-option"><input type="checkbox" checked={verifyAfter} onChange={event => setVerifyAfter(event.target.checked)} />{t("생성 후 무결성 검사")}</label>
    </details>
    <div className="modal-foot">
      <span>{items(count)}</span>
      <Button variant="default" disabled={!count || mismatch || unsupportedSplit}
        onClick={() => onSave(protectedArchive ? password : undefined, verifyAfter, build)}>{t("저장 위치 선택")}</Button>
    </div>
  </>;
}
