import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const read = (p) => fs.readFileSync(path.join(ROOT_DIR, p), 'utf8');

const {
  RICH_CONTRAST_MIN,
  RICH_SURFACE_DARK,
  RICH_SURFACE_LIGHT,
  parseCssColor,
  contrastRatio,
  meetsContrast,
} = await import('../src/lib/richcolor.ts');

// ── B1: contrast math ────────────────────────────────────────────────
test('v25-B1 black on white is 21:1', () => {
  assert.equal(contrastRatio([0, 0, 0], [255, 255, 255]).toFixed(2), '21.00');
  assert.equal(RICH_CONTRAST_MIN, 4.5);
});

test('v25-B1 black text fails on the dark surface, passes on light paper', () => {
  assert.equal(meetsContrast('#000000', null, RICH_SURFACE_DARK), false);
  assert.equal(meetsContrast('#000000', null, RICH_SURFACE_LIGHT), true);
});

test('v25-B1 white text passes on dark, fails on light paper', () => {
  assert.equal(meetsContrast('#ffffff', null, RICH_SURFACE_DARK), true);
  assert.equal(meetsContrast('#ffffff', null, RICH_SURFACE_LIGHT), false);
});

test('v25-B1 theme ink passes on both surfaces', () => {
  assert.equal(meetsContrast('#ECECEF', null, RICH_SURFACE_DARK), true);
  assert.equal(meetsContrast('#1f2937', null, RICH_SURFACE_LIGHT), true);
});

test('v25-B1 atomic pair kept: white on explicit dark chip passes in dark mode', () => {
  assert.equal(meetsContrast('#ffffff', '#101114', RICH_SURFACE_DARK), true);
});

test('v25-B1 low-contrast pair fails: dark syntax blue on near-black', () => {
  assert.equal(meetsContrast('#1e3a8a', '#0b0d12', RICH_SURFACE_LIGHT), false);
});

test('v25-B1 unparseable colors never condemn (B2 safe default)', () => {
  assert.equal(meetsContrast('var(--x)', null, RICH_SURFACE_DARK), true);
  assert.equal(meetsContrast('currentcolor', '#fff', RICH_SURFACE_LIGHT), true);
});

test('v25-B1 parsers: hex/rgb/hsl/named agree on red', () => {
  for (const raw of ['#ff0000', '#f00', 'rgb(255,0,0)', 'hsl(0,100%,50%)', 'red']) {
    assert.deepEqual(parseCssColor(raw), { rgb: [255, 0, 0], alpha: 1 }, raw);
  }
});

// ── B wiring (static) ────────────────────────────────────────────────
test('v25-B pipeline module exists and preview uses it theme-aware', () => {
  const lib = read('src/lib/richtext.ts');
  assert.match(lib, /resolveInlineColors/);
  assert.match(lib, /sanitizeRichHtmlFragment/);
  assert.match(lib, /getResolvedCopyHtml/);
  const preview = read('src/components/ClipPreview.tsx');
  assert.match(preview, /useAppTheme/);
  assert.match(preview, /sanitizeRichHtmlFragment\(item\.html_content, theme/);
  assert.match(preview, /rich-doc-light/);
  assert.doesNotMatch(preview, /background: '#ffffff'/);
});

test('v25-B3 paper wrapper flips with theme; paste UA defaults neutralized', () => {
  const css = read('src/index.css');
  assert.match(css, /\.rich-paper\s*\{/);
  assert.match(css, /\[data-theme="light"\] \.rich-paper/);
  assert.match(css, /\.rich-paste a:not\(\[style\*="color" i\]\)/);
  assert.match(css, /\.rich-paste mark:not\(\[style\]\)/);
});

test('v25-B4 re-copy carries resolved HTML plus plain fallback', () => {
  const rust = read('src-tauri/src/lib.rs');
  assert.match(rust, /html_override: Option<String>/);
  assert.match(rust, /item\.html_content = Some\(resolved\)/);
  for (const f of ['src/components/EnlargedWindow.tsx', 'src/components/QuickOverlay.tsx']) {
    const src = read(f);
    assert.match(src, /getResolvedCopyHtml\(item\.html_content\)/);
    assert.match(src, /html_override: htmlOverride/);
  }
});
