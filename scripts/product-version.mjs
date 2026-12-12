import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const [previous, option] = process.argv.slice(2);
const valid = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const current = JSON.parse(readFileSync(join(root, "tauri.conf.json"), "utf8")).version;
if (!valid.test(current) || (option && option !== "--minor") || (option && !previous))
  throw Error("제품 버전과 배포 옵션을 확인해 주세요.");

let next = current;
if (previous) {
  if (!valid.test(previous)) throw Error("직전 배포 버전은 세 자리로 입력해 주세요.");
  const [major, minor, patch] = previous.split(".").map(Number);
  next = option === "--minor" ? [major, minor + 1, 0].join(".") : [major, minor, patch + 1].join(".");
  // 같은 배포를 재시도할 때 이미 준비한 번호를 유지한다.
  if (current !== previous && current !== next)
    throw Error("현재 버전과 직전 배포 버전이 맞지 않아요.");
}
if (next.split(".").some(n => Number(n) > 65535))
  throw Error("Windows 패키지 버전 범위를 넘었어요.");

// 모든 대상이 일치하는지 먼저 검사하고 제품 버전만 치환한다.
const targets = [
  ["tauri.conf.json", /("version"\s*:\s*")([^"]+)"/g, 1],
  ["Cargo.toml", /(^version = ")([^"]+)"/gm, 1],
  ["shell/Cargo.toml", /(^version = ")([^"]+)"/gm, 1],
  ["Cargo.lock", /(name = "ziplit(?:-shell)?"\r?\nversion = ")([^"]+)"/g, 2],
  ["package/AppxManifest.xml", /(<Identity\b[^>]*\bVersion=")([^"]+)\.0"/g, 1],
];
const edits = targets.map(([name, pattern, count]) => {
  const file = join(root, name);
  const source = readFileSync(file, "utf8");
  const matches = [...source.matchAll(pattern)];
  if (matches.length !== count || matches.some(m => m[2] !== current))
    throw Error(name + " 제품 버전이 일치하지 않아요.");
  return [file, source.replace(pattern, (match, prefix) => prefix + next + match.slice(prefix.length + current.length))];
});
if (next !== current) for (const [file, data] of edits) writeFileSync(file, data);
console.log("ZipLit " + next);
