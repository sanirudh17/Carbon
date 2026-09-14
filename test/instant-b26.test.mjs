import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── B1: masked instant swap, zero transitions ─────────────────────────
test('v26-B1 tab protocol has no timed beats (instant veil, nested rAF, one-frame settle)', () => {
  const src = read('src/lib/choreo.ts');
  assert.doesNotMatch(src, /Step 1: Wait 60ms/);
  assert.doesNotMatch(src, /Content-in \(100ms/);
  assert.doesNotMatch(src, /timerId/);
  assert.doesNotMatch(src, /isColdExpand/);
  // Two nested rAFs land the raster before the synchronous resize.
  assert.match(src, /requestAnimationFrame\(\(\) => \{\s*\n\s*rafId = requestAnimationFrame/);
  // Veils apply in the same task as the layout swap.
  assert.match(src, /classList\.add\('preview-out', 'snap-veil'\)/);
});

test('v26-B1 veil lift is ack-gated and settles in one frame', () => {
  const src = read('src/lib/choreo.ts');
  assert.match(src, /notifySnapPresented/);
  assert.match(src, /kids-veil.*one frame/s);
});

// ── B2: single mounted list/searchbar roots ───────────────────────────
test('v26-B2 overlay mounts exactly one list and one searchbar', () => {
  const src = read('src/components/QuickOverlay.tsx');
  assert.match(src, /\{tab === 'clips' && \(\s*\n\s*<div className="overlay-list">/);
  assert.match(src, /\{tab === 'snippets' && \(\s*\n\s*<div className="overlay-list sn-overlay-list">/);
  assert.match(src, /\{tab === 'clips' && \(\s*\n\s*<div className="searchbar has-app-filter">/);
  assert.match(src, /\{tab === 'snippets' && \(\s*\n\s*<div className="searchbar sn-searchbar">/);
  assert.doesNotMatch(src, /overlay-list \$\{tab/);
});

// ── B3: opacity transitions deleted on preview panes ───────────────────
test('v26-B3 no opacity/transform transitions on preview content', () => {
  const css = read('src/index.css');
  assert.doesNotMatch(css, /\.overlay-preview > \* \{\s*\n\s*opacity: 0;\s*\n\s*transform/);
  assert.doesNotMatch(css, /content-fading-(out|in)/);
  assert.doesNotMatch(css, /\.preview-inner \{\s*\n(?:.*\n){0,8}\s*transition:/);
  // Hide fade (A3) and hover easings survive.
  assert.match(css, /transition: opacity 70ms linear/);
  assert.match(css, /\.paste-menu-item:hover/);
});
