import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── C1: controller background ordering ───────────────────────────────
test('v25-C1 solid opaque default is never clobbered with transparent', () => {
  for (const f of ['src-tauri/src/hotkey.rs', 'src-tauri/src/choreo.rs']) {
    const src = read(f);
    assert.match(src, /if mat != .*WindowMaterial::Solid/);
  }
  const hotkey = read('src-tauri/src/hotkey.rs');
  const clobbers = (hotkey.match(/set_webview_transparent_background/g) || []).length;
  const guards = (hotkey.match(/if mat != crate::vibrancy::WindowMaterial::Solid/g) || []).length;
  assert.equal(guards, 2, `expected 2 solid guards in hotkey.rs, found ${guards}`);
  assert.ok(clobbers >= 2);
});

// ── C1: first-present forced for cloaked-warm windows ────────────────
test('v25-C1 prewarm forces first present unless genuinely on screen', () => {
  const src = read('src-tauri/src/vibrancy.rs');
  assert.match(src, /if vis && !cloaked/);
  assert.match(src, /OVERLAY_CLOAKED/);
  assert.match(src, /MAIN_CLOAKED/);
  assert.match(src, /\[BOOT\] first-present/);
});

// ── C1: bounded show recovery ────────────────────────────────────────
test('v25-C1 bounded show watchdog on every show path (v26-A2: 300ms retry + 60ms last-resort)', () => {
  const src = read('src-tauri/src/hotkey.rs');
  assert.match(src, /fn spawn_show_recovery/);
  assert.match(src, /from_millis\(300\)/);
  assert.match(src, /LAST-RESORT 60ms ramp/);
  const overlaySites = (src.match(/spawn_show_recovery\(app_handle, ShowKind::Overlay\(opened_payload\.clone\(\)\), overlay_gen\)/g) || []).length;
  const mainSites = (src.match(/spawn_show_recovery\(app_handle, ShowKind::Main, enlarged_gen\)/g) || []).length;
  assert.equal(overlaySites, 1, 'overlay show path watchdog');
  assert.equal(mainSites, 2, 'both enlarged show paths watchdog');
  assert.match(src, /let _ = app2\.emit\("overlay-opened", payload\)/);
  assert.match(src, /last_resort_ramp_uncloak\(&app2, &kind, gen\)/);
});

// ── C1: single-instance overlay cloaks first ─────────────────────────
test('v25-C1 second-launch overlay show is cloak-first', () => {
  const src = read('src-tauri/src/lib.rs');
  const branch = src.slice(src.indexOf('} else if let Some(win) = app.get_webview_window("overlay")'));
  assert.match(branch, /set_window_cloaked\(&win, true\);\s*\n\s*let _ = win\.show\(\);/);
});

// ── C2: boot-relative timestamps ─────────────────────────────────────
test('v25-C2 boot instant anchors webview-ready, first-present, uncloak', () => {
  const hotkey = read('src-tauri/src/hotkey.rs');
  assert.match(hotkey, /fn note_process_boot/);
  assert.match(hotkey, /fn ms_since_boot/);
  assert.match(hotkey, /T\+\{\}ms/);
  const lib = read('src-tauri/src/lib.rs');
  assert.match(lib, /note_process_boot\(\)/);
  assert.match(lib, /\[BOOT\] webview-ready/);
  const vib = read('src-tauri/src/vibrancy.rs');
  assert.match(vib, /ms_since_boot/);
});
