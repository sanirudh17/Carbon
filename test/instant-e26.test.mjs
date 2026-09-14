import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

// ── E1: material tokens pinned to release values ──────────────────────
test('v26-E1 alpha ladder, blur strength, borders pinned to release', () => {
  const css = read('src/index.css');
  assert.match(css, /--inapp-blur: blur\(20px\) saturate\(160%\)/);
  assert.doesNotMatch(css, /--inapp-blur: blur\(20px\) saturate\(180%\)/);
  assert.match(css, /--surface-float-border: 1px solid var\(--glass-hairline\)/);
  assert.match(css, /--surface-float-highlight: inset 0 1px 0 rgba\(255, 255, 255, 0\.07\)/);
  assert.match(css, /--surface-float-highlight: inset 0 1px 0 rgba\(255, 255, 255, 0\.70\)/);
  assert.match(css, /backdrop-filter: blur\(28px\) saturate\(180%\)/);
  assert.match(css, /backdrop-filter: blur\(24px\) saturate\(180%\)/);
  assert.match(css, /border: 1px solid rgba\(255, 255, 255, 0\.08\)/);
  assert.match(css, /border-radius: 16px;/);
});

// ── E2: sheens are additive-only highlights ───────────────────────────
test('v26-E2 sheen overlays are white/black alpha only, never touch base alphas', () => {
  const css = read('src/index.css');
  assert.match(css, /--glass-sheen-a: linear-gradient\(to left top, rgba\(255, 255, 255, 0\.065\)/);
  assert.match(css, /--glass-sheen-b: linear-gradient\(to bottom,\s*\n?\s*rgba\(255, 255, 255, 0\.039\)/);
  // Additive layering over the unchanged base tint.
  assert.match(css, /background: var\(--glass-sheen-a\), var\(--glass-sheen-b\), var\(--glass-base\)/);
  assert.match(css, /background-image: var\(--glass-sheen-a\), var\(--glass-sheen-b\)/);
  // No base-tint alpha was modified to accommodate sheens.
  assert.match(css, /--glass-base: rgba\(14, 14, 16, 0\.72\)/);
  assert.match(css, /--glass-preview: rgba\(10, 10, 12, 0\.22\)/);
});

// ── E3: solid mode kills sheens (pixel-identical to release) ──────────
test('v26-E3 solid mode disables every sheen layer', () => {
  const css = read('src/index.css');
  assert.match(css, /html\[data-material="solid"\] body/);
  assert.match(css, /html\[data-material="solid"\] \.paste-dropdown-menu,/);
  assert.match(css, /background-image: none;/);
});
