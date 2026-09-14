import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── A1: instant uncloak, no ramp in the happy path ────────────────────
test('v26-A1 ack-gated uncloak is instant at full opacity (no ramp)', () => {
  const src = read('src-tauri/src/hotkey.rs');
  assert.match(src, /instant uncloak after forced present|uncloaked after forced present \(instant/);
  // No 100ms ramp remains on either show path.
  assert.doesNotMatch(src, /ramp_window_alpha\(win\.clone\(\), 0, 255, 100/);
  assert.match(src, /set_window_alpha\(&win, 255\);\s*\n\s*set_window_cloaked\(&win, false\)/);
});

// ── A2: 300ms retry once, then 60ms last-resort ramp ──────────────────
test('v26-A2 show watchdog retries once at 300ms, ramps 60ms only as last resort', () => {
  const src = read('src-tauri/src/hotkey.rs');
  assert.match(src, /retrying \*-opened once/);
  assert.match(src, /LAST-RESORT 60ms ramp uncloak/);
  assert.match(src, /ramp_window_alpha\(win, 0, 255, 60, gen/);
  assert.match(src, /emit\("overlay-opened", payload\)/);
  assert.match(src, /emit\("enlarged-opened", EnlargedOpenedPayload \{ token: gen \}\)/);
  // Stale generations never revive: resolution gates both waits.
  assert.match(src, /fn show_resolved/);
});

// ── A3: single 70ms hide fade, then cloak+hide ────────────────────────
test('v26-A3 hide fades content 70ms visible, then cloaks+hides', () => {
  const ts = read('src/lib/choreo.ts');
  assert.match(ts, /window\.setTimeout\(\(\) => \{\s*\n\s*invoke\('cloak_window'/);
  assert.match(ts, /, 70\);/);
  assert.doesNotMatch(ts, /Cloak FIRST/);
  const css = read('src/index.css');
  // No html/#root opacity fade remains on hide.
  assert.doesNotMatch(css, /\.wm-hiding \{\s*\n\s*opacity: 0 !important;\s*\n\s*transition: opacity 90ms/);
  assert.match(css, /transition: opacity 70ms linear/);
});

// ── A4: machine-parseable latency trace ──────────────────────────────
test('v26-A4 hotkey-to-interactable latency is trace-logged per show', () => {
  const src = read('src/lib/choreo.ts');
  assert.match(src, /\[LATENCY\] .* hotkey-to-interactable=/);
});
