import { t, items, language, locale, preference } from "./language.js";
import CreateOptions from "./CreateOptions.jsx";
import Settings from "./Settings.jsx";
import { initialFolder, jobOptions, loadPreferences } from "./preferences.js";
import About from "./About.jsx";
import brandIcon from "../../package/Assets/Square44x44Logo.png";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  ArchiveRestore,
  FolderOpen,
  FilePlus2,
  House,
  Download,
  FileText,
  History,
  Star,
  ChevronLeft,
  ChevronRight,
  ArrowUp,
  Folder,
  Search,
  Minus,
  Square,
  X,
  List,
  Database,
  Plus,
  Trash2,
} from "lucide-react";
import { Button, Modal } from "./ui.jsx";
import FileList, { basename, bytes, rowId, fileKind } from "./FileList.jsx";
import DocumentMenu from "./DocumentMenu.jsx";
import Preview from "./Preview.jsx";
import "./style.css";

const getPlaces = () => [
  ["home", t("작업 홈"), House],
  ["downloads", t("다운로드"), Download],
  ["documents", t("문서"), FileText],
  ["recent", t("최근 압축"), History],
  ["favorites", t("즐겨찾기"), Star],
];
const empty = { rows: [], path: "", member: "", archive: false };
const win = getCurrentWindow();
function read(key) {
  try {
    return JSON.parse(localStorage.getItem(key) || "[]");
  } catch {
    return [];
  }
}
function keep(key, data) {
  localStorage.setItem(key, JSON.stringify(data));
  return data;
}
function IconButton({ icon: Icon, label, variant = "ghost", ...props }) {
  return (
    <Button
      size="icon"
      variant={variant}
      aria-label={label}
      title={label}
      {...props}
    >
      <Icon />
    </Button>
  );
}

function App() {
  const [chosen, setChosen] = useState(preference);
  const [prefs, setPrefs] = useState(loadPreferences);
  function updatePreferences(patch) {
    try { setPrefs(keep("preferences", { ...prefs, ...patch })); }
    catch { setError(t("설정 저장 실패")); }
  }
  const places = getPlaces();
  const changingLanguage = useRef(false);
  async function chooseLanguage(code) {
    if (changingLanguage.current) return;
    changingLanguage.current = true;
    try {
      const selected = await language(code);
      setChosen(selected);
      if (collection) setPath(getPlaces().find(([k]) => k === where.place)[1]);
      setNotice("");
    } catch {
      setError(t("설정 저장 실패"));
    } finally {
      changingLanguage.current = false;
    }
  }
  const [listing, setListing] = useState(empty),
    [where, setWhere] = useState({ place: "home" }),
    [path, setPath] = useState(""),
    [query, setQuery] = useState(""),
    [sort, setSort] = useState({ key: "name", asc: true });
  const [selection, setSelection] = useState(new Set()),
    [busy, setBusy] = useState(false),
    [cancelling, setCancelling] = useState(false),
    [loading, setLoading] = useState(true),
    [progress, setProgress] = useState(null),
    [jobLabel, setJobLabel] = useState(""),
    [error, setError] = useState(""),
    [notice, setNotice] = useState("");
  const [dialog, setDialog] = useState(null),
    [draft, setDraft] = useState([]),
    [recent, setRecent] = useState(() => read("recent")),
    [favorites, setFavorites] = useState(() => read("favorites"));
  const nav = useRef({ entries: [], at: -1 }),
    request = useRef(0),
    job = useRef(false),
    search = useRef(null),
    address = useRef(null),
    live = useRef({});
  const collection = ["recent", "favorites"].includes(where.place),
    currentLabel = places.find(([k]) => k === where.place)?.[1];
  const raw = collection
    ? where.place === "recent"
      ? recent
      : favorites
    : listing.rows;
  const rows = useMemo(
    () =>
      raw
        .filter((r) =>
          r.name.toLocaleLowerCase().includes(query.toLocaleLowerCase()),
        )
        .sort((a, b) => {
          if (a.directory !== b.directory) return a.directory ? -1 : 1;
          const left = sort.key === "kind" ? fileKind(a) : a[sort.key],
            right = sort.key === "kind" ? fileKind(b) : b[sort.key];
          const n =
            typeof left === "number" || typeof right === "number"
              ? (left ?? -1) - (right ?? -1)
              : String(left ?? "").localeCompare(String(right ?? ""), locale, {
                  numeric: true,
                });
          return sort.asc ? n : -n;
        }),
    [raw, query, sort, locale],
  );
  const selected = rows.filter((r) => selection.has(rowId(r))),
    picked = selected.length === 1 ? selected[0] : null;
  const archive = listing.archive && !collection;
  const preview = archive && picked?.ordinal != null ? picked : null;
  const title = archive ? basename(listing.path) : currentLabel || (listing.path && basename(listing.path)) || t("작업 홈");
  useEffect(() => {
    document.title = title + " — ZipLit";
    win.setTitle(document.title).catch(e => setError(String(e)));
  }, [title]);
  const opening = useRef(new Set());
  async function openMember(row, password) {
    if (!row.external) {
      return extract([row.target]);
    }
    const key = JSON.stringify([listing.path, row.ordinal]);
    if (opening.current.has(key)) return;
    opening.current.add(key);
    try {
      const result = await invoke("open_entry", {source: listing.path, member: row.target, ordinal: row.ordinal, password});
      if (result === "extractOnly") await extract([row.target]);
    } catch (e) {
      if (e !== "ZIP_PASSWORD_REQUIRED" && e !== "ZIP_PASSWORD_INVALID") throw e;
      setDialog({ type: "unlock", source: row.name, external: true,
        invalid: e === "ZIP_PASSWORD_INVALID", submit: report(pass => openMember(row, pass)) });
    } finally {
      opening.current.delete(key);
    }
  }
  const canExtract = (archive && !selection.has(null)) || picked?.archive;
  function remember(entry) {
    if (!loadPreferences().recent) return;
    setRecent((old) =>
      keep(
        "recent",
        [entry, ...old.filter((i) => i.target !== entry.target)].slice(0, 60),
      ),
    );
  }
  async function navigate(dest, { at = null, refresh = false, highlight, password } = {}) {
    const id = ++request.current;
    setLoading(true);
    setError("");
    setNotice("");
    try {
      const virtual = ["recent", "favorites"].includes(dest.place);
      const next = virtual
        ? empty
        : await invoke("browse", {
            path: dest.path || null,
            place: dest.place || null,
            member: dest.member || "",
            refresh: refresh || (!dest.member && !(archive && dest.path === listing.path && dest.member === "")),
            password,
          });
      if (id !== request.current) return;
      if (at !== null) nav.current.at = at;
      else if (!refresh) {
        const h = nav.current;
        h.entries.splice(h.at + 1);
        h.entries.push(dest);
        h.at = h.entries.length - 1;
      }
      setWhere(dest);
      setListing(next);
      setPath(
        virtual
          ? places.find(([k]) => k === dest.place)[1]
          : next.path + (next.member ? " / " + next.member : ""),
      );
      setQuery("");
      setSelection(new Set(highlight ? [highlight] : []));
      if (next.archive && !next.member) {
        const r = dest.entry;
        remember({
          target: next.path,
          name: basename(next.path),
          archive: true,
          directory: false,
          size: r?.size ?? null,
          modified: r?.modified ?? null,
        });
      }
    } catch (e) {
      if (id !== request.current) return;
      if (e === "ZIP_PASSWORD_REQUIRED" || e === "ZIP_PASSWORD_INVALID") {
        setDialog({ type: "unlock", source: dest.path, browse: true,
          invalid: e === "ZIP_PASSWORD_INVALID",
          submit: pass => navigate(dest, { at, refresh, highlight, password: pass }) });
      } else setError(String(e));
    } finally {
      if (id === request.current) setLoading(false);
    }
  }
  function back(delta) {
    const i = nav.current.at + delta;
    if (i >= 0 && i < nav.current.entries.length)
      navigate(nav.current.entries[i], { at: i });
  }
  function up() {
    if (collection) return;
    if (listing.member) {
      return navigate({
        path: listing.path,
        member: listing.member.replace(/\/?[^/]+\/?$/, "").replace(/\/$/, ""),
      }, { highlight: listing.member });
    }
    if (listing.parent) return navigate({ path: listing.parent }, { highlight: listing.path });
  }
  function activate(r) {
    if (archive && r.directory)
      navigate({ path: listing.path, member: r.target });
    else if (!archive && (r.archive || r.directory))
      navigate({ path: r.target, entry: r });
    else if (archive) return openMember(r);
  }
  async function pickArchive() {
    const p = await open({
      multiple: false,
      filters: [
        {
          name: t("압축 파일"),
          extensions: await invoke("archive_extensions"),
        },
        { name: t("모든 파일"), extensions: ["*"] },
      ],
    });
    if (p) navigate({ path: p });
  }
  function favorite() {
    const target =
      picked && !archive
        ? picked
        : listing.path
          ? {
              name: basename(listing.path),
              target: listing.path,
              directory: !archive,
              archive,
            }
          : null;
    if (!target) return;
    setFavorites((old) =>
      keep(
        "favorites",
        old.some((r) => r.target === target.target)
          ? old.filter((r) => r.target !== target.target)
          : [target, ...old],
      ),
    );
    setNotice(t("즐겨찾기를 변경했어요."));
  }
  async function work(kind, source, destination, items, password) {
    if (!destination || job.current) return;
    job.current = true;
    setBusy(true);
    setJobLabel(kind === "create" ? t("압축 중") : t("압축 푸는 중"));
    setNotice("");
    setError("");
    setProgress({ files: 0, bytes: 0, percent: 0 });
    setDialog(null);
    try {
      const result = await invoke("perform_job", {
        kind,
        source,
        destination,
        items,
        options: { ...jobOptions(prefs), password },
      });
      setProgress(current => ({ ...current, percent: 100 }));
      await Promise.all([
        kind === "extract" && archive ? null : navigate(where, { refresh: true }),
        new Promise(resolve => setTimeout(resolve, 200)),
      ]);
      setNotice(t("100% 완료 · ") + result);
    } catch (e) {
      if (kind === "extract" && (e === "ZIP_PASSWORD_REQUIRED" || e === "ZIP_PASSWORD_INVALID")) {
        setDialog({ type: "unlock", source, destination, items, invalid: e === "ZIP_PASSWORD_INVALID" });
      } else {
        setError(String(e));
      }
    } finally {
      job.current = false;
      setCancelling(false);
      setBusy(false);
      setProgress(null);
    }
  }
  async function cancelJob() {
    if (!job.current || cancelling || progress?.percent === 100) return;
    setCancelling(true);
    try { await invoke("cancel_job"); }
    catch (error) { setCancelling(false); throw error; }
  }
  async function extract(members) {
    const source = archive ? listing.path : picked?.target;
    if (!source || job.current) return;
    const dir = await open({
      directory: true,
      defaultPath: initialFolder(source, prefs.folder),
      title: t("압축을 풀 위치 선택"),
    });
    if (dir && prefs.folder === "last") {
      try { localStorage.setItem("lastFolder", dir); }
      catch { setError(t("설정 저장 실패")); }
    }
    if (dir)
      await work(
        "extract",
        source,
        dir,
        archive ? (members ?? selected.map((r) => r.target)) : [],
      );
  }
  function newArchive(items) {
    if (job.current) return;
    setDraft(items ?? (!archive ? selected.map((r) => r.target) : []));
    setDialog("create");
  }
  async function addInputs(directory) {
    const paths = await open({
      directory,
      multiple: true,
      title: directory ? t("폴더 추가") : t("파일 추가"),
    });
    if (paths) setDraft((old) => [...new Set([...old, ...[].concat(paths)])]);
  }
  async function create(password) {
    const p = await save({
      defaultPath:
        (basename(draft[0]).replace(/\.[^.]+$/, "") || t("새 압축")) + ".zip",
      filters: [{ name: "ZIP", extensions: ["zip"] }],
    });
    if (p) await work("create", null, p, draft, password);
  }
  function select(id, add) {
    setSelection((prev) => {
      const next = add && id !== null ? new Set(prev) : new Set();
      next.delete(null);
      if (add && next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }
  function selectAll() {
    setSelection(new Set(rows.map(rowId)));
  }
  function report(fn) {
    return (...args) =>
      Promise.resolve()
        .then(() => fn(...args))
        .catch((e) => setError(String(e)));
  }
  live.current = {
    drop: async (paths) => {
      if (!paths.length || job.current || dialog) return;
      if (paths.length === 1) {
        try {
          const p = paths[0];
          if (
            await invoke("drop_opens", {
              path: p,
              home: where.place === "home",
            })
          ) {
            await navigate({ path: p });
            return;
          }
        } catch (e) {
          setError(String(e));
          return;
        }
      }
      newArchive(paths);
    },
    key: (e) => {
      if (dialog || error || e.defaultPrevented || e.target.closest?.('[role="menu"], [role="menubar"]')) return;
      if (e.ctrlKey && e.key === "," && !job.current) {
        e.preventDefault();
        setDialog("settings");
        return;
      }
      if (e.key === "Escape" && preview && !job.current) {
        setSelection(new Set());
        document.querySelector('[role="listbox"]')?.focus();
        return;
      }
      if (e.key === "Escape" && job.current) {
        e.preventDefault();
        report(cancelJob)();
        return;
      }
      if (e.ctrlKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        address.current?.focus();
        address.current?.select();
        return;
      }
      if (
        e.key === "Backspace" &&
        document.activeElement?.getAttribute("role") === "listbox"
      ) {
        e.preventDefault();
        report(up)();
        return;
      }
      if (e.ctrlKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        search.current?.focus();
      } else if (e.ctrlKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        report(pickArchive)();
      } else if (e.altKey && e.key === "ArrowUp") {
        e.preventDefault();
        report(up)();
      } else if (e.key === "F5") {
        e.preventDefault();
        navigate(where, { refresh: true });
      }
    },
  };
  useEffect(() => {
    let mounted = true;
    const stops = [];
    function subscribe(p) {
      p.then((stop) => (mounted ? stops.push(stop) : stop())).catch((e) =>
        setError(String(e)),
      );
    }
    invoke("initial_path")
      .then((p) => {
        if (mounted) navigate(p ? { path: p } : { place: "home" });
      })
      .catch((e) => setError(String(e)));
    subscribe(listen("archive-progress", (e) => setProgress(e.payload)));
    subscribe(
      listen("job-active", () =>
        setNotice(t("작업이 끝나거나 취소된 뒤 창을 닫을 수 있어요.")),
      ),
    );
    subscribe(
      getCurrentWebview().onDragDropEvent((e) => {
        if (e.payload.type === "drop") live.current.drop(e.payload.paths);
      }),
    );
    const key = (e) => live.current.key(e);
    // 메뉴와 대화상자의 자동 포커스도 마지막 입력 방식을 따르게 한다.
    const keyboard = () => document.documentElement.setAttribute("data-keyboard", "");
    const pointer = () => document.documentElement.removeAttribute("data-keyboard");
    window.addEventListener("keydown", keyboard, true);
    window.addEventListener("pointerdown", pointer, true);
    window.addEventListener("keydown", key);
    return () => {
      mounted = false;
      stops.forEach((f) => f());
      window.removeEventListener("keydown", keyboard, true);
      window.removeEventListener("pointerdown", pointer, true);
      window.removeEventListener("keydown", key);
    };
  }, []);
  const total = useMemo(
    () => rows.reduce((n, r) => n + (r.size || 0), 0),
    [rows],
  );
  const openFile = { label: t("압축 열기…"), shortcut: "Ctrl+O", run: report(pickArchive) };
  const makeZip = { label: t("새 압축…"), disabled: busy, run: () => newArchive() };
  const unpack = { label: t("압축 풀기…"), disabled: !canExtract || busy, run: report(() => extract()) };
  const findFile = { label: t("파일 찾기"), shortcut: "Ctrl+F", run: () => search.current?.focus() };
  const menus = [
    { key: "f", label: t("파일"), items: [openFile, makeZip, unpack, null, { label: t("창 닫기"), shortcut: "Alt+F4", run: report(() => win.close()) }] },
    { key: "e", label: t("편집"), items: [
      { label: t("모두 선택"), shortcut: "Ctrl+A", run: selectAll }, findFile,
      { label: t("즐겨찾기 전환"), disabled: !picked && !listing.path, run: favorite },
    ] },
    { key: "v", label: t("보기"), items: [
      { label: t("설정…"), shortcut: "Ctrl+,", disabled: busy, run: () => setDialog("settings") }, null,
      ...places.map(([key, label]) => ({ label, run: () => navigate({ place: key }) })), null,
      { label: t("위치 입력"), shortcut: "Ctrl+L", run: () => { address.current?.focus(); address.current?.select(); } },
      { label: t("새로 고침"), shortcut: "F5", run: () => navigate(where, { refresh: true }) },
    ] },
    {
      key: "h",
      label: t("도움말"),
      items: [
        { label: t("ZipLit 사용 방법"), run: () => setDialog("help") },
        null,
        { label: t("ZipLit에 대하여"), run: () => setDialog("about") },
      ],
    },
  ];
  return (
    <main className="window">
      <header
        className="titlebar"
        data-tauri-drag-region
        onDoubleClick={() => win.toggleMaximize()}
      >
        <div className="brand" data-tauri-drag-region>
          <img className="brand-icon" src={brandIcon} alt="" draggable={false} />
          <span className="doc-title" data-tauri-drag-region title={title}>{title}</span><span className="app-name" data-tauri-drag-region>— ZipLit</span>
        </div>
        <div
          className="win-controls"
          onDoubleClick={(e) => e.stopPropagation()}
        >
          {[
            [Minus, t("최소화"), () => win.minimize()],
            [Square, t("최대화 또는 복원"), () => win.toggleMaximize()],
            [X, t("닫기"), () => win.close()],
          ].map(([I, n, f]) => (
            <button key={n} aria-label={n} onClick={report(f)}>
              <I />
            </button>
          ))}
        </div>
      </header>
      <DocumentMenu groups={menus} disabled={Boolean(dialog || error)} />
      <section className="commandbar" aria-label={t("압축 명령")}>
        {[[FolderOpen, t("열기"), openFile], [ArchiveRestore, t("풀기"), unpack], [FilePlus2, t("새 압축"), makeZip]].map(([Icon, label, item]) =>
          <Button key={label} variant="ghost" disabled={item.disabled} onClick={item.run} title={item.label}><Icon />{label}</Button>
        )}
        <label className="field search"><Search />
          <input aria-label={t("파일 검색")} ref={search} placeholder={t("찾기 (Ctrl+F)")} value={query} onChange={e => setQuery(e.target.value)} />
        </label>
      </section>
      <div className="body">
        <article>
          <div className="pathbar">
            <IconButton
              icon={ChevronLeft}
              label={t("뒤로")}
              disabled={nav.current.at < 1}
              onClick={() => back(-1)}
            />
            <IconButton
              icon={ChevronRight}
              label={t("앞으로")}
              disabled={nav.current.at >= nav.current.entries.length - 1}
              onClick={() => back(1)}
            />
            <IconButton
              icon={ArrowUp}
              label={t("상위 폴더")}
              disabled={collection || !(listing.member || listing.parent)}
              onClick={report(up)}
            />
            <form
              className="field path"
              onSubmit={(e) => {
                e.preventDefault();
                if (path.trim()) navigate({ path: path.trim() });
              }}
            >
              <Folder />
              <input
                aria-label={t("현재 경로")}
                ref={address}
                value={path}
                onFocus={(e) => e.target.select()}
                onChange={(e) => setPath(e.target.value)}
              />
            </form>

          </div>
          <div className={"file-workspace" + (preview ? " with-preview" : "")}>
          <FileList
            parentAction={!collection && where.place !== "home" && !query && (listing.member || listing.parent)
              ? (archive && !listing.member ? "exit" : "up")
              : null}
            onUp={report(up)}
            {...{
              rows,
              selected: selection,
              select,
              setSelection,
              activate: report(activate),
              sort,
              archive,
              loading,
            }}
            locationKey={
              listing.path +
              "|" +
              listing.member +
              "|" +
              where.place +
              "|" +
              query
            }
            onSort={(key) =>
              setSort((s) => ({ key, asc: s.key === key ? !s.asc : true }))
            }
            emptyIcon={query ? Search : where.place === "recent" ? History :
              where.place === "favorites" ? Star : where.place === "home" ? Download : Folder}
            empty={
              query
                ? t("검색 결과가 없어요.")
                : collection
                  ? where.place === "recent"
                    ? t("아직 연 압축 파일이 없어요.")
                    : t("등록한 즐겨찾기가 없어요.")
                  : where.place === "home"
                    ? t("다운로드에 압축 파일이 없어요.")
                    : t("표시할 항목이 없어요.")
            }
          />
          {preview && <Preview key={JSON.stringify([listing.path,preview.ordinal])} source={listing.path} row={preview}
            onClose={() => {setSelection(new Set()); document.querySelector('[role="listbox"]')?.focus();}}
            onExtract={report(() => extract([preview.target]))}
            onUnlock={(submit, invalid) => setDialog({ type: "unlock", source: preview.name, submit, invalid })}
            onOpen={report(() => openMember(preview))} />}
          </div>
        </article>
      </div>
      <footer>
        {!busy && <>
        <List />
        {archive && <><span>{listing.path.split(".").pop().toUpperCase()}</span><i /></>}
        <span>{items(rows.length)}</span>
        <i />
        <span>
          {selected.length ? selected.length + t("개 선택") : t("선택 안 함")}
        </span>
        </>}
        <span className="message" role="status" title={notice}>
          {busy
            ? (cancelling ? t("취소하는 중…") : jobLabel)
            : notice}
        </span>
        {busy && <>
          <span className="processed">{items(progress?.files ?? 0)} · {bytes(progress?.bytes ?? 0)}</span>
          <progress aria-label={jobLabel} max={100} value={progress?.percent ?? 0} />
          <span className="percentage">{progress?.percent ?? 0}%</span>
          <Button disabled={cancelling || progress?.percent === 100} onClick={report(cancelJob)}>{t("취소")}</Button>
        </>}
        {!busy && <span className="total">
          <Database />
          {t("전체")} {bytes(total)}
        </span>}
      </footer>
      {error && (
        <Modal title={t("작업을 마치지 못했어요")} onClose={() => setError("")}>
          <p>{error}</p>
          <Button variant="default" onClick={() => setError("")}>
            {t("확인")}
          </Button>
        </Modal>
      )}
      {dialog?.type === "unlock" && !error && (
        <Modal title={t("압축 파일 암호 입력")} onClose={() => setDialog(null)}>
          <form className="unlock" autoComplete="off" onSubmit={event => {
            event.preventDefault();
            const field = event.currentTarget.elements.namedItem("zip-password");
            const password = field.value;
            field.value = "";
            if (dialog.submit) {
              setDialog(null);
              dialog.submit(password);
            } else work("extract", dialog.source, dialog.destination, dialog.items, password);
          }}>
            <p dir="auto">{basename(dialog.source)}</p>
            {dialog.external && <p>{t("기본 앱으로 열면 암호가 풀린 임시 복사본이 만들어져요.")}</p>}
            <input type="password" id="zip-password" required autoFocus autoComplete="off"
              aria-label={t("압축 파일 암호 입력")} aria-invalid={dialog.invalid} />
            {dialog.invalid && <p role="alert">{t("암호가 맞지 않아요. 다시 입력해 주세요.")}</p>}
            <div className="modal-foot">
              <Button type="button" onClick={() => setDialog(null)}>{t("취소")}</Button>
              <Button type="submit" variant="default">{dialog.external ? t("기본 앱에서 열기") : dialog.browse ? t("열기") : dialog.submit ? t("미리보기") : t("풀기")}</Button>
            </div>
          </form>
        </Modal>
      )}
      {dialog === "settings" && !error && (
        <Settings value={prefs} update={updatePreferences} chosen={chosen}
          chooseLanguage={chooseLanguage} onClose={() => setDialog(null)} />
      )}
      {dialog === "about" && !error && (
        <About onClose={() => setDialog(null)} />
      )}
      {dialog === "help" && !error && (
        <Modal title={t("ZipLit 사용 방법")} onClose={() => setDialog(null)}>
          <p>
            {t("압축 파일을 열거나 파일과 폴더를 끌어다 놓아 새 ZIP을 만들어요.")}{" "}
            {t("목록에서 Ctrl 또는 Shift로 여러 항목을 선택할 수 있어요.")}
          </p>
          <dl className="shortcuts">
            {[[t("파일 검색"), "Ctrl+F"], [t("압축 열기"), "Ctrl+O"],
              [t("상위 폴더"), "Alt+↑"], [t("설정"), "Ctrl+,"]].map(([name, keys]) => (
              <div key={keys}><dt>{name}</dt><dd><kbd>{keys}</kbd></dd></div>
            ))}
          </dl>
        </Modal>
      )}
      {dialog === "create" && !error && (
        <Modal title={t("새 ZIP 만들기")} onClose={() => setDialog(null)}>
          <div className="draft-actions">
            <Button onClick={report(() => addInputs(false))}>
              <Plus />
              {t("파일 추가")}
            </Button>
            <Button onClick={report(() => addInputs(true))}>
              <Folder />
              {t("폴더 추가")}
            </Button>
          </div>
          {!draft.length && <p className="draft-empty">
            <FilePlus2 aria-hidden="true" />{t("압축할 파일이나 폴더를 추가해 주세요.")}
          </p>}
          <ul className="draft">
            {draft.map((p) => (
              <li key={p}>
                <span title={p}>{basename(p)}</span>
                <IconButton
                  icon={Trash2}
                  variant="ghost"
                  label={t("목록에서 제거")}
                  onClick={() => setDraft((old) => old.filter((x) => x !== p))}
                />
              </li>
            ))}
          </ul>
          <CreateOptions count={draft.length} onSave={report(create)} />
        </Modal>
      )}
    </main>
  );
}
language().catch(() => { document.documentElement.lang = "en"; }).then(() => createRoot(document.getElementById("root")).render(<App />));
