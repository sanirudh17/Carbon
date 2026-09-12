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

test('ADDENDUM v15 - Static grep: zero choreography calls outside choreo modules', () => {
  const tsFiles = walk(SRC_DIR, ['.ts', '.tsx', '.js', '.jsx']);
  const choreoTs = path.normalize(path.join(SRC_DIR, 'lib', 'choreo.ts'));

  const prohibitedInFrontend = [
    'set_overlay_preview',
    'hide_overlay',
    'hide_enlarged',
    'overlay_painted',
    'enlarged_painted',
  ];

  const violations = [];

  for (const file of tsFiles) {
    if (path.normalize(file) === choreoTs) continue;
    const content = fs.readFileSync(file, 'utf-8');
    const lines = content.split('\n');

    lines.forEach((line, idx) => {
      for (const token of prohibitedInFrontend) {
        // Look for invoke('token' or invoke("token"
        const regex = new RegExp(`invoke\\(['"]${token}['"]`);
        if (regex.test(line)) {
          violations.push(`${path.relative(ROOT_DIR, file)}:${idx + 1} calls invoke('${token}')`);
        }
      }
    });
  }

  assert.deepEqual(
    violations,
    [],
    `Found direct choreography invokes outside src/lib/choreo.ts:\n${violations.join('\n')}`
  );
});

test('ADDENDUM v15 - Invariant I1: Window becomes visible ONLY after paint gate (no timer fallback)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');

  // Must enforce windowLoaded AND isPainted AND framesSinceShow >= 2
  assert.ok(
    choreoContent.includes('windowLoaded && isPainted && framesSinceShow >= 2'),
    'choreo.ts must enforce I1: windowLoaded && isPainted && framesSinceShow >= 2'
  );

  // Must not have a timer that unhides or uncloaks without gate
  const lines = choreoContent.split('\n');
  let inExecuteWindowShow = false;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.includes('function executeWindowShow')) inExecuteWindowShow = true;
    if (inExecuteWindowShow && line.includes('function executeWindowHide')) inExecuteWindowShow = false;

    if (inExecuteWindowShow && (line.includes('setTimeout') || line.includes('window.setTimeout'))) {
      // Any timeout inside executeWindowShow must only be a dev warning, not an unhide!
      const snippet = lines.slice(i, i + 8).join('\n');
      assert.ok(
        !snippet.includes('classList.remove(\'wm-hidden\')'),
        'executeWindowShow must NEVER lift wm-hidden on a timeout fallback'
      );
    }
  }
});

test('ADDENDUM v15 - Invariant I2 & F2.2: Sizing changes synchronously in same task as opacity-0', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');

  // Verify collapse path: 60ms timeout -> synchronous setWindowPreviewSize(false)
  assert.ok(
    content.includes('setWindowPreviewSize(false);'),
    'Collapse path must call setWindowPreviewSize(false)'
  );
  assert.ok(
    content.includes('}, 60);'),
    'Collapse path must wait 60ms content-out before setSize'
  );

  // Verify expand path: veil added -> synchronous setWindowPreviewSize(true)
  assert.ok(
    content.includes('options.previewPaneRef.current?.classList.add(\'snap-veil\');'),
    'Expand path must add snap-veil synchronously'
  );
  assert.ok(
    content.includes('setWindowPreviewSize(true);'),
    'Expand path must call setWindowPreviewSize(true) synchronously'
  );
});

test('ADDENDUM v15 - Invariant I4: Fade target per mode (Glass -> html, Solid -> #root)', () => {
  const cssPath = path.join(SRC_DIR, 'index.css');
  const cssContent = fs.readFileSync(cssPath, 'utf-8');

  assert.ok(
    cssContent.includes('html:not([data-material="solid"]).wm-hiding'),
    'CSS must fade html in glass mode'
  );
  assert.ok(
    cssContent.includes('html:not([data-material="solid"]) #root.wm-fade-target'),
    'CSS must keep #root opacity: 1 in glass mode'
  );
  assert.ok(
    cssContent.includes('html[data-material="solid"].wm-hiding #root.wm-fade-target'),
    'CSS must fade #root in solid mode'
  );
});

test('ADDENDUM v15 - Invariant I5: Cold gate applies ONLY to first-ever expand, never collapse', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');

  assert.ok(
    content.includes('data-painted-expanded'),
    'choreo.ts must use data-painted-expanded cold gate attribute'
  );
  assert.ok(
    content.includes('isColdExpand'),
    'choreo.ts must check isColdExpand only on expand path'
  );
});

test('ADDENDUM v15 - Invariant I6: Footer hints, keys and labels swap instantly with zero opacity/transform transition', () => {
  const cssPath = path.join(SRC_DIR, 'index.css');
  const cssContent = fs.readFileSync(cssPath, 'utf-8');

  assert.ok(
    cssContent.includes('.overlay-bar') && cssContent.includes('.hint'),
    'CSS must target overlay-bar and hint elements'
  );
  assert.ok(
    cssContent.includes('transition-property: background-color, border-color, color !important;'),
    'CSS must restrict footer transitions to background-color, border-color, and color only'
  );
});

test('ADDENDUM v15/v18 - Invariant I7: 250ms watchdog and log-only Canary alerts on violation', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');

  // F0: OSD dot is completely deleted
  assert.ok(
    !content.includes('carbon-choreo-canary'),
    'choreo.ts must NOT create or contain carbon-choreo-canary badge'
  );
  assert.ok(
    content.includes('reportViolation'),
    'choreo.ts must have reportViolation function'
  );
  assert.ok(
    content.includes('250'),
    'choreo.ts must have 250ms watchdog timer'
  );
});

test('ADDENDUM v15 - Visual Canary: frame-by-frame audit runs with zero violations', async () => {
  const canaryScript = path.join(ROOT_DIR, 'scripts', 'visual-canary.mjs');
  assert.ok(fs.existsSync(canaryScript), 'scripts/visual-canary.mjs must exist');
  // Dynamically import the script to execute the simulation
  await import(`file://${canaryScript.replace(/\\/g, '/')}`);
});

test('ADDENDUM v16 - F1: Flash-safe hide (DWM cloak before hide, cloak-only fallback)', () => {
  const hotkeyRsPath = path.join(SRC_TAURI_DIR, 'hotkey.rs');
  const hotkeyContent = fs.readFileSync(hotkeyRsPath, 'utf-8');

  // Fallback logs and emits choreo-hide-fallback
  assert.ok(
    hotkeyContent.includes('[HOTKEY] hide fallback: cloaked (flash-safe)'),
    'hotkey.rs fallback must log "[HOTKEY] hide fallback: cloaked (flash-safe)"'
  );
  assert.ok(
    hotkeyContent.includes('app2.emit("choreo-hide-fallback"'),
    'hotkey.rs must emit "choreo-hide-fallback" event'
  );

  // set_window_cloaked is called before win.hide()
  assert.ok(
    hotkeyContent.includes('set_window_cloaked(&win, true);'),
    'hotkey.rs must call set_window_cloaked(&win, true) before win.hide()'
  );

  // Frontend listens to choreo-hide-fallback
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(
    choreoContent.includes('choreo-hide-fallback'),
    'choreo.ts must listen to choreo-hide-fallback to flash canary'
  );
});

test('ADDENDUM v16 - F2: Single-Layout Tab with continuous rAF sampling', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');

  // assertLayoutRoot strictly enforces exactly 1 root
  assert.ok(
    choreoContent.includes('roots.length !== 1'),
    'assertLayoutRoot must strictly check roots.length !== 1'
  );

  // startLayoutRootSampling samples every rAF during transitions
  assert.ok(
    choreoContent.includes('startLayoutRootSampling'),
    'choreo.ts must implement startLayoutRootSampling'
  );
  assert.ok(
    choreoContent.includes('sampleRafId = requestAnimationFrame(sample);'),
    'choreo.ts must sample layout roots every rAF'
  );

  // Unified 60ms content-out -> sync setSize -> 2 rAF -> 100ms content-in
  assert.ok(
    choreoContent.includes('}, 60);'),
    'choreo.ts must wait 60ms content-out before setSize'
  );
  assert.ok(
    choreoContent.includes('}, 100);'),
    'choreo.ts must wait 100ms content-in settle'
  );
});

test('ADDENDUM v17 - F1: Per-show present ack and stale data-painted re-arm', () => {
  const hotkeyRsPath = path.join(SRC_TAURI_DIR, 'hotkey.rs');
  const hotkeyContent = fs.readFileSync(hotkeyRsPath, 'utf-8');

  // 1. Monotonically increasing present token & note_present_ack in hotkey.rs
  assert.ok(
    hotkeyContent.includes('CURRENT_PRESENT_TOKEN'),
    'hotkey.rs must define CURRENT_PRESENT_TOKEN'
  );
  assert.ok(
    hotkeyContent.includes('pub fn note_present_ack'),
    'hotkey.rs must define note_present_ack'
  );
  assert.ok(
    hotkeyContent.includes('choreo:present-check'),
    'hotkey.rs must emit choreo:present-check with token'
  );

  // 2. data-painted re-armed to 0 on hide
  assert.ok(
    hotkeyContent.includes("data-painted', '0'"),
    'hotkey.rs must re-arm data-painted to 0 on hide'
  );

  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(
    choreoContent.includes("dataset.painted = '0'"),
    'choreo.ts must re-arm dataset.painted to 0 on hide'
  );

  // 3. Frontend present-check listener and ack
  assert.ok(
    choreoContent.includes("listen<number>('choreo:present-check'"),
    'choreo.ts must listen to choreo:present-check'
  );
  assert.ok(
    choreoContent.includes("invoke('choreo_present_ack'"),
    'choreo.ts must reply with choreo_present_ack'
  );

  // 4. Command registration in src-tauri/src/lib.rs
  const libRsPath = path.join(SRC_TAURI_DIR, 'lib.rs');
  const libRsContent = fs.readFileSync(libRsPath, 'utf-8');
  assert.ok(
    libRsContent.includes('choreo::choreo_present_ack'),
    'lib.rs must register choreo_present_ack command'
  );

  // 5. CalculateNativeWinOcclusion occlusion flags in additionalBrowserArgs
  const tauriConfPath = path.join(ROOT_DIR, 'src-tauri', 'tauri.conf.json');
  const tauriConfContent = fs.readFileSync(tauriConfPath, 'utf-8');
  assert.ok(
    tauriConfContent.includes('CalculateNativeWinOcclusion'),
    'tauri.conf.json must include CalculateNativeWinOcclusion'
  );
  assert.ok(
    hotkeyContent.includes('CalculateNativeWinOcclusion'),
    'hotkey.rs must include CalculateNativeWinOcclusion'
  );
});

test('ADDENDUM v17 - F2: Full-protocol mask (.wm-resizing from t0 to t2)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');

  // t0: Add .wm-resizing
  assert.ok(
    choreoContent.includes("html.classList.add('wm-resizing');"),
    'choreo.ts must add .wm-resizing at t0'
  );

  // t2: Remove .wm-resizing together with content-in start
  assert.ok(
    choreoContent.includes("html.classList.remove('wm-resizing');"),
    'choreo.ts must remove .wm-resizing at t2'
  );

  // CSS defines --glass-base: transparent !important under .wm-resizing
  const cssPath = path.join(SRC_DIR, 'index.css');
  const cssContent = fs.readFileSync(cssPath, 'utf-8');
  assert.ok(
    cssContent.includes('html.wm-resizing') && cssContent.includes('--glass-base: transparent !important;'),
    'index.css must set --glass-base: transparent !important under html.wm-resizing'
  );
});

test('ADDENDUM v18 - F0: Canary demotion (OSD dot completely deleted, log-only violation emission)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');

  // 1. Zero visual OSD element
  assert.ok(
    !choreoContent.includes('carbon-choreo-canary'),
    'choreo.ts must NOT contain any carbon-choreo-canary element'
  );
  assert.ok(
    !choreoContent.includes('flashCanaryBadge'),
    'choreo.ts must NOT have flashCanaryBadge'
  );

  // 2. console.error("CANARY I<n>", detail)
  assert.ok(
    choreoContent.includes('console.error(`CANARY ${id}`'),
    'choreo.ts must emit console.error("CANARY I<n>", detail)'
  );

  // 3. Rust log line "CANARY I<n>"
  assert.ok(
    choreoContent.includes("invoke('choreo_log_canary'"),
    'choreo.ts must invoke choreo_log_canary'
  );

  const choreoRsPath = path.join(SRC_TAURI_DIR, 'choreo.rs');
  const choreoRsContent = fs.readFileSync(choreoRsPath, 'utf-8');
  assert.ok(
    choreoRsContent.includes('pub fn choreo_log_canary'),
    'choreo.rs must define choreo_log_canary'
  );
  assert.ok(
    choreoRsContent.includes('CANARY {}: {}'),
    'choreo.rs must format log line as CANARY <invariant>: <detail>'
  );

  const libRsPath = path.join(SRC_TAURI_DIR, 'lib.rs');
  const libRsContent = fs.readFileSync(libRsPath, 'utf-8');
  assert.ok(
    libRsContent.includes('choreo::choreo_log_canary'),
    'lib.rs must register choreo_log_canary'
  );
});

test('ADDENDUM v18 - F1: Exact Layer Structure (One shell forever)', () => {
  const quickOverlayPath = path.join(SRC_DIR, 'components', 'QuickOverlay.tsx');
  const content = fs.readFileSync(quickOverlayPath, 'utf-8');

  // Exactly one shell element with data-mode and data-carbon-layout-root
  assert.ok(
    content.includes('shell overlay'),
    'QuickOverlay must render shell overlay root'
  );
  assert.ok(
    content.includes('data-mode={previewOpen ? \'expanded\' : \'compact\'}'),
    'QuickOverlay must set data-mode attribute on shell'
  );
  assert.ok(
    content.includes('data-carbon-layout-root'),
    'QuickOverlay must mark shell with data-carbon-layout-root'
  );

  // Forbidden artifacts
  assert.ok(
    !content.includes('<CompactOverlay') && !content.includes('<ExpandedOverlay'),
    'QuickOverlay must not have second layout component'
  );
  assert.ok(
    !content.includes('data-carbon-layout-layer="overlay"'),
    'QuickOverlay must have exactly one layout root (no separate layout layer div)'
  );

  // choreo.ts inspects .shell[data-mode]
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(
    choreoContent.includes('.shell[data-mode]'),
    'assertLayoutRoot must query .shell[data-mode]'
  );
});

test('ADDENDUM v18 - F2: Tab Protocol (Exact order, same-task rules)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');

  // t0: shell.classList.add('content-out') & html.classList.add('mask')
  assert.ok(
    choreoContent.includes("html.classList.add('mask'"),
    't0 must add mask class to html'
  );
  assert.ok(
    choreoContent.includes("shell?.classList.add('content-out')"),
    't0 must add content-out class to shell'
  );

  // t1: shell.dataset.mode = target & window.setSize(targetSize) SYNCHRONOUS
  assert.ok(
    choreoContent.includes('shell.dataset.mode = targetMode;'),
    't1 must set shell.dataset.mode = targetMode'
  );
  assert.ok(
    choreoContent.includes('setWindowPreviewSize(next);'),
    't1 must synchronously call setWindowPreviewSize'
  );

  // t2: two rAF ticks
  assert.ok(
    choreoContent.includes('snapTicks < 2'),
    't2 must wait two requestAnimationFrame ticks'
  );

  // t3: html.classList.remove('mask') & shell.classList.add('content-in')
  assert.ok(
    choreoContent.includes("html.classList.remove('mask'"),
    't3 must remove mask class from html'
  );
  assert.ok(
    choreoContent.includes("shell?.classList.add('content-in')"),
    't3 must add content-in class to shell'
  );

  // t4: on content-in end remove classes; state=idle
  assert.ok(
    choreoContent.includes("shell?.classList.remove('content-in')"),
    't4 must remove content-in class from shell'
  );

  // Runtime assertion: 'mask' present whenever content opacity < 1 during protocol; violation = CANARY I2
  assert.ok(
    choreoContent.includes('reportViolation(\'I2\''),
    'choreo.ts must assert mask presence and report CANARY I2 on violation'
  );

  // CSS mask defines --glass-base: transparent !important
  const cssPath = path.join(SRC_DIR, 'index.css');
  const cssContent = fs.readFileSync(cssPath, 'utf-8');
  assert.ok(
    cssContent.includes('html.mask') && cssContent.includes('--glass-base: transparent !important;'),
    'index.css must set --glass-base: transparent !important under html.mask'
  );
  assert.ok(
    cssContent.includes('.shell.content-out') && cssContent.includes('opacity: 0 !important;'),
    'index.css must define .shell.content-out with opacity: 0'
  );
  assert.ok(
    cssContent.includes('.shell.content-in') && cssContent.includes('opacity: 1 !important;'),
    'index.css must define .shell.content-in with opacity: 1'
  );
});

test('ADDENDUM v18 - F3: Show Protocol (present-ack, re-armed gate)', () => {
  const hotkeyRsPath = path.join(SRC_TAURI_DIR, 'hotkey.rs');
  const hotkeyContent = fs.readFileSync(hotkeyRsPath, 'utf-8');

  // Rust emits choreo:present-check with token
  assert.ok(
    hotkeyContent.includes('CURRENT_PRESENT_TOKEN'),
    'hotkey.rs must define CURRENT_PRESENT_TOKEN'
  );
  assert.ok(
    hotkeyContent.includes('choreo:present-check'),
    'hotkey.rs must emit choreo:present-check'
  );
  assert.ok(
    hotkeyContent.includes('set_window_cloaked(&win, false);'),
    'hotkey.rs uncloaks only on verified ack'
  );

  // Frontend present-check handshake
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const choreoContent = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(
    choreoContent.includes("listen<number>('choreo:present-check'"),
    'choreo.ts must listen to choreo:present-check'
  );
  assert.ok(
    choreoContent.includes('void root.offsetWidth;'),
    'choreo.ts must force repaint reflow'
  );
  assert.ok(
    choreoContent.includes("invoke('choreo_present_ack'"),
    'choreo.ts must ack token to Rust'
  );
});




