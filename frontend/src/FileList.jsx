import { mac, primary } from "./zipDrop.js";
import { t, locale } from "./language.js";
import { Thumbnail } from "./Thumbnail.jsx";
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Folder, File, FileText, Image, Sheet, ChevronUp, ChevronDown, FolderUp, LogOut } from "lucide-react";

export const basename = (p) => p.split(/[\\/]/).filter(Boolean).at(-1) || p;
export const rowId = (r) => r.ordinal == null ? r.target : JSON.stringify([r.ordinal, r.target]);
export function bytes(n) {
  if (n == null) return "—";
  let unit = 0;
  while (n >= 1024 && unit < 4) {
    n /= 1024;
    unit++;
  }
  return (
    n.toLocaleString(locale, { maximumFractionDigits: unit ? 1 : 0 }) +
    " " +
    ["B", "KB", "MB", "GB", "TB"][unit]
  );
}
export function fileKind(row) {
  if (row.directory) return t("파일 폴더");
  const ext = row.name.includes(".") ? row.name.split(".").pop().toUpperCase() : "";
  if (row.archive) return (ext || t("압축")) + t(" 압축 파일");
  if (row.view === "image") return ext + t(" 이미지");
  if (ext === "TXT") return t("텍스트 문서");
  return ext ? ext + t(" 파일") : t("파일");
}
export function FileIcon({ row }) {
  if (row.directory)
    return <Folder size={19} fill="#ffdb80" stroke="#c39232" />;
  if (!row.archive) {
    const extension = row.name.split(".").pop().toLowerCase();
    if (extension === "csv") return <Sheet size={16} className="sheet-icon" />;
    if (row.view === "pdf" || extension === "pdf") return <FileText size={16} className="pdf-icon" />;
    if (row.view === "image") return <Image size={16} className="image-icon" />;
    return row.view === "text" ? <FileText size={16} /> : <File size={16} />;
  }
  return (
    <span className="zip-icon">
      {(row.name.split(".").pop() || "ZIP").toUpperCase().slice(0, 3)}
    </span>
  );
}
export default function FileList({
  rows: files,
  parentAction,
  onUp,
  selected,
  select,
  setSelection,
  activate,
  dragOut,
  addToZip,
  onContext,
  grid,
  thumbnails,
  source,
  showPaths,
  sort,
  onSort,
  archive,
  loading,
  empty,
  emptyIcon: EmptyIcon,
  locationKey,
  viewport,
  restoredView,
}) {
  const rows = useMemo(() => parentAction
    ? [{ target: null, name: parentAction === "exit" ? t("압축 파일 밖으로") : t("상위 폴더"), navigation: parentAction }, ...files]
    : files, [files, parentAction]);
  const gesture = useRef(null), suppressClick = useRef(false);
  const anchor = useRef(), appliedView = useRef(null);
  const [cursor, setCursor] = useState();
  const listId = React.useId();
  const [top, setTop] = useState(0),
    [height, setHeight] = useState(500), [width, setWidth] = useState(500);
  const across = grid ? Math.max(1, Math.floor(width / 112)) : 1;
  const rowHeight = grid ? 88 : 30;
  useEffect(() => {
    const obs = new ResizeObserver(([e]) => {setHeight(e.contentRect.height); setWidth(e.contentRect.width);});
    obs.observe(viewport.current);
    return () => obs.disconnect();
  }, []);
  useLayoutEffect(() => {
    if (loading) return;
    const restored = rows.findIndex((row) => row.target !== null && selected.has(rowId(row)));
    const previousView = appliedView.current === restoredView ? null : restoredView;
    appliedView.current = restoredView;
    const list = viewport.current;
    list.scrollTop = previousView?.scrollTop ??
      (restored >= 0 ? Math.max(0, Math.floor(restored / across) * rowHeight - list.clientHeight / 2) : 0);
    setTop(list.scrollTop);
    if (previousView?.focus) list.focus({ preventScroll: true });
    anchor.current = restored >= 0 ? rowId(rows[restored]) : undefined;
    setCursor(anchor.current);
  }, [locationKey, grid, loading, restoredView]);
  const first = Math.min(rows.length, Math.max(0, Math.floor(top / rowHeight) - 2) * across);
  const end = Math.min(rows.length, (Math.ceil((top + height) / rowHeight) + 2) * across);
  const cursorIndex = useMemo(() => cursor === undefined ? -1 : rows.findIndex((row) => rowId(row) === cursor), [cursor, rows]);
  const activeIndex = cursorIndex >= 0 ? cursorIndex : 0;
  function choose(i, e = {}) {
    if (i < 0 || i >= rows.length) return;
    const id = rowId(rows[i]);
    setCursor(id);
    if (id !== null && e.shiftKey && anchor.current != null) {
      const a = rows.findIndex((r) => rowId(r) === anchor.current);
      if (a >= 0) {
        setSelection(
          new Set(
            rows.slice(Math.min(a, i), Math.max(a, i) + 1).map(rowId),
          ),
        );
        return;
      }
    }
    anchor.current = id;
    select(id, e.ctrlKey || e.metaKey);
  }
  function keyboard(e) {
    if (e.key === "ArrowUp" && (mac ? e.metaKey : e.altKey)) {
      e.preventDefault();
      onUp();
      return;
    }
    if (primary(e) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      setSelection(new Set(files.map(rowId)));
      return;
    }
    const i = activeIndex;
    if (e.key === "Enter" && rows[i]) {
      e.preventDefault();
      if (rows[i].navigation) onUp();
      else activate(rows[i]);
      return;
    }
    if ((e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) && rows[i] && !rows[i].navigation) {
      e.preventDefault();
      const rect = document.getElementById(listId + "-" + i)?.getBoundingClientRect();
      onContext(rows[i], rect?.left ?? 0, rect?.bottom ?? 0);
      return;
    }
    let next =
      e.key === "ArrowDown"
        ? Math.min(i + across, rows.length - 1)
        : e.key === "ArrowUp"
          ? Math.max(0, i - across)
          : grid && e.key === "ArrowRight" ? Math.min(i + 1, rows.length - 1)
          : grid && e.key === "ArrowLeft" ? Math.max(0, i - 1)
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? rows.length - 1
              : null;
    if (next == null || !rows[next]) return;
    e.preventDefault();
    if (next === cursorIndex && selected.has(rowId(rows[next])) && !e.shiftKey && !e.ctrlKey && !e.metaKey) return;
    choose(next, e);
    const y = Math.floor(next / across) * rowHeight,
      el = viewport.current;
    if (y < el.scrollTop) el.scrollTop = y;
    else if (y + rowHeight > el.scrollTop + height)
      el.scrollTop = y + rowHeight - height;
  }
  const columns = [
    ["name", t("이름")],
    ["kind", t("종류")],
    ["size", t("크기")],
    ...(archive ? [["packed", t("압축 크기")]] : []),
    ["modified", t("수정한 날짜")],
  ];
  return (
    <section
      className={"files " + (archive ? "inside " : "") + (grid ? "icon-view" : "")}
      aria-label={t("파일 목록")}
    >
      <div className="columns">
        {columns.map(([key, label]) => (
          <button
            className={"col-" + key}
            key={key}
            onClick={() => onSort(key)}
          >
            {label}
            {sort.key === key && (sort.asc ? <ChevronUp /> : <ChevronDown />)}
          </button>
        ))}
      </div>
      <div
        className="viewport"
        role="listbox"
        aria-label={t("파일")}
        aria-multiselectable
        aria-activedescendant={activeIndex >= first && activeIndex < end ? listId + "-" + activeIndex : undefined}
        tabIndex={0}
        ref={viewport}
        onContextMenu={e=>{if (!e.target.closest(".file-row")) {e.preventDefault();onContext(null,e.clientX,e.clientY);}}}
        onScroll={(e) => setTop(e.currentTarget.scrollTop)}
        onKeyDown={keyboard}
      >
        <div style={{ height: Math.ceil(rows.length / across) * rowHeight, position: "relative" }}>
          {rows.slice(first, end).map((r, offset) => {
            const i = first + offset;
            return (
              <div
                key={r.navigation ? "navigation" : "file:" + rowId(r)}
                role="option"
                id={listId + "-" + i}
                data-zip={addToZip && r.archive && !r.directory && /\.zip$/i.test(r.target) ? r.target : undefined}
                data-current={i === activeIndex || undefined}
                aria-label={r.navigation ? r.name : undefined}
                title={r.navigation ? r.name : undefined}
                aria-selected={selected.has(rowId(r))}
                className={"file-row " + (i % 2 ? "stripe" : "")}
                style={{ top: Math.floor(i / across) * rowHeight, height: rowHeight,
                  ...(grid ? {left:(i % across) * 100 / across + "%", width:100 / across + "%"} : {}) }}
                onContextMenu={e => {
                  if (r.navigation) return;
                  e.preventDefault();
                  onContext(r, e.clientX, e.clientY);
                }}
                onPointerDown={e => {
                  suppressClick.current = false;
                  gesture.current = null;
                  if ((!dragOut && !addToZip) || r.navigation || e.button !== 0 || e.pointerType !== "mouse") return;
                  gesture.current = { x: e.clientX, y: e.clientY, id: e.pointerId };
                  e.currentTarget.setPointerCapture(e.pointerId);
                }}
                onPointerMove={e => {
                  const g = gesture.current;
                  if (!g || g.id !== e.pointerId || !(e.buttons & 1) || Math.max(Math.abs(e.clientX-g.x), Math.abs(e.clientY-g.y)) < 5) return;
                  if (addToZip) {
                    g.dragging = true;
                    const row = document.elementFromPoint(e.clientX, e.clientY)?.closest("[data-zip]");
                    const target = row && viewport.current.contains(row) && row !== e.currentTarget ? row : null;
                    if (g.target !== target) {
                      g.target?.removeAttribute("data-adding");
                      g.target = target;
                      target?.setAttribute("data-adding", "");
                    }
                    return;
                  }
                  gesture.current = null;
                  suppressClick.current = true;
                  e.currentTarget.releasePointerCapture(e.pointerId);
                  const group = selected.has(rowId(r)) ? files.filter(f => selected.has(rowId(f))) : [r];
                  if (!selected.has(rowId(r))) choose(i);
                  dragOut(group.map(f => f.target));
                }}
                onPointerUp={e => {
                  const g = gesture.current;
                  gesture.current = null;
                  g?.target?.removeAttribute("data-adding");
                  if (!g?.dragging) return;
                  suppressClick.current = true;
                  const row = document.elementFromPoint(e.clientX, e.clientY)?.closest("[data-zip]");
                  if (!row || row !== g.target) return;
                  const group = selected.has(rowId(r)) ? files.filter(f => selected.has(rowId(f))) : [r];
                  addToZip?.(row.dataset.zip, group.map(f => f.target));
                }}
                onLostPointerCapture={() => {
                  gesture.current?.target?.removeAttribute("data-adding");
                  gesture.current = null;
                }}
                onClick={(e) => {
                  if (suppressClick.current) { suppressClick.current = false; return; }
                  viewport.current.focus();
                  if (r.navigation === "exit") {
                    if (e.detail < 2) onUp();
                  } else choose(i, e);
                }}
                onDoubleClick={() => {
                  if (r.navigation === "up") onUp();
                  else if (!r.navigation) activate(r);
                }}
              >
                {r.navigation ? (
                  <span className="file-name">
                    {r.navigation === "exit" ? <LogOut size={18} /> : <><FolderUp size={18} /><span>..</span></>}
                  </span>
                ) : <>
                <span className="file-name" title={showPaths ? r.target : r.name}>
                  {archive && thumbnails && r.view === "image" && r.size != null && r.size <= 4 * 1024 * 1024
                    ? <Thumbnail key={source+"|"+r.target} source={source} row={r}><FileIcon row={r} /></Thumbnail> : <FileIcon row={r} />}
                  <span>{showPaths ? r.target : r.name}</span>
                </span>
                <span className="col-kind">{fileKind(r)}</span>
                <span className="col-size">{bytes(r.size)}</span>
                {archive && (
                  <span className="col-packed">{bytes(r.packed)}</span>
                )}
                <span className="col-modified">{r.modified || "—"}</span>
                </>}
              </div>
            );
          })}
        </div>
        {!files.length && (
          <p className="empty" role="status">
            {!loading && EmptyIcon && <EmptyIcon aria-hidden="true" />}
            {loading ? t("목록을 읽는 중…") : empty}
          </p>
        )}
      </div>
    </section>
  );
}
