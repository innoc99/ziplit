import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

let pending = [], active = 0;
function pump() {
  while (active < 3 && pending.length) {
    const task = pending.shift();
    active++;
    task().finally(() => { active--; pump(); });
  }
}
export function Thumbnail({ source, row, children }) {
  const [url, setUrl] = useState(null);
  useEffect(() => {
    let alive = true, resource;
    setUrl(null);
    async function fetchImage() {
      try {
        const data = await invoke("thumbnail", { source, member: row.target, ordinal: row.ordinal });
        if (alive) {
          resource = URL.createObjectURL(new Blob([data]));
          setUrl(resource);
        }
      } catch { /* 잠긴 이미지나 미지원 코덱은 기본 아이콘을 사용해요. */ }
    }
    pending.push(fetchImage);
    pump();
    return () => {
      alive = false;
      pending = pending.filter(task => task !== fetchImage);
      if (resource) URL.revokeObjectURL(resource);
    };
  }, [source, row.target, row.ordinal]);
  return url ? <img className="entry-thumbnail" alt="" src={url} onError={() => setUrl(null)} /> : children;
}
