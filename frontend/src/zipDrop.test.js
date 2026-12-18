import test from "node:test";
import assert from "node:assert/strict";
import { primary, shortcut, dropPoint } from "./zipDrop.js";

test("맥에서는 Command를 쓰고 Windows의 Ctrl은 유지해요", () => {
  const event = { metaKey:true, ctrlKey:false };
  assert.equal(primary(event,true),true);
  assert.equal(primary(event,false),false);
  assert.equal(shortcut("Ctrl+F",true),"⌘F");
  assert.equal(shortcut("Ctrl+F",false),"Ctrl+F");
  assert.equal(shortcut("Alt+↑",true),"⌘↑");
  assert.equal(shortcut("Alt+F4",true),"⌘W");
  assert.equal(shortcut("Ctrl 또는 Shift",true),"⌘ 또는 Shift");
});

test("Finder에서 놓은 좌표에 배율을 두 번 적용하지 않아요", () => {
  assert.deepEqual(dropPoint({x:80,y:20},2,true),[80,20]);
  assert.deepEqual(dropPoint({x:80,y:20},2,false),[40,10]);
});
