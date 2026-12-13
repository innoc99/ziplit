import { t } from "./language.js";
import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { version } from "../../tauri.conf.json";
import icon from "../../package/Assets/Square150x150Logo.png";
import license from "../../LICENSE?raw";
import shadcn from "./components/ui/LICENSE.md?raw";
import { Button, Modal } from "./ui.jsx";

function formatBuild(seconds) {
  if (!seconds || !Number.isFinite(Number(seconds))) return t("확인할 수 없음");
  const kst = new Date(Number(seconds) * 1000).toLocaleString("sv-SE", {
    timeZone: "Asia/Seoul",
  });
  return kst + " KST";
}

export function AboutContent({ onClose }) {
  const [builtAt, setBuiltAt] = useState(t("확인 중…"));
  const [showLicense, setShowLicense] = useState(false);
  useEffect(() => {
    invoke("build_timestamp").then(formatBuild).then(setBuiltAt)
      .catch(() => setBuiltAt(t("확인할 수 없음")));
  }, []);

  return (
    <>
      {showLicense ? (
        <section className="license-text" tabIndex={0} aria-label={t("라이선스 원문")}>
          <h3>ZipLit · AgentLit</h3>
          <pre lang="en">{license}</pre>
          <h3>shadcn/ui</h3>
          <pre lang="en">{shadcn}</pre>
        </section>
      ) : (
        <>
          <div className="about-brand">
            <img src={icon} alt="" width="64" height="64" />
            <div>
              <strong>ZipLit</strong>
              <p>{t("버전")} {version}</p>
            </div>
          </div>
          <dl className="about-info">
            <dt>{t("제작사")}</dt><dd>AgentLit</dd>
            <dt>{t("빌드 일시")}</dt><dd>{builtAt}</dd>
            <dt>{t("라이선스")}</dt><dd>MIT</dd>
          </dl>
        </>
      )}
      <div className="modal-foot about-actions">
        <Button variant="ghost" onClick={() => setShowLicense(!showLicense)}>
          {showLicense ? t("제품 정보") : t("라이선스 보기")}
        </Button>
        {onClose && <Button variant="default" onClick={onClose}>{t("확인")}</Button>}
      </div>
    </>
  );
}
export default function About({ onClose }) {
  return <Modal title={t("ZipLit에 대하여")} onClose={onClose}>
    <AboutContent onClose={onClose} />
  </Modal>;
}
