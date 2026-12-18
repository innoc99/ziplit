import { t, items, language, locale, preference } from "./language.js";
import { EditDialog, PropertyDialog, RowMenu, extension } from "./ArchiveTools.jsx";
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
import MacMenu from "./MacMenu.jsx";
import { dropPoint, zipTarget, mac, primary, shortcut } from "./zipDrop.js";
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

function applyColorMode(mode) {
  const value = ["system", "dark"].includes(mode) ? mode : "light";
  document.documentElement.dataset.theme = value;
  return value;
}

function App({ initialMode }) {
  const [colorMode, setColorMode] = useState(initialMode);
  const [savingColorMode, setSavingColorMode] = useState(false);
  const themeRevision = useRef(0);
  const savingTheme = useRef(false);
  useEffect(() => {
    let active = true;
    async function refresh() {
      const revision = ++themeRevision.current;
      if (savingTheme.current) return;
      try {
        const mode = await invoke("color_mode");
        if (active && revision === themeRevision.current) setColorMode(applyColorMode(mode));
      } catch { /* 다음 포커스에서 다시 읽어요. */ }
    }
    window.addEventListener("focus", refresh);
    return () => { active = false; window.removeEventListener("focus", refresh); };
  }, []);
  async function changeColorMode(mode) {
    if (savingTheme.current || mode === colorMode) return;
    ++themeRevision.current;
    savingTheme.current = true;
    setSavingColorMode(true);
    try {
      await invoke("set_color_mode", { mode });
      setColorMode(applyColorMode(mode));
    } catch {
      setError(t("설정 저장 실패"));
    } finally {
      savingTheme.current = false;
      setSavingColorMode(false);
    }
  }
  const [chosen, setChosen] = useState(preference);
  const [prefs, setPrefs] = useState(loadPreferences);
  function updatePreferences(patch) {
    try { setPrefs(keep("preferences", { ...prefs, ...patch })); }
    catch { setError(t("설정 저장 실패")); }
  }
  const [includeMac, setIncludeMac] = useState(false);
  const savingMac = useRef(false);
  useEffect(() => { invoke("mac_metadata_setting").then(setIncludeMac).catch(e => setError(String(e))); }, []);
  async function changeMac(include) {
    if (savingMac.current) return;
    savingMac.current = true;
    try {
      await invoke("save_mac_metadata_setting", {include});
      setIncludeMac(include);
      if (archive) {
        const member = !include && listing.member.split("/").includes("__MACOSX") ? "" : listing.member;
        await navigate({path:listing.path, member}, {refresh:true});
      }
    } catch (e) { setError(String(e)); }
    finally { savingMac.current = false; }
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
  const [selection, setSelectionState] = useState(new Set()),
    [previewClosed, setPreviewClosed] = useState(false),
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
  const [receipt,setReceipt] = useState(null);
  const [restoredView, setRestoredView] = useState(null);
  const readyDrag = useRef(null);
  const nav = useRef({ entries: [], at: -1 }),
    request = useRef(0),
    job = useRef(false),
    search = useRef(null),
    fileViewport = useRef(null),
    address = useRef(null),
    live = useRef({});
  const collection = ["recent", "favorites"].includes(where.place),
    currentLabel = places.find(([k]) => k === where.place)?.[1];
  const [flat, setFlat] = useState(false), [ext, setExt] = useState("");
  const [grid, setGrid] = useState(false), [thumbnails, setThumbnails] = useState(true);
  const currentView = useRef(null);
  currentView.current = { where, query, flat, ext, grid, sort, selection, previewClosed };
  const [deepRows, setDeepRows] = useState(null), [context, setContext] = useState(null);
  const tracked = useRef(new Set()), skippedChanges = useRef(new Set());
  const deep = listing.archive && !collection && (flat || Boolean(query.trim()));
  const scopeFolder = flat ? "" : listing.member;
  useEffect(() => {
    let active = true;
    setDeepRows(null);
    if (deep) invoke("archive_entries", {source:listing.path, folder:scopeFolder || ""}).then(value => {
      if (active) setDeepRows({ listing, scopeFolder, rows: value });
    }).catch(e => {if (active) setError(String(e));});
    return () => { active = false; };
  }, [deep, scopeFolder, listing]);
  const expandedRows = deepRows?.listing === listing && deepRows.scopeFolder === scopeFolder ? deepRows.rows : null;
  const raw = collection
    ? where.place === "recent"
      ? recent
      : favorites
    : deep ? (expandedRows || []) : listing.rows;
  const searchText = query.trim().normalize("NFC").toLocaleLowerCase();
  const rows = useMemo(
    () =>
      raw
        .filter((r) =>
          (!flat || !listing.archive || !r.directory) && (!ext || (!r.directory && extension(r.name) === ext)) &&
          r.name.normalize("NFC").toLocaleLowerCase().includes(searchText),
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
    [raw, searchText, flat, ext, listing.archive, sort, locale],
  );
  const selected = rows.filter((r) => selection.has(rowId(r))),
    picked = selected.length === 1 ? selected[0] : null;
  const archive = listing.archive && !collection;
  const preview = !previewClosed && archive && picked?.ordinal != null ? picked : null;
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
      if (result === "opened" && listing.editable) tracked.current.add(listing.path);
      if (result === "extractOnly") await extract([row.target]);
    } catch (e) {
      if (e !== "ZIP_PASSWORD_REQUIRED" && e !== "ZIP_PASSWORD_INVALID") throw e;
      setDialog({ type: "unlock", source: row.name, external: true,
        invalid: e === "ZIP_PASSWORD_INVALID", submit: report(pass => openMember(row, pass)) });
    } finally {
      opening.current.delete(key);
    }
  }
  const selectedMembers = selected.map(row => row.target);
  const draftNameCounts = new Map();
  for (const input of draft) {
    const name = basename(input).normalize("NFC").toLowerCase();
    draftNameCounts.set(name, (draftNameCounts.get(name) ?? 0) + 1);
  }
  const canExtract = !busy && !loading && (archive || picked?.archive);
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
    clearDrag();
    setReceipt(null);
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
      const { where: current, ...liveView } = currentView.current;
      const view = { ...liveView, scrollTop: fileViewport.current?.scrollTop ?? 0 };
      const sameLocation =
        dest.path === current.path && (dest.member ?? "") === (current.member ?? "") && dest.place === current.place;
      const restore = at !== null ? nav.current.entries[at].view : refresh && sameLocation ? view : null;
      if (at !== null || !refresh || !sameLocation) {
        const h = nav.current;
        if (h.at >= 0) h.entries[h.at].view = view;
        if (at !== null) h.at = at;
        else {
          h.entries.splice(h.at + 1);
          h.entries.push({ dest, view: null });
          h.at = h.entries.length - 1;
        }
      }
      setContext(null);
      setFlat(restore?.flat ?? false);
      setExt(restore?.ext ?? "");
      if (restore) {
        setGrid(restore.grid);
        setSort(restore.sort);
      }
      setWhere(dest);
      setListing(next);
      setPath(
        virtual
          ? places.find(([k]) => k === dest.place)[1]
          : next.path + (next.member ? " / " + next.member : ""),
      );
      setQuery(restore?.query ?? "");
      setSelection(highlight ? new Set([highlight]) : restore?.selection ?? new Set());
      if (restore?.previewClosed && !highlight) setPreviewClosed(true);
      setRestoredView({ scrollTop: highlight ? null : restore?.scrollTop, focus: at !== null });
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
      return next;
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
      navigate(nav.current.entries[i].dest, { at: i });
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
  async function work(kind, source, destination, items, password, verifyAfter = false, extra = {}) {
    if (job.current || (kind === "create" ? !destination : !source)) return;
    const navigation = request.current;
    job.current = true;
    setBusy(true);
    setReceipt(null);
    setJobLabel(t(({verify:"검사 중",create:"압축 중",edit:"편집 중",apply:"편집 중",convert:"변환 중"})[kind] || "압축 푸는 중"));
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
        options: { ...jobOptions(prefs), password, verifyAfter, ...extra },
      });
      setProgress(current => ({ ...current, percent: 100 }));
      await Promise.all([
        navigation !== request.current || kind === "verify" || (kind === "extract" && archive)
          ? null : navigate(nav.current.entries[nav.current.at]?.dest ?? currentView.current.where, { refresh: true }),
        new Promise(resolve => setTimeout(resolve, 200)),
      ]);
      const path = result.path ?? result;
      setNotice(result.skipped ? t("건너뛴 항목") + " " + result.skipped + " · " + path :
        kind === "verify" || verifyAfter ? t("무결성 검사 완료") + " · " + basename(path) : t("100% 완료 · ") + path);
      if (result.receipt) setReceipt({id:result.receipt, source});
    } catch (e) {
      if (["extract","verify","edit","apply","convert"].includes(kind) && (e === "ZIP_PASSWORD_REQUIRED" || e === "ZIP_PASSWORD_INVALID")) {
        setDialog({ type: "unlock", kind, source, destination, items, extra, invalid: e === "ZIP_PASSWORD_INVALID" });
      } else if (e === t("작업을 취소했어요.")) {
        setNotice(e);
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
  async function extract(members, quickPlace) {
    const source = archive ? listing.path : picked?.target;
    if (!source || job.current) return;
    const items = archive ? members : [];
    if (quickPlace) return work("extract",source,null,items,undefined,false,{place:quickPlace});
    const dir = await open({
      directory: true,
      defaultPath: initialFolder(source, prefs.folder),
      title: t("압축을 풀 위치 선택"),
    });
    if (dir && prefs.folder === "last") {
      try { localStorage.setItem("lastFolder", dir); }
      catch { setError(t("설정 저장 실패")); }
    }
    if (dir) setDialog({type:"extract-options",source,dir,items,place:"named",conflict:"rename"});
  }
  function clearDrag() {
    const old = readyDrag.current;
    readyDrag.current = null;
    if (old) invoke("discard_drag", {id: old.id}).catch(e => setError(String(e)));
  }
  async function dragOut(items, password) {
    if (job.current || !archive) return;
    job.current = true;
    setBusy(true);
    setJobLabel(t("꺼낼 파일 준비 중"));
    setNotice("");
    const navigation = request.current;
    const key = JSON.stringify([listing.path, listing.member, items]);
    try {
      if (readyDrag.current?.key !== key) {
        clearDrag();
        const id = crypto.randomUUID();
        await invoke("prepare_drag", {id, source: listing.path, folder: flat ? "" : listing.member, items, password});
        if (navigation !== request.current) {
          await invoke("discard_drag", {id});
          return;
        }
        readyDrag.current = {key,id};
      }
      const result = await invoke("start_drag", {id: readyDrag.current.id});
      if (result === "ready") setNotice(t("준비됐어요. 선택한 항목을 다시 끌어 주세요."));
      else { readyDrag.current = null; if (result === "copied") setNotice(t("탐색기로 복사했어요.")); }
    } catch (e) {
      clearDrag();
      if (e === "ZIP_PASSWORD_REQUIRED" || e === "ZIP_PASSWORD_INVALID")
        setDialog({type:"unlock", drag:true, source:listing.path, invalid:e === "ZIP_PASSWORD_INVALID", submit:pass => dragOut(items,pass)});
      else if (e === t("작업을 취소했어요.")) setNotice(e);
      else setError(String(e));
    } finally {
      job.current = false;
      setBusy(false);
      setCancelling(false);
    }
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
  async function recycleOriginal() {
    const { id, source } = dialog;
    setDialog(null);
    await invoke("recycle_original", { id });
    setReceipt(null);
    const destination = archive ? { path: initialFolder(source, "source") } : where;
    await navigate(destination, { refresh: true });
    setNotice(t("원본을 휴지통으로 옮겼어요."));
  }
  async function create(password, verifyAfter, build) {
    const ext = build.format === "sfx" ? "exe" : build.format;
    const p = build.separate ? await open({ directory: true, title: t("저장할 폴더 선택") }) : await save({
      defaultPath: (basename(draft[0]).normalize("NFC").replace(/\.[^.]+$/, "") || t("새 압축")) + "." + ext,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    if (p) await work("create", null, p, draft, password, verifyAfter, {build});
  }
  function setSelection(next) {
    setPreviewClosed(false);
    setSelectionState(next);
  }
  function closePreview() {
    setPreviewClosed(true);
    document.querySelector('[role="listbox"]')?.focus();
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
    target: (x, y) => {
      if (loading || job.current || dialog || error || context) return null;
      return zipTarget(document.elementFromPoint(x, y), fileViewport.current, archive && listing);
    },
    add: async (source, paths) => {
      if (job.current || dialog || loading || error || !paths.length) return;
      const navigation = request.current;
      try {
        const revision = archive ? listing.revision : await invoke("zip_revision", { source });
        if (navigation !== request.current || job.current) return;
        await work("edit", source, null, [], undefined, false, {
          revision, edit: { action: "add", folder: archive ? listing.member : "", sources: paths },
        });
      } catch (e) { setError(String(e)); }
    },
    drop: async (paths) => {
      if (!paths.length || job.current || dialog || loading || error || context) return;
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
      if (mac && e.metaKey && e.key.toLowerCase() === "w") {
        e.preventDefault();
        report(() => win.close())();
        return;
      }
      if (primary(e) && e.key === "," && !job.current) {
        e.preventDefault();
        setDialog("settings");
        return;
      }
      if (e.key === "Escape" && !job.current && (preview || selection.size)) {
        if (preview) closePreview();
        else setSelection(new Set());
        return;
      }
      if (e.key === "Escape" && job.current) {
        e.preventDefault();
        report(cancelJob)();
        return;
      }
      if (primary(e) && e.key.toLowerCase() === "l") {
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
      if (primary(e) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        search.current?.focus();
      } else if (primary(e) && e.key.toLowerCase() === "o") {
        e.preventDefault();
        report(pickArchive)();
      } else if ((mac ? e.metaKey : e.altKey) && e.key === "ArrowUp") {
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
    const ready = mac ? listen("open-document", ({payload}) => {
      if (mounted) report(() => navigate({path:payload}))();
    }).then(stop => mounted ? stops.push(stop) : stop()) : Promise.resolve();
    ready.then(() => invoke("initial_path"))
      .then(async (startup) => {
        const [path, additions] = Array.isArray(startup) ? startup : [startup, []];
        if (!mounted) return;
        const next = await navigate(path ? { path } : { place: "home" });
        if (mounted && additions.length && next?.archive) {
          await work("edit", path, null, [], undefined, false, {
            revision: next.revision, edit: { action: "add", folder: "", sources: additions },
          });
        }
      })
      .catch((e) => setError(String(e)));
    subscribe(listen("archive-progress", (e) => setProgress(e.payload)));
    subscribe(
      listen("job-active", () =>
        setNotice(t("작업이 끝나거나 취소된 뒤 창을 닫을 수 있어요.")),
      ),
    );
    let highlighted;
    function markTarget(target) {
      if (highlighted === target?.element) return;
      highlighted?.removeAttribute("data-adding");
      highlighted = target?.element;
      highlighted?.setAttribute("data-adding", "");
    }
    subscribe(
      getCurrentWebview().onDragDropEvent((e) => {
        const { type, position, paths } = e.payload;
        const target = position && live.current.target(...dropPoint(position, window.devicePixelRatio));
        markTarget(type === "drop" ? null : target);
        if (type !== "drop") return;
        if (target) live.current.add(target.path, paths);
        else live.current.drop(paths);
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
      markTarget(null);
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
  const unpack = { label: t(archive ? "전체 풀기" : "압축 풀기…"), disabled: !canExtract, run: report(() => extract([])) };
  const unpackSelected = {
    label: t("선택 풀기"),
    disabled: !canExtract || !selectedMembers.length,
    run: report(() => extract(selectedMembers)),
  };
  const progressLabel = progress?.verifying ? t("검사 중") : jobLabel;
  const quickExtract = [["beside","현재 폴더에 풀기"],["desktop","바탕화면에 풀기"],["downloads","다운로드에 풀기"]].map(([place,key]) => ({
    label: archive ? `${t(key)} · ${t(selection.size ? "선택 풀기" : "전체 풀기")}` : t(key),
    disabled: !canExtract || (archive && selection.size > 0 && !selectedMembers.length),
    run: report(() => extract(selectedMembers, place)),
  }));
  const verifySource = archive ? listing.path : picked?.archive ? picked.target : null;
  const verify = { label: t("무결성 검사"), disabled: !verifySource || busy, run: () => work("verify", verifySource, null, []) };
  const findFile = { label: t("파일 찾기"), shortcut: "Ctrl+F", run: () => search.current?.focus() };
  const editable = archive && listing.editable && !busy;
  const editJob = edit => work("edit", listing.path, null, [], undefined, false, {edit, revision:listing.revision});
  function editPrompt(action, title, options = {}) {
    setDialog({type:"edit",action,title,...options});
  }
  async function addEntries(directory) {
    const result = await open({directory, multiple:true});
    if (result) return editJob({action:"add", folder:listing.member, sources:[].concat(result)});
  }
  async function showProperties(comment = false) {
    const info = await invoke("archive_properties", {source:listing.path});
    if (comment) editPrompt("comment","코멘트",{value:info.comment || ""});
    else setDialog({type:"properties",info});
  }
  function showChange(change) {
    setDialog({type:"edit",action:"apply",title:"외부 수정본 반영",button:"반영",detail:change.member,change});
  }
  async function externalChanges(manual) {
    if (!editable || dialog || (!manual && !tracked.current.has(listing.path))) return;
    const current = request.current;
    const changed = await invoke("external_changes",{source:listing.path});
    if (current !== request.current || job.current) return;
    const found = changed?.find(c => manual || !skippedChanges.current.has(c.token+c.digest));
    if (found) showChange(found);
    else if (manual) setNotice(t("반영할 외부 수정본이 없어요."));
  }
  useEffect(() => {
    const focus = report(() => externalChanges(false));
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, [listing, dialog, busy]);
  function closeEdit() {
    if (dialog.change) skippedChanges.current.add(dialog.change.token+dialog.change.digest);
    setDialog(null);
  }
  function submitEdit(text) {
    const {action,member,members,change}=dialog;
    if (action==="normalize-zip") return renameZipFile(dialog.source);
    if (action==="apply") return work("apply",listing.path,null,[],undefined,false,{apply:change});
    if (action==="delete") return editJob({action,members});
    if (action==="comment") return editJob({action,text});
    if (action==="rename") return editJob({action,member,name:text});
    return editJob({action:"folder",folder:listing.member,name:text});
  }
  async function convert(format) {
    const name=basename(listing.path).normalize("NFC").replace(/\.[^.]+$/, "");
    const destination=await save({defaultPath:name+"."+format,filters:[{name:format.toUpperCase(),extensions:[format]}]});
    if (destination) return work("convert",listing.path,destination,[],undefined,false,{build:{format}});
  }
  const editActions = [
    {label:t("파일 추가"),disabled:!editable,run:report(()=>addEntries(false))},
    {label:t("폴더 추가"),disabled:!editable,run:report(()=>addEntries(true))},
    {label:t("새 폴더"),disabled:!editable,run:()=>editPrompt("folder","새 폴더")},
    {label:t("이름 변경"),disabled:!editable || !picked,run:()=>editPrompt("rename","이름 변경",{member:picked.target,value:picked.name})},
    {label:t("항목 삭제"),disabled:!editable || !selected.length,run:()=>editPrompt("delete","선택한 항목을 삭제할까요?",{button:"삭제",detail:selected.map(r=>r.target).join("\n"),members:selected.map(r=>r.target)})},
    {label:t("외부 수정본 확인"),disabled:!editable,run:report(()=>externalChanges(true))},
    {label:t("코멘트"),disabled:!editable,run:report(()=>showProperties(true))},
  ];
  const propsAction = {label:t("압축 속성"),disabled:!archive || busy,run:report(()=>showProperties())};
  const extensionList = [...new Set(raw.filter(r=>!r.directory).map(r=>extension(r.name)).filter(Boolean))].sort();
  function showContext(row,x,y) {
    if (busy) return;
    if (!row) setSelection(new Set());
    else if (!selection.has(rowId(row))) setSelection(new Set([rowId(row)]));
    setContext({x,y});
  }
  async function renameZipFile(source) {
    const target = await invoke("normalize_zip_filename", {source});
    setDialog(null);
    const replace = entries => entries.map(e => e.target === source ? {...e, target, name:basename(target)} : e);
    setRecent(old => keep("recent", replace(old)));
    setFavorites(old => keep("favorites", replace(old)));
    await navigate(where, {refresh:true, highlight:target});
  }
  const repairName = !mac && !archive && picked?.archive && /\.zip$/i.test(picked.name) && picked.name !== picked.name.normalize("NFC")
    ? [{label:t("파일명 자소 합치기"),run:()=>editPrompt("normalize-zip","파일명 자소 합치기",{
        source:picked.target,detail:picked.name+" → "+picked.name.normalize("NFC"),button:"이름 변경"
      })}] : [];
  const rowActions = [
    {label:t("열기"), disabled:!picked || !(archive || picked.directory || picked.archive), run:report(()=>activate(picked))},
    ...(archive ? [unpackSelected, unpack, ...editActions, propsAction] : [unpack, makeZip, ...repairName]),
  ];
  const menus = [
    { key: "f", label: t("파일"), items: [openFile, makeZip, ...(archive ? [unpackSelected] : []), unpack, ...quickExtract, verify, propsAction, {label:t("형식 변환…"),disabled:!archive || busy,run:()=>setDialog("convert")}, null, { label: t("창 닫기"), shortcut: "Alt+F4", run: report(() => win.close()) }] },
    { key: "e", label: t("편집"), items: [
      ...editActions, null,
      { label: t("모두 선택"), shortcut: "Ctrl+A", run: selectAll }, findFile,
      { label: t("즐겨찾기 전환"), disabled: !picked && !listing.path, run: favorite },
    ] },
    { key: "v", label: t("보기"), items: [
      {label:t(grid ? "목록 보기" : "아이콘 보기"),run:()=>setGrid(!grid)},
      {label:t(thumbnails ? "썸네일 숨기기" : "썸네일 표시"),disabled:!archive,run:()=>setThumbnails(!thumbnails)},
      {label:t(flat ? "폴더별 보기" : "전체 파일 보기"),disabled:!archive,run:()=>{setFlat(!flat);setSelection(new Set());}},
      {label:t("확장자 필터"),run:()=>setDialog("extension")}, null,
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
    <main className={mac ? "window apple" : "window"}>
      {!mac && <header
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
      </header>}
      {mac ? <MacMenu groups={menus} disabled={Boolean(dialog || error)} /> :
        <DocumentMenu groups={menus} disabled={Boolean(dialog || error)} />}
      <section className="commandbar" aria-label={t("압축 명령")}>
        {[[FolderOpen, t("열기"), openFile], ...(archive ? [[ArchiveRestore, unpackSelected.label, unpackSelected]] : []), [ArchiveRestore, archive ? unpack.label : t("풀기"), unpack], [FilePlus2, t("새 압축"), makeZip]].map(([Icon, label, item]) =>
          <Button key={label} className={item === makeZip ? "new-archive" : undefined} variant="ghost" disabled={item.disabled} onClick={item.run} title={item.label}><Icon aria-hidden="true" /><span>{label}</span></Button>
        )}
        {ext && <Button size="normal" onClick={()=>setExt("")} title={t("필터 해제")}>.{ext} ×</Button>}
        <div className="field search" onMouseDown={event => {
          if (!event.target.closest("input, button")) {
            event.preventDefault();
            search.current?.focus();
          }
        }}><Search aria-hidden="true" />
          <input aria-label={t("파일 검색")} ref={search} placeholder={shortcut(t("찾기 (Ctrl+F)"))} value={query} onChange={e => setQuery(e.target.value)} />
          {query && <IconButton icon={X} label={t("검색 지우기")} onClick={() => { setQuery(""); search.current?.focus(); }} />}
        </div>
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
            parentAction={!deep && !ext && !collection && where.place !== "home" && !query && (listing.member || listing.parent)
              ? (archive && !listing.member ? "exit" : "up")
              : null}
            grid={grid} thumbnails={thumbnails} source={listing.path} showPaths={deep} onContext={showContext}
            viewport={fileViewport} restoredView={restoredView}
            onUp={report(up)}
            {...{
              rows,
              selected: selection,
              select,
              setSelection,
              activate: report(activate),
              dragOut: archive && !busy ? dragOut : null,
              addToZip: !archive && !busy && !loading ? (path, paths) => live.current.add(path, paths) : null,
              sort,
              archive,
              loading: loading || (deep && !expandedRows),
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
            onClose={closePreview}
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
            ? (cancelling ? t("취소하는 중…") : progressLabel)
            : notice}
        </span>
        {busy && <>
          <span className="processed">{items(progress?.files ?? 0)} · {bytes(progress?.bytes ?? 0)}</span>
          <progress aria-label={progressLabel} max={100} value={progress?.percent ?? 0} />
          <span className="percentage">{progress?.percent ?? 0}%</span>
          <Button disabled={cancelling || progress?.percent === 100} onClick={report(cancelJob)}>{t("취소")}</Button>
        </>}
        {!busy && receipt && <Button onClick={() => setDialog({type:"recycle",...receipt})}>{t("원본을 휴지통으로")}</Button>}
        {!busy && <span className="total">
          <Database />
          {t("전체")} {bytes(total)}
        </span>}
      </footer>
      {context && <RowMenu menu={context} actions={rowActions} close={()=>setContext(null)} />}
      {dialog?.type === "properties" && <PropertyDialog info={dialog.info} close={()=>setDialog(null)} />}
      {dialog?.type === "edit" && <EditDialog key={dialog.action} dialog={dialog} close={closeEdit} submit={report(submitEdit)} />}
      {dialog === "extension" && <Modal title={t("확장자 필터")} onClose={()=>setDialog(null)}>
        <select className="entry-edit" aria-label={t("확장자")} autoFocus value={ext} onChange={e=>{setExt(e.target.value);setSelection(new Set());setDialog(null);}}>
          <option value="">{t("모든 파일")}</option>{[...new Set([...extensionList,...(ext?[ext]:[])])].map(x=><option key={x} value={x}>.{x}</option>)}
        </select>
      </Modal>}
      {dialog === "convert" && <Modal title={t("형식 변환…")} onClose={()=>setDialog(null)}>
        <p>{t("새 파일로 저장할 형식을 선택해 주세요.")}</p>
        <div className="modal-foot">{["zip","7z"].map(f=><Button key={f} onClick={report(()=>convert(f))}>{f.toUpperCase()}</Button>)}</div>
      </Modal>}
      {error && (
        <Modal title={t("작업을 마치지 못했어요")} onClose={() => setError("")}>
          <p>{error}</p>
          <Button variant="default" onClick={() => setError("")}>
            {t("확인")}
          </Button>
        </Modal>
      )}
      {dialog?.type === "extract-options" && <Modal title={t("압축 풀기")} onClose={()=>setDialog(null)}>
        <p>{dialog.items.length ? `${t("선택 풀기")} · ${items(dialog.items.length)}` : t("전체 풀기")}</p>
        <p className="extract-directory" dir="auto">{dialog.dir}</p>
        <label className="archive-setting">{t("풀 위치")}<select value={dialog.place} onChange={e=>setDialog({...dialog,place:e.target.value})}>
          <option value="named">{t("압축 이름으로 새 폴더 만들기")}</option><option value="chosen">{t("선택한 폴더에 바로 풀기")}</option>
        </select></label>
        {dialog.place === "chosen" && <label className="archive-setting">{t("같은 이름의 항목")}<select value={dialog.conflict} onChange={e=>setDialog({...dialog,conflict:e.target.value})}>
          {[["rename","이름 변경"],["skip","건너뛰기"],["overwrite","덮어쓰기"]].map(([value,key])=><option key={value} value={value}>{t(key)}</option>)}
        </select></label>}
        <div className="modal-foot"><Button onClick={()=>setDialog(null)}>{t("취소")}</Button><Button variant="default" onClick={()=>work("extract",dialog.source,dialog.dir,dialog.items,undefined,false,{place:dialog.place,conflict:dialog.conflict})}>{t("풀기")}</Button></div>
      </Modal>}
      {dialog?.type === "recycle" && <Modal title={t("원본을 휴지통으로")} onClose={()=>setDialog(null)}>
        <p dir="auto">{dialog.source}</p><p>{t("분할 압축이면 모든 조각을 함께 옮겨요.")}</p><div className="modal-foot"><Button onClick={()=>setDialog(null)}>{t("취소")}</Button>
        <Button onClick={report(recycleOriginal)}>{t("휴지통으로 이동")}</Button></div>
      </Modal>}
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
            } else work(dialog.kind, dialog.source, dialog.destination, dialog.items, password, false, dialog.extra);
          }}>
            <p dir="auto">{basename(dialog.source)}</p>
            {dialog.external && <p>{t("기본 앱으로 열면 암호가 풀린 임시 복사본이 만들어져요.")}</p>}
            <input type="password" id="zip-password" required autoFocus autoComplete="off"
              aria-label={t("압축 파일 암호 입력")} aria-invalid={dialog.invalid} />
            {dialog.invalid && <p role="alert">{t("암호가 맞지 않아요. 다시 입력해 주세요.")}</p>}
            <div className="modal-foot">
              <Button type="button" onClick={() => setDialog(null)}>{t("취소")}</Button>
              <Button type="submit" variant="default">{dialog.kind === "edit" ? t("저장") : dialog.kind === "apply" ? t("반영") : dialog.kind === "convert" ? t("변환") : dialog.drag ? t("꺼내기") : dialog.kind === "verify" ? t("검사") : dialog.external ? t("기본 앱에서 열기") : dialog.browse ? t("열기") : dialog.submit ? t("미리보기") : t("풀기")}</Button>
            </div>
          </form>
        </Modal>
      )}
      {dialog === "settings" && !error && (
        <Settings colorMode={colorMode} changeColorMode={changeColorMode} savingColorMode={savingColorMode}
          includeMac={includeMac} changeMac={changeMac} value={prefs} update={updatePreferences} chosen={chosen}
          chooseLanguage={chooseLanguage} onClose={() => setDialog(null)} />
      )}
      {dialog === "about" && !error && (
        <About onClose={() => setDialog(null)} />
      )}
      {dialog === "help" && !error && (
        <Modal title={t("ZipLit 사용 방법")} onClose={() => setDialog(null)}>
          <p>
            {t("압축 파일을 열거나 파일과 폴더를 끌어다 놓아 새 ZIP을 만들어요.")}{" "}
            {shortcut(t("목록에서 Ctrl 또는 Shift로 여러 항목을 선택할 수 있어요."))}
          </p>
          <dl className="shortcuts">
            {[[t("파일 검색"), "Ctrl+F"], [t("압축 열기"), "Ctrl+O"],
              [t("상위 폴더"), "Alt+↑"], [t("설정"), "Ctrl+,"]].map(([name, keys]) => (
              <div key={keys}><dt>{name}</dt><dd><kbd>{shortcut(keys)}</kbd></dd></div>
            ))}
          </dl>
        </Modal>
      )}
      {dialog === "create" && !error && (
        <Modal title={t("새 압축")} onClose={() => setDialog(null)}>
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
                <span className="draft-name" title={p}>
                  {basename(p)}
                  {draftNameCounts.get(basename(p).normalize("NFC").toLowerCase()) > 1 && <small dir="auto">{p}</small>}
                </span>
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
Promise.all([
  language().catch(() => { document.documentElement.lang = "en"; }),
  invoke("color_mode").catch(() => "light"),
]).then(([, mode]) => {
  createRoot(document.getElementById("root")).render(<App initialMode={applyColorMode(mode)} />);
});
