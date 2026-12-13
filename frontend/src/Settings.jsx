import React, { useState } from "react";
import { Settings2, SlidersHorizontal, Info } from "lucide-react";
import { t, names, locale } from "./language.js";
import { Modal, Button } from "./ui.jsx";
import { AboutContent } from "./About.jsx";
import { SettingGroup, Choice, Switch, Steps } from "./SettingControls.jsx";
import { custom, preset } from "./preferences.js";
import "./settings.css";

export default function Settings({ value: p, update, chosen, chooseLanguage, colorMode, changeColorMode, savingColorMode, includeMac, changeMac, onClose }) {
  const [page, setPage] = useState(0);
  const pages = [[t("기본 설정"), Settings2], [t("고급 설정"), SlidersHorizontal], [t("제품 정보"), Info]];
  const descriptions = [t("한 번에 한 작업만 처리해요."), t("PC 부하에 맞춰 병렬 작업 수를 조절해요."), t("최대 4개까지 병렬로 처리해요.")];
  const toggle = (key, label) =>
    <Switch label={t(label)} value={p[key]} onChange={v => update({ [key]: v })} />;
  const limit = (key, label, values, unit) =>
    <Choice label={t(label)} value={p[key] ? "v"+p[key] : "auto"}
      options={Object.fromEntries([["auto", t("자동")], ...values.map(v => ["v"+v, v+unit])])}
      onChange={v => update({ [key]: v === "auto" ? 0 : Number(v.slice(1)) })} />;
  return <Modal title={t("설정")} className="preferences" onClose={onClose}>
    <div className="pref-layout">
      <nav aria-label={t("설정")}>
        {pages.map(([name, Icon], i) =>
          <button key={i} aria-pressed={page === i} onClick={() => setPage(i)}>
            <Icon size={21} />{name}
          </button>)}
      </nav>
      <div className="pref-pane" key={page}>
        <h3>{pages[page][0]}</h3>
        {page === 0 && <>
          <SettingGroup title={t("일반")}>
            <Choice label={locale === "en" ? "Language" : t("언어") + " / Language"}
              value={chosen} options={{ auto: t("자동"), ...names }} onChange={chooseLanguage} />
            <Choice label={t("테마")} value={colorMode} onChange={changeColorMode} disabled={savingColorMode}
              options={{ system: t("기본 설정 따르기"), light: t("라이트"), dark: t("다크") }} />
            {toggle("recent", "최근 압축 파일 기록")}
          </SettingGroup>
          <SettingGroup title={t("압축 및 풀기")}>
            <Choice label={t("ZIP 압축 방식")} value={p.stored ? "stored" : "fast"}
              options={{ fast: t("빠른 압축"), stored: t("압축 안 함") }}
              onChange={v => update({ stored: v === "stored" })} />
            <Choice label={t("기본 풀기 위치")} value={p.folder}
              options={{ source: t("원본 폴더"), last: t("마지막 선택 폴더"), system: t("시스템 기본값") }}
              onChange={folder => update({ folder })} />
            {toggle("reveal", "풀기 완료 후 폴더 열기")}
            <Switch label={t("__MACOSX 폴더 표시 및 압축 풀기")} value={includeMac} onChange={changeMac} />
          </SettingGroup>
          <SettingGroup title={t("성능")}>
            <Steps label={t("작업 모드")} value={p.level} labels={[t("저부하"), t("균형"), t("고성능")]}
              override={custom(p) && t("사용자 지정")}
              description={custom(p) ? t("모드를 선택하면 고급 설정이 초기화돼요.") : descriptions[p.level]}
              onChange={level => update(preset(level))} />
          </SettingGroup>
        </>}
        {page === 1 && <>
          <SettingGroup title={t("병렬 처리")}>
            {limit("threads", "최대 스레드 수", [1,2,3,4], "")}
            {toggle("cpu", "CPU 부하에 따라 조절")}
            {toggle("io", "디스크 지연에 따라 조절")}
            {limit("buffer", "ZIP 입력 버퍼", [4,8,16], " MiB")}
          </SettingGroup>
          <p>{t("앱에서 큰 파일을 빠르게 압축하거나 작은 파일을 여러 개 풀 때 적용돼요.")}</p>
          <p>{t("입력 버퍼는 병렬 압축에만 사용하며 4 MiB마다 스레드 하나를 허용해요.")}</p>
          <Button onClick={() => update(preset(1))}>{t("균형 모드로 복원")}</Button>
        </>}
        {page === 2 && <AboutContent />}
      </div>
    </div>
  </Modal>;
}
