import { useEffect, useState } from 'react';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';

// One lookup per distinct source application — icons never change between
// captures, so results (including "no icon found") are memoized forever.
const urlCache = new Map<string, string | null>();
const pending = new Map<string, Promise<string | null>>();

function loadIcon(app: string): Promise<string | null> {
  const cached = urlCache.get(app);
  if (cached !== undefined) return Promise.resolve(cached);
  let p = pending.get(app);
  if (!p) {
    p = invoke<string | null>('get_app_icon', { source: app })
      .then((path) => {
        const url = path ? convertFileSrc(path) : null;
        urlCache.set(app, url);
        pending.delete(app);
        return url;
      })
      .catch(() => {
        urlCache.set(app, null);
        pending.delete(app);
        return null;
      });
    pending.set(app, p);
  }
  return p;
}

export function AppIcon({ app, size = 16 }: { app: string | null | undefined; size?: number }) {
  const [url, setUrl] = useState<string | null>(() => (app ? urlCache.get(app) ?? null : null));

  useEffect(() => {
    if (!app) {
      setUrl(null);
      return;
    }
    setUrl(urlCache.get(app) ?? null);
    let alive = true;
    loadIcon(app).then((u) => {
      if (alive) setUrl(u);
    });
    return () => {
      alive = false;
    };
  }, [app]);

  if (!app || !url) return null;
  return (
    <img
      className="app-icon"
      src={url}
      width={size}
      height={size}
      alt=""
      draggable={false}
      loading="lazy"
    />
  );
}
