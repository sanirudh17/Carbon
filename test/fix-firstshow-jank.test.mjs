import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── Cold-start claim handshake ───────────────────────────────────────
test('fix-firstshow: rust exposes claim_pending_show for late listeners', () => {
  const hotkey = read('src-tauri/src/hotkey.rs');
  assert.match(hotkey, /fn claim_pending_show/);
  assert.match(hotkey, /LAST_OVERLAY_OPENED/);
  assert.match(hotkey, /late listener claimed pending show/);
  assert.match(hotkey, /remember_overlay_opened\(&opened_payload\)/);
  const lib = read('src-tauri/src/lib.rs');
  assert.match(lib, /hotkey::claim_pending_show/);
  assert.match(lib, /remember_overlay_opened\(&payload\)/);
});

test('fix-firstshow: both windows claim on mount and run the identical gate', () => {
  const qo = read('src/components/QuickOverlay.tsx');
  assert.match(qo, /handleOverlayOpened/);
  assert.match(qo, /claim_pending_show', \{ windowLabel: 'overlay' \}/);
  assert.match(qo, /Claimed pending overlay show/);
  const app = read('src/App.tsx');
  assert.match(app, /claim_pending_show', \{ windowLabel: 'main' \}/);
  assert.match(app, /claimed pending show/);
});

// ── Identical-data render bail ───────────────────────────────────────
test('fix-jank: list re-fetch bails when identity is unchanged', () => {
  const qo = read('src/components/QuickOverlay.tsx');
  assert.match(qo, /itemSigRef/);
  assert.match(qo, /snSigRef/);
  assert.match(qo, /if \(sig === itemSigRef\.current\)/);
  assert.match(qo, /if \(sig === snSigRef\.current\) return;/);
});

// ── Offscreen row skip ───────────────────────────────────────────────
test('fix-jank: rows skip offscreen rendering with stable intrinsic size', () => {
  const css = read('src/index.css');
  assert.match(css, /content-visibility: auto;/);
  assert.match(css, /contain-intrinsic-size: auto 48px;/);
});
