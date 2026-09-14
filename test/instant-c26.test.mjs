import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── C1: controller default seeded from settings before navigation ────
test('v26-C1 webview-ready seeds the controller default from live settings', () => {
  const src = read('src-tauri/src/lib.rs');
  assert.match(src, /try_state::<crate::AppState>\(\)/);
  assert.match(src, /WindowMaterial::from_str\(&g\.window_material\)/);
  assert.match(src, /set_webview_default_background\(&webview, mat, &theme\)/);
});

// ── C1: no tokenless boot show ────────────────────────────────────────
test('v26-C1 boot-visible window re-cloaks instead of running a tokenless gate', () => {
  const src = read('src/App.tsx');
  assert.doesNotMatch(src, /executeWindowShow\('main', undefined, 150\)/);
  assert.match(src, /boot visible without token: re-cloaking to warm state/);
  assert.match(src, /invoke\('cloak_window', \{ windowLabel: 'main' \}\)/);
});

// ── C1: boot show rides the same ack gate, bounded per A2 ─────────────
test('v26-C1 boot ordering chain intact (env -> ready -> prewarm -> gated show)', () => {
  const lib = read('src-tauri/src/lib.rs');
  assert.match(lib, /WEBVIEW2_DEFAULT_BACKGROUND_COLOR/);
  assert.match(lib, /note_process_boot\(\)/);
  assert.match(lib, /\[BOOT\] webview-ready/);
  const hotkey = read('src-tauri/src/hotkey.rs');
  assert.match(hotkey, /note_process_boot/);
  assert.match(hotkey, /LAST-RESORT 60ms ramp/);
  const vib = read('src-tauri/src/vibrancy.rs');
  assert.match(vib, /\[BOOT\] first-present/);
});
