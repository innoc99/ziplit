import { t } from "./language.js";
import React, { lazy, Suspense, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArchiveRestore, ExternalLink, PanelRight, X } from "lucide-react";
import { Button } from "./ui.jsx";

const PdfPage = lazy(() => import("./PdfPage.jsx"));
let nextRequest = 0;

function decode(bytes) {
  if (bytes[0] === 255 && bytes[1] === 254)
    return new TextDecoder("utf-16le").decode(bytes);
  if (bytes[0] === 254 && bytes[1] === 255)
    return new TextDecoder("utf-16be").decode(bytes);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes, {
      stream: true,
    });
  } catch {
    return new TextDecoder("euc-kr").decode(bytes);
  }
}

export default function Preview({ source, row, onOpen, onExtract, onClose, onUnlock }) {
  const [result, setResult] = useState(null);
  const [error, setError] = useState("");
  const [locked, setLocked] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const secret = useRef();
  function unlock(password) {
    secret.current = password;
    setLocked(false);
    setError("");
    setAttempt(n => n + 1);
  }
  const supported = ["image", "text", "pdf"].includes(row.view);
  useEffect(() => {
    if (!supported) return;
    const request = ++nextRequest;
    let active = true,
      pending = false,
      url;
    const timer = setTimeout(async () => {
      pending = true;
      try {
        const password = secret.current;
        secret.current = undefined;
        const raw = await invoke("preview_entry", {
          source,
          member: row.target,
          ordinal: row.ordinal,
          request, password,
        });
        if (!active) return;
        const data = new Uint8Array(raw);
        if (row.view === "image") {
          const ext = row.name.split(".").pop().toLowerCase();
          url = URL.createObjectURL(
            new Blob([data], {
              type: "image/" + ({ jpg: "jpeg", ico: "x-icon" }[ext] ?? ext),
            }),
          );
          setResult({ url });
        } else if (row.view === "text")
          setResult({ text: decode(data), truncated: row.size == null ? data.length === 256 * 1024 : data.length < row.size });
        else setResult({ data });
      } catch (e) {
        if (!active) return;
        if (e === "ZIP_PASSWORD_REQUIRED" || e === "ZIP_PASSWORD_INVALID") {
          setLocked(true);
          if (e === "ZIP_PASSWORD_INVALID") onUnlock(unlock, true);
        } else setError(String(e));
      } finally {
        pending = false;
      }
    }, 45);
    return () => {
      active = false;
      clearTimeout(timer);
      if (pending) invoke("cancel_preview", { request }).catch(() => {});
      if (url) URL.revokeObjectURL(url);
    };
  }, [source, row, supported, attempt]);

  return (
    <aside className="preview" aria-label={t("파일 미리보기")}>
      <div className="preview-head">
        <PanelRight size={14} /><span className="dock-label">{t("미리보기")}</span><strong title={row.name}>{row.name}</strong>
        {row.external ? (
          <Button
            size="icon"
            variant="ghost"
            aria-label={t("기본 앱에서 열기")}
            title={t("기본 앱에서 열기")}
            onClick={onOpen}
          >
            <ExternalLink />
          </Button>
        ) : (
          <Button className="preview-extract" onClick={onExtract} aria-label={t("이 파일만 압축 풀기")} title={t("이 파일만 압축 풀기")}>
            <ArchiveRestore aria-hidden="true" /><span>{t("이 파일만 압축 풀기")}</span>
          </Button>
        )}
        <Button
          size="icon"
          variant="ghost"
          aria-label={t("미리보기 닫기")}
          title={t("미리보기 닫기")}
          onClick={onClose}
        >
          <X />
        </Button>
      </div>
      {locked ? (
        <div className="preview-note">
          <Button onClick={() => onUnlock(unlock, false)}>{t("암호 입력 후 미리보기")}</Button>
        </div>
      ) : !supported || error || !result ? (
        <p className="preview-note" role="status">
          {error ||
            (!supported
              ? row.external
                ? t("이 파일은 기본 앱에서 열 수 있어요.")
                : t("이 파일은 압축을 푼 뒤 직접 열 수 있어요.")
              : t("파일을 읽는 중…"))}
        </p>
      ) : row.view === "image" ? (
        <img
          className="preview-image"
          src={result.url}
          alt={row.name}
          onError={() => setError(t("이미지를 읽을 수 없어요."))}
        />
      ) : row.view === "text" ? (
        <>
          {result.truncated && <small>{t("처음 256KB를 표시해요.")}</small>}
          <pre>{result.text}</pre>
        </>
      ) : (
        <Suspense fallback={<p className="preview-note">{t("PDF를 여는 중…")}</p>}>
          <PdfPage data={result.data} onError={setError} />
        </Suspense>
      )}
    </aside>
  );
}
