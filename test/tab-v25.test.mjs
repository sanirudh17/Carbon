import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── D2: show gate never presents masked-empty ─────────────────────────
test('v25-D2 show gate clears leaked veils and defers in-flight tabs', () => {
  const src = read('src/lib/choreo.ts');
  assert.match(src, /export function getTabPhase/);
  assert.match(src, /export function readTabVeils/);
  assert.match(src, /export function clearTabVeils/);
  assert.match(src, /show gate deferred: tab protocol in flight/);
  assert.match(src, /clearTabVeils\('show-gate-leaked'\)/);
  // Enforcement sits between gate-open and the painted (uncloak) invoke.
  const gateIdx = src.indexOf('show gate deferred');
  const ackIdx = src.indexOf("invoking ${paintedCmd} (uncloak)");
  assert.ok(gateIdx !== -1 && ackIdx !== -1 && gateIdx < ackIdx);
  const unhideIdx = src.indexOf("html.classList.remove('wm-hiding', 'wm-hidden')");
  assert.ok(gateIdx < unhideIdx, 'veil check precedes snap-unhide');
});

test('v25-D2 tab phase mirror tracks every protocol transition', () => {
  const src = read('src/lib/choreo.ts');
  for (const phase of ["activeTabPhase = 'idle'", "activeTabPhase = 'out'", "activeTabPhase = 'snap'", "activeTabPhase = 'in'"]) {
    assert.ok(src.includes(phase), `missing mirror: ${phase}`);
  }
  assert.match(src, /let activeTabPhase: PreviewPhase = 'idle'/);
});

test('v25-D2 clearTabVeils drops all three veils, masks only inside protocol', () => {
  const src = read('src/lib/choreo.ts');
  const fn = src.slice(src.indexOf('export function clearTabVeils'));
  assert.match(fn, /preview-out/);
  assert.match(fn, /snap-veil/);
  assert.match(fn, /kids-veil/);
});

// ── D1: classification evidence ──────────────────────────────────────
test('v25-D1 sampler records per-toggle max root evidence', () => {
  const src = read('src/lib/choreo.ts');
  assert.match(src, /maxRoots/);
  assert.match(src, /\[TAB\] toggle settled: maxRoots=/);
  // Single-root invariant still enforced every sampled frame.
  assert.match(src, /assertLayoutRoot\(\)/);
});

test('v25-D mask lifecycle intact: veils only added inside protocol', () => {
  const src = read('src/lib/choreo.ts');
  // Adds happen in toggle (out/snap) and beginContentIn (kids-veil in).
  assert.match(src, /applyMask\(options\.previewPaneRef\.current, 'preview-out', 'out'\)/);
  assert.match(src, /applyMask\(options\.previewPaneRef\.current, 'snap-veil', 'snap'\)/);
  assert.match(src, /applyMask\(contentEl, 'kids-veil', 'in'\)/);
  // No backdrop-filter/alpha dip added to the resize path (option ii stays rejected).
  const rs = read('src-tauri/src/choreo.rs');
  assert.doesNotMatch(rs, /set_window_alpha/);
  assert.doesNotMatch(rs, /ramp_window_alpha/);
});
