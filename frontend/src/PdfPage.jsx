import { t } from "./language.js";
import React, { useEffect, useRef, useState } from "react";
import { getDocument, GlobalWorkerOptions } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button } from "./ui.jsx";

GlobalWorkerOptions.workerSrc = workerUrl;
const assets = import.meta.env.DEV
  ? "/node_modules/pdfjs-dist/"
  : "/pdf-assets/";
export default function PdfPage({ data, onError }) {
  const canvas = useRef(null),
    viewport = useRef(null);
  const [doc, setDoc] = useState(null),
    [page, setPage] = useState(1),
    [width, setWidth] = useState(0);
  useEffect(() => {
    let active = true;
    const task = getDocument({
      data,
      cMapUrl: assets + "cmaps/",
      cMapPacked: true,
      standardFontDataUrl: assets + "standard_fonts/",
      wasmUrl: assets + "wasm/",
      iccUrl: assets + "iccs/",
      enableXfa: false,
      maxImageSize: 32000000,
    });
    task.promise
      .then((d) => {
        if (active) setDoc(d);
      })
      .catch(() => {
        if (active)
          onError(t("PDF를 열 수 없어요. 암호 또는 파일 상태를 확인해 주세요."));
      });
    return () => {
      active = false;
      task.destroy().catch(() => {});
    };
  }, [data, onError]);
  useEffect(() => {
    const observer = new ResizeObserver(([r]) =>
      setWidth(Math.floor(r.contentRect.width)),
    );
    observer.observe(viewport.current);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (!doc || !width) return;
    let active = true,
      render;
    (async () => {
      const pdfPage = await doc.getPage(page);
      if (!active) return;
      const base = pdfPage.getViewport({ scale: 1 });
      const view = pdfPage.getViewport({
        scale: Math.min(width / base.width, 4096 / base.height, 2),
      });
      const ratio = Math.min(devicePixelRatio, 2);
      const el = canvas.current;
      el.width = Math.ceil(view.width * ratio);
      el.height = Math.ceil(view.height * ratio);
      el.style.width = view.width + "px";
      el.style.height = view.height + "px";
      render = pdfPage.render({
        canvas: el,
        viewport: view,
        transform: [ratio, 0, 0, ratio, 0, 0],
      });
      await render.promise;
    })().catch(() => {
      if (active) onError(t("이 PDF 페이지를 표시할 수 없어요."));
    });
    return () => {
      active = false;
      render?.cancel();
    };
  }, [doc, page, width, onError]);
  return (
    <>
      {doc && (
        <div className="pdf-pages">
          <Button
            variant="ghost"
            size="icon"
            aria-label={t("이전 페이지")}
            disabled={page === 1}
            onClick={() => setPage(page - 1)}
          >
            <ChevronLeft />
          </Button>
          <span>
            {page} / {doc.numPages}
          </span>
          <Button
            variant="ghost"
            size="icon"
            aria-label={t("다음 페이지")}
            disabled={page === doc.numPages}
            onClick={() => setPage(page + 1)}
          >
            <ChevronRight />
          </Button>
        </div>
      )}
      <div className="pdf-page" ref={viewport}>
        <canvas ref={canvas} aria-label={t("{n}페이지").replace("{n}", page)} />
      </div>
    </>
  );
}
