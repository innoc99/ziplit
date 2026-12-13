const automatic = { threads: 0, cpu: true, io: true, buffer: 0 };
export const defaults = {
  recent: true, stored: false, folder: "source", reveal: false,
  level: 1, ...automatic,
};

export function loadPreferences() {
  const result = { ...defaults };
  try {
    const saved = JSON.parse(localStorage.getItem("preferences") || "{}");
    const allowed = {
      folder: ["source", "last", "system"], level: [0, 1, 2],
      threads: [0, 1, 2, 3, 4], buffer: [0, 4, 8, 16],
    };
    for (const key of Object.keys(defaults)) {
      if ((allowed[key] ?? [true, false]).includes(saved[key])) result[key] = saved[key];
    }
  } catch {
    // 저장값을 읽지 못해도 기본값으로 작업을 계속해요.
  }
  return result;
}

export const custom = (p) => Object.keys(automatic).some(k => p[k] !== automatic[k]);
export const preset = (level) => ({ ...automatic, level });

export function jobOptions(p) {
  const { stored, reveal, threads, cpu, io, buffer } = p;
  const performance = { threads, cpu, io, buffer, fast: false };
  if (!custom(p)) {
    if (p.level === 0) performance.threads = 1;
    if (p.level === 2) performance.fast = true;
  }
  return { stored, reveal, performance };
}

export function initialFolder(source, folder) {
  // 최근 항목에서도 원본 경로를 쓰고 드라이브 루트의 구분자를 유지해요.
  const parent = source.slice(0, Math.max(source.lastIndexOf("/"), source.lastIndexOf("\\")) + 1);
  if (folder === "system") return undefined;
  if (folder === "last") {
    try {
      return localStorage.getItem("lastFolder") || parent || undefined;
    } catch { /* 원본 폴더로 돌아가요. */ }
  }
  return parent || undefined;
}
