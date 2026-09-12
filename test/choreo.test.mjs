import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT_DIR = path.resolve(import.meta.dirname, '..');
const SRC_DIR = path.join(ROOT_DIR, 'src');
const SRC_TAURI_DIR = path.join(ROOT_DIR, 'src-tauri', 'src');

/**
 * Recursively collects all files matching extensions in a directory.
 */
function walk(dir, exts = ['.ts', '.tsx', '.js', '.jsx', '.rs', '.css']) {
  const files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== 'node_modules' && entry.name !== 'target' && entry.name !== 'dist' && entry.name !== '.git') {
        files.push(...walk(full, exts));
      }
    } else if (exts.some(ext => entry.name.endsWith(ext))) {
      files.push(full);
    }
  }
  return files;
}

test('ADDENDUM v19 STEP 0 - Deletion: setSize/.hide(/.show( match ONLY src/lib/choreo.ts', () => {
  const files = walk(SRC_DIR, ['.ts', '.tsx', '.js', '.jsx']);
  const choreoTs = path.normalize(path.join(SRC_DIR, 'lib', 'choreo.ts'));
  const pattern = /(setSize|\.hide\(|\.show\()/;
  const offenders = [];
  for (const file of files) {
    if (path.normalize(file) === choreoTs) continue;
    const content = fs.readFileSync(file, 'utf-8');
    content.split('\n').forEach((line, idx) => {
      if (pattern.test(line)) {
        offenders.push(`${path.relative(ROOT_DIR, file)}:${idx + 1}: ${line.trim().slice(0, 100)}`);
      }
    });
  }
  assert.deepEqual(
    offenders,
    [],
    `Choreography calls outside src/lib/choreo.ts:\n${offenders.join('\n')}`
  );
});

test('ADDENDUM v19 STEP 0 - Deletion: no second layout root / ghost / snapshot / crossfade layers', () => {
  const qoPath = path.join(SRC_DIR, 'components', 'QuickOverlay.tsx');
  const content = fs.readFileSync(qoPath, 'utf-8');
  for (const token of [
    '<CompactOverlay', '<ExpandedOverlay',
    'CompactShell', 'ExpandedShell',
    'prevLayout', 'oldLayout', 'layerA', 'layerB',
  ]) {
    assert.ok(
      !content.includes(token),
      `QuickOverlay.tsx must not contain second-root artifact '${token}'`
    );
  }
  assert.ok(
    !/crossfade/i.test(content),
    'QuickOverlay.tsx must not contain crossfade layers'
  );
  const layers = (content.match(/data-carbon-layout-root/g) || []).length;
  assert.equal(layers, 1, 'QuickOverlay must render exactly one data-carbon-layout-root');
});

test('ADDENDUM v19 STEP 0 - Deletion: OSD canary element fully gone', () => {
  const files = walk(SRC_DIR, ['.ts', '.tsx', '.js', '.jsx', '.css']);
  const offenders = [];
  for (const file of files) {
    const content = fs.readFileSync(file, 'utf-8');
    content.split('\n').forEach((line, idx) => {
      if (line.includes('carbon-choreo-canary') || line.includes('flashCanaryBadge')) {
        offenders.push(`${path.relative(ROOT_DIR, file)}:${idx + 1}`);
      }
    });
  }
  assert.deepEqual(offenders, [], `OSD canary remnants:\n${offenders.join('\n')}`);
});

test('ADDENDUM v19 STEP 1 - Reference setShow (present-ack show)', () => {
  const p = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const c = fs.readFileSync(p, 'utf-8');
  assert.ok(c.includes('export async function setShow(shell: HTMLElement, visible: boolean)'), 'setShow signature');
  assert.ok(c.includes("html().dataset.painted = '0';"), 'show re-arms painted=0');
  assert.ok(c.includes('await win.show()'), 'show calls win.show() while cloaked');
  assert.ok(c.includes('win.show() rejected (continuing)'), 'win.show() failure is loud and non-fatal (Rust already showed)');
  assert.ok(c.includes('void shell.offsetWidth;'), 'show forces repaint');
  assert.ok(c.includes('await raf2();'), 'show waits two presented frames');
  assert.ok(c.includes("html().dataset.painted = '1';"), 'show stamps painted=1');
  assert.ok(c.includes("await invoke('choreo_ack_present');"), 'show acks present (Rust uncloaks ONLY here)');
  assert.ok(c.includes("html().classList.remove('wm-hidden');"), 'show fades in');
  assert.ok(c.includes("html().classList.add('wm-hidden');"), 'hide fades out');
  assert.ok(c.includes("await invoke('choreo_hide_done');"), 'hide delegates to choreo_hide_done');
  assert.ok(c.includes('v19 reference frontend loaded'), 'frontend boot marker identifies the build');
  assert.ok(c.includes('setShow(true) stalled before ack_present'), 'warn-only stall watchdog (never blind-show)');
});

test('ADDENDUM v19 STEP 1 - Reference setMode (mask at t0, sync resize at t1, spam-safe)', () => {
  const p = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const c = fs.readFileSync(p, 'utf-8');
  assert.ok(c.includes("export async function setMode(shell: HTMLElement, mode: 'compact' | 'expanded',"), 'setMode signature');
  assert.ok(c.includes('if (shell.dataset.mode === mode) return;'), 'setMode no-ops when already in mode');
  assert.ok(c.includes('if (busy) { pending = mode; return; }'), 'spam-safe: last intent wins');
  assert.ok(c.includes("html().classList.add('wm-mask');"), 't0 adds wm-mask');
  assert.ok(c.includes("shell.classList.add('content-out');"), 't0 adds content-out');
  assert.ok(c.includes('shell.dataset.mode = mode;'), 't1 swaps mode invisibly');
  assert.ok(c.includes('await win.setSize(new PhysicalSize(size.w, size.h));'), 't1 SYNCHRONOUS resize');
  assert.ok(c.includes("html().classList.remove('wm-mask');"), 't3 unmasks');
  assert.ok(c.includes("shell.classList.add('content-in');"), 't3 content-in');
  assert.ok(c.includes("shell.classList.remove('content-out', 'content-in');"), 'finally cleanup');
  assert.ok(c.includes('SIZES[m]'), 'pending mode resumes via SIZES');
  assert.ok(c.includes('compact') && c.includes('680') && c.includes('1020'), 'SIZES compact 680x440 / expanded 1020x560');
});

test('ADDENDUM v19 STEP 1 - Reference CSS (only transition rules)', () => {
  const css = fs.readFileSync(path.join(SRC_DIR, 'index.css'), 'utf-8');
  assert.ok(css.includes('html.wm-hidden { opacity: 0; transition: opacity 90ms linear; }'), 'wm-hidden fade rule');
  assert.ok(css.includes('html.wm-mask') && css.includes('--glass-base: transparent;'), 'wm-mask raw acrylic rule');
  assert.ok(css.includes('#content') && css.includes('transition: opacity 60ms linear;'), '#content 60ms rule');
  assert.ok(css.includes('.shell.content-out #content { opacity: 0; }'), 'content-out rule');
  assert.ok(css.includes('.shell.content-in  #content'), 'content-in rule');
  for (const dead of ['.snap-veil', '.preview-out', 'html.wm-resizing', 'content-fading-out', 'content-fading-in']) {
    assert.ok(!css.includes(dead), `index.css must not contain dead mask rule '${dead}'`);
  }
});

test('ADDENDUM v19 STEP 1 - Rust: two commands own cloak/show/hide', () => {
  const rs = fs.readFileSync(path.join(SRC_TAURI_DIR, 'choreo.rs'), 'utf-8');
  assert.ok(rs.includes('pub fn choreo_ack_present'), 'choreo_ack_present defined');
  assert.ok(rs.includes('pub fn choreo_hide_done'), 'choreo_hide_done defined');
  assert.ok(rs.includes('set_window_cloaked(&window, false)'), 'ack uncloaks');
  assert.ok(rs.includes('hide_window_now'), 'hide funnels through shared cloak-first helper');
  assert.ok(!rs.includes('SetWindowPos') && !rs.includes('set_size'), 'choreo.rs performs no native resize');
  const lib = fs.readFileSync(path.join(SRC_TAURI_DIR, 'lib.rs'), 'utf-8');
  assert.ok(lib.includes('choreo::choreo_ack_present'), 'lib.rs registers choreo_ack_present');
  assert.ok(lib.includes('choreo::choreo_hide_done'), 'lib.rs registers choreo_hide_done');
  assert.ok(!lib.includes('choreo::choreo_set_overlay_preview'), 'deleted choreo_set_overlay_preview registration');
  assert.ok(!lib.includes('fn hide_overlay') && !lib.includes('fn hide_enlarged'), 'deleted legacy hide commands');
  assert.ok(!lib.includes('fn overlay_painted') && !lib.includes('fn enlarged_painted'), 'deleted legacy painted commands');
});

test('ADDENDUM v19 STEP 0 - Deletion: no setTimeout hide fallback in hotkey.rs', () => {
  const hs = fs.readFileSync(path.join(SRC_TAURI_DIR, 'hotkey.rs'), 'utf-8');
  assert.ok(!hs.includes('hide fallback'), 'no hide fallback strings remain');
  assert.ok(!hs.includes('choreo-hide-fallback'), 'no fallback events emitted');
  assert.ok(!hs.includes('fast native hide'), 'no bare native-hide yank remains');
  // Neither hide-request path may spawn a timer thread anymore.
  for (const fn of ['fn request_webview_overlay_hide', 'fn request_webview_enlarged_hide']) {
    const start = hs.indexOf(fn);
    assert.ok(start !== -1, `${fn} retained`);
    const end = hs.indexOf('\n}\n', start);
    const body = hs.slice(start, end);
    assert.ok(!body.includes('thread::spawn') && !body.includes('thread::sleep'), `${fn} must not spawn a timer fallback`);
  }
});

test('ADDENDUM v19 STEP 0 - Deletion: set_overlay_preview performs NO resize', () => {
  const lib = fs.readFileSync(path.join(SRC_TAURI_DIR, 'lib.rs'), 'utf-8');
  const start = lib.indexOf('fn set_overlay_preview');
  assert.ok(start !== -1, 'set_overlay_preview persists preview_enabled');
  const body = lib.slice(start, lib.indexOf('\n}\n', start));
  assert.ok(!body.includes('SetWindowPos') && !body.includes('set_size'), 'persist-only, no native resize');
});

test('ADDENDUM v19 STEP 2 - Self-test (dev-only Ctrl+Alt+Shift+T)', () => {
  const c = fs.readFileSync(path.join(SRC_DIR, 'lib', 'choreo.ts'), 'utf-8');
  assert.ok(c.includes('export async function runChoreoSelfTest'), 'runChoreoSelfTest exported');
  assert.ok(c.includes('CHOREO SELF-TEST:'), 'self-test prints CHOREO SELF-TEST PASS/FAIL');
  assert.ok(c.includes("querySelectorAll('.shell[data-mode]')"), 'self-test samples layout-root count');
  const qo = fs.readFileSync(path.join(SRC_DIR, 'components', 'QuickOverlay.tsx'), 'utf-8');
  assert.ok(qo.includes('runChoreoSelfTest'), 'QuickOverlay binds the self-test');
  assert.ok(qo.includes("e.key === 'T'"), 'self-test bound to Ctrl+Alt+Shift+T');
});

test('ADDENDUM v19 - Single shell Tab wiring in QuickOverlay', () => {
  const qo = fs.readFileSync(path.join(SRC_DIR, 'components', 'QuickOverlay.tsx'), 'utf-8');
  assert.ok(qo.includes("data-mode={previewOpen ? 'expanded' : 'compact'}"), 'shell data-mode binding');
  assert.ok(qo.includes('void setMode(shell, mode, SIZES[mode]);'), 'toggle drives setMode');
  assert.ok(qo.includes("invoke('set_overlay_preview', { enabled: next })"), 'toggle persists preview_enabled');
  assert.ok(!qo.includes('snap-veil') && !qo.includes('preview-out'), 'no veil classes in JSX');
  assert.ok(!qo.includes('content-fading'), 'no fading classes in JSX');
  assert.ok(!qo.includes('preview-toggled'), 'dead preview-toggled listener removed');
});

test('ADDENDUM v19 - Backend boot marker identifies the build', () => {
  const lib = fs.readFileSync(path.join(SRC_TAURI_DIR, 'lib.rs'), 'utf-8');
  assert.ok(lib.includes('[CHOREO] v19 reference backend'), 'run() logs a v19 boot marker');
});

test('ADDENDUM v19 - I6: footer labels still swap instantly', () => {
  const css = fs.readFileSync(path.join(SRC_DIR, 'index.css'), 'utf-8');
  assert.ok(
    css.includes('transition-property: background-color, border-color, color !important;'),
    'footer transitions restricted to paint-only properties'
  );
});

test('ADDENDUM v19 - Visual Canary: frame-by-frame audit runs with zero violations', async () => {
  const canaryScript = path.join(ROOT_DIR, 'scripts', 'visual-canary.mjs');
  assert.ok(fs.existsSync(canaryScript), 'scripts/visual-canary.mjs must exist');
  await import(`file://${canaryScript.replace(/\\/g, '/')}`);
});
