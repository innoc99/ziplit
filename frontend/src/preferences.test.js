import test from "node:test";
import assert from "node:assert/strict";
import { defaults, custom, jobOptions, loadPreferences, preset, initialFolder } from "./preferences.js";

test("고급 설정은 모드를 다시 선택하기 전까지 우선해요", () => {
  const p = { ...defaults, level: 2, threads: 3, stored: true };
  assert.equal(custom(p), true);
  assert.equal(jobOptions(p).performance.fast, false);
  assert.equal(jobOptions(p).performance.threads, 3);
  const high = jobOptions({ ...p, ...preset(2) });
  assert.equal(high.performance.fast, true);
  assert.equal(high.performance.threads, 0);
  assert.equal(high.stored, true);
  assert.equal(jobOptions({ ...p, ...preset(0) }).performance.threads, 1);
});

test("저장된 설정에서 허용한 값만 읽어요", () => {
  const saved = '{"threads":888,"buffer":5,"cpu":false,"folder":"other"}';
  globalThis.localStorage = { getItem: () => saved };
  assert.deepEqual(loadPreferences(), { ...defaults, cpu: false });
  globalThis.localStorage.getItem = () => "{";
  assert.deepEqual(loadPreferences(), defaults);
});

test("압축 파일의 상위 폴더와 마지막 선택 위치를 구분해요", () => {
  globalThis.localStorage = { getItem: () => "E:/사진" };
  assert.equal(initialFolder("D:\\여행.zip", "source"), "D:\\");
  assert.equal(initialFolder("D:/파일/여행.zip", "last"), "E:/사진");
  assert.equal(initialFolder("D:/파일/여행.zip", "system"), undefined);
  globalThis.localStorage.getItem = () => null;
  assert.equal(initialFolder("D:/파일/여행.zip", "last"), "D:/파일/");
});
