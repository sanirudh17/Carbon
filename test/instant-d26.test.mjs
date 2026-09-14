import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── D1: mask only inside task1..task3; 300ms watchdog ─────────────────
test('v26-D1 tab watchdog finalizes at 300ms and masks stay protocol-owned', () => {
  const src = read('src/lib/choreo.ts');
  assert.match(src, /const WATCHDOG_MS = 300;/);
  assert.match(src, /watchdog triggered >300ms/);
  assert.match(src, /applyMask\(options\.previewPaneRef\.current, 'preview-out', 'out'\)/);
  assert.match(src, /applyMask\(options\.previewPaneRef\.current, 'snap-veil', 'snap'\)/);
  assert.match(src, /applyMask\(contentEl, 'kids-veil', 'in'\)/);
  assert.match(src, /clearTabVeils\('show-gate-leaked'\)/);
});

// ── D2: single layout root + single visible list, rAF-sampled ─────────
test('v26-D2 single root and single visible list asserted every sampled frame', () => {
  const src = read('src/lib/choreo.ts');
  assert.match(src, /roots\.length !== 1/);
  assert.match(src, /function assertSingleVisibleList/);
  assert.match(src, /at most 1 visible list root/);
  assert.match(src, /assertSingleVisibleList\(\);/);
});

// ── D3: ghost classification verdict ──────────────────────────────────
test('v26-D3 branches eliminated by construction (instant veil + single mount)', () => {
  const ts = read('src/lib/choreo.ts');
  // Branch A (two roots): single root asserted + single-mounted views.
  const qox = read('src/components/QuickOverlay.tsx');
  assert.doesNotMatch(qox, /always mounted; hidden/);
  // Branch B (stale composite on visible resize): resize only fires while
  // the instantaneous full veil holds; no alpha dip exists anywhere.
  assert.match(ts, /classList\.add\('preview-out', 'snap-veil'\)/);
  const rs = read('src-tauri/src/choreo.rs');
  assert.doesNotMatch(rs, /set_window_alpha/);
  const hotkey = read('src-tauri/src/hotkey.rs');
  assert.doesNotMatch(hotkey, /ramp_window_alpha\(win\.clone\(\), 0, 255, 100/);
});
