import { t, items, language, locale, names, preference } from "./language.js";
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
      setDialog(null);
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
  async function openMember(row) {
    if (!row.external) {
      return extract([row.target]);
    }
    const key = JSON.stringify([listing.path, row.ordinal]);
    if (opening.current.has(key)) return;
    opening.current.add(key);
    try {
      const result = await invoke("open_entry", {source: listing.path, member: row.target, ordinal: row.ordinal});
      if (result === "extractOnly") await extract([row.target]);
    } finally {
      opening.current.delete(key);
    }
  }
  const canExtract = (archive && !selection.has(null)) || picked?.archive;
  function remember(entry) {
    setRecent((old) =>
      keep(
        "recent",
        [entry, ...old.filter((i) => i.target !== entry.target)].slice(0, 60),
      ),
    );
  }
  async function navigate(dest, { at = null, refresh = false, highlight } = {}) {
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
            refresh: refresh || !dest.member,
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
      if (id === request.current) setError(String(e));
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
  async function work(kind, source, destination, items) {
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
      });
      setProgress(current => ({ ...current, percent: 100 }));
      await Promise.all([
        navigate(where, { refresh: true }),
        new Promise(resolve => setTimeout(resolve, 200)),
      ]);
      setNotice(t("100% 완료 · ") + result);
    } catch (e) {
      setError(String(e));
    } finally {
      job.current = false;
      setBusy(false);
      setProgress(null);
    }
  }
  async function extract(members) {
    const source = archive ? listing.path : picked?.target;
    if (!source || job.current) return;
    // 최근 항목에서도 원본 경로를 쓰고 드라이브 루트의 구분자를 유지해요.
    const parent = source.slice(0, Math.max(source.lastIndexOf("/"), source.lastIndexOf("\\")) + 1);
    const dir = await open({
      directory: true,
      defaultPath: parent || undefined,
      title: t("압축을 풀 위치 선택"),
    });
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
  async function create() {
    const p = await save({
      defaultPath:
        (basename(draft[0]).replace(/\.[^.]+$/, "") || t("새 압축")) + ".zip",
      filters: [{ name: "ZIP", extensions: ["zip"] }],
    });
    if (p) await work("create", null, p, draft);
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
      if (!paths.length || job.current) return;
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
      if (e.key === "Escape" && preview && !job.current) {
        setSelection(new Set());
        document.querySelector('[role="listbox"]')?.focus();
        return;
      }
      if (e.key === "Escape" && job.current) {
        e.preventDefault();
        report(() => invoke("cancel_job"))();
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
      { label: locale === "en" ? "Language…" : t("언어") + " / Language…", disabled: busy, run: () => setDialog("language") }, null,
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
            onOpen={report(() => openMember(preview))} />}
          </div>
        </article>
      </div>
      <footer>
        <List />
        {archive && <><span>{listing.path.split(".").pop().toUpperCase()}</span><i /></>}
        <span>{items(rows.length)}</span>
        <i />
        <span>
          {selected.length ? selected.length + t("개 선택") : t("선택 안 함")}
        </span>
        <span className="message" role="status" title={notice}>
          {busy
            ? jobLabel + " · " +
              (progress?.files ?? 0) +
              t("개 · ") +
              bytes(progress?.bytes ?? 0)
            : notice}
        </span>
        {busy && <>
          <progress aria-label={jobLabel} max={100} value={progress?.percent ?? 0} />
          <span className="percentage">{progress?.percent ?? 0}%</span>
          <Button disabled={progress?.percent === 100} onClick={report(() => invoke("cancel_job"))}>{t("취소")}</Button>
        </>}
        <span className="total">
          <Database />
          {t("전체")} {bytes(total)}
        </span>
      </footer>
      {error && (
        <Modal title={t("작업을 마치지 못했어요")} onClose={() => setError("")}>
          <p>{error}</p>
          <Button variant="default" onClick={() => setError("")}>
            {t("확인")}
          </Button>
        </Modal>
      )}
      {dialog === "language" && !error && (
        <Modal title={t("언어")} onClose={() => setDialog(null)}>
          <div className="language-list">
            {Object.entries({auto: t("자동"), ...names}).map(([code, name]) =>
              <Button key={code} aria-pressed={chosen === code} lang={code === "auto" ? locale : code}
                onClick={() => chooseLanguage(code)}>
                {name} {chosen === code && "✓"}
              </Button>)}
          </div>
        </Modal>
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
          <p>
            {t("파일 검색")}　Ctrl+F
            <br />
            {t("압축 열기")}　Ctrl+O
            <br />
            {t("상위 폴더")}　Alt+↑
          </p>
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
          <ul className="draft">
            {draft.map((p) => (
              <li key={p}>
                <span title={p}>{basename(p)}</span>
                <IconButton
                  icon={Trash2}
                  variant="outline"
                  label={t("목록에서 제거")}
                  onClick={() => setDraft((old) => old.filter((x) => x !== p))}
                />
              </li>
            ))}
          </ul>
          <div className="modal-foot">
            <span>{items(draft.length)}</span>
            <Button
              variant="default"
              disabled={!draft.length}
              onClick={report(create)}
            >
              {t("저장 위치 선택")}
            </Button>
          </div>
        </Modal>
      )}
    </main>
  );
}
language().catch(() => { document.documentElement.lang = "en"; }).then(() => createRoot(document.getElementById("root")).render(<App />));
