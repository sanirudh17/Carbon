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

  // v26-B1: veils apply in the same task as the layout swap; the native
  // resize lands after two rAFs (no timed content-out wait).
  assert.ok(
    content.includes('setWindowPreviewSize(next, snapId);'),
    'Snap must synchronously request the native resize with its generation'
  );
  assert.ok(
    content.includes("classList.add('preview-out', 'snap-veil')"),
    'Tab must veil instantaneously in the toggle task (zero transitions)'
  );
  assert.ok(
    content.includes('rafId = requestAnimationFrame(() => {') &&
    content.includes('rafId = requestAnimationFrame(() => {'),
    'Two nested rAFs must land the raster before the synchronous resize'
  );
  assert.ok(
    content.includes('setWindowPreviewSize(true, snapGen)'),
    'Finalize path must pass the generation to native resizes'
  );
});

test('ADDENDUM v15 - Invariant I4: hide fades #content only (v26-A3 supersedes html/#root fades)', () => {
  const cssPath = path.join(SRC_DIR, 'index.css');
  const cssContent = fs.readFileSync(cssPath, 'utf-8');

  assert.ok(
    cssContent.includes('html:not([data-material="solid"]).wm-hiding'),
    'CSS must keep a glass wm-hiding rule (pointer-events gate, no opacity fade)'
  );
  assert.ok(
    !cssContent.includes('transition: opacity 90ms'),
    'CSS must not fade html/#root on hide (acrylic white-fallback risk)'
  );
  assert.ok(
    cssContent.includes('transition: opacity 70ms linear'),
    'CSS must fade #content 70ms on hide'
  );
});

test('ADDENDUM v15 - Invariant I5: zero-transition protocol needs no cold gate (v26-B1 retires the stamp)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');

  assert.ok(
    !content.includes('isColdExpand'),
    'choreo.ts must not branch on a cold-expand gate (veils are instantaneous)'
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

test('ADDENDUM v15 - Invariant I7: 300ms watchdog and Canary alerts on violation (v26-D1)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');

  assert.ok(
    content.includes('carbon-choreo-canary'),
    'choreo.ts must create/flash carbon-choreo-canary badge on violation'
  );
  assert.ok(
    content.includes('reportViolation'),
    'choreo.ts must have reportViolation function'
  );
  assert.ok(
    content.includes('const WATCHDOG_MS = 300;'),
    'choreo.ts must have a 300ms watchdog timer (ack-loss fallback)'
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

  // v26-B1: masked instant swap — no timed beats; two rAFs land the raster,
  // the ack-gated veil lift settles in one frame.
  assert.ok(
    !choreoContent.includes('Step 1: Wait 60ms'),
    'choreo.ts must not wait a timed content-out before setSize'
  );
  assert.ok(
    !choreoContent.includes('Content-in (100ms'),
    'choreo.ts must not settle content-in on a timer'
  );
});



test('FLASHFIX - Open: snap-unhide before uncloak + forced present while cloaked', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  // Gate must lift the mask with transitions snapped off BEFORE asking Rust
  // to uncloak, so uncloak can never land mid-fade over bare acrylic.
  const gateIdx = content.indexOf('framesSinceShow >= 2');
  const noAnimIdx = content.indexOf("classList.add('no-anim')");
  const paintedIdx = content.indexOf("invoke(paintedCmd)");
  assert.ok(gateIdx !== -1 && noAnimIdx > gateIdx, 'show gate must snap-unhide with no-anim');
  assert.ok(paintedIdx > noAnimIdx, 'painted ack (uncloak) must come after the snap-unhide');

  const hotkeyRsPath = path.join(SRC_TAURI_DIR, 'hotkey.rs');
  const hotkeyContent = fs.readFileSync(hotkeyRsPath, 'utf-8');
  assert.ok(
    hotkeyContent.includes('fn present_window_now'),
    'hotkey.rs must force a synchronous present while still cloaked'
  );
  assert.ok(
    hotkeyContent.includes('present_window_now(&win);'),
    'uncloak paths must present before revealing'
  );
});

test('FLASHFIX - Close: cloak-first hide so the fade plays invisibly', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(
    content.includes("invoke('cloak_window', { windowLabel: windowName })"),
    'executeWindowHide must cloak the window before fading'
  );
  const choreoRsPath = path.join(SRC_TAURI_DIR, 'choreo.rs');
  const choreoRs = fs.readFileSync(choreoRsPath, 'utf-8');
  assert.ok(
    choreoRs.includes('pub fn cloak_window'),
    'choreo.rs must expose a cloak-only command'
  );
  const libRsPath = path.join(SRC_TAURI_DIR, 'lib.rs');
  const libRs = fs.readFileSync(libRsPath, 'utf-8');
  assert.ok(
    libRs.includes('cloak_window,'),
    'lib.rs must register the cloak_window command'
  );
  // Cancel-hide must enter Showing first: the gate's painted ack only
  // uncloaks from Showing/Shown, and the window may already be cloaked.
  const qoPath = path.join(SRC_DIR, 'components', 'QuickOverlay.tsx');
  const qo = fs.readFileSync(qoPath, 'utf-8');
  const cancelIdx = qo.indexOf('overlay-cancel-hide');
  const showingIdx = qo.indexOf("overlayPhaseRef.current = 'showing'", cancelIdx);
  assert.ok(cancelIdx !== -1 && showingIdx > cancelIdx, 'cancel-hide must enter Showing before re-show gate');
});

test('FLASHFIX - Tab: veil lifts on native present-ack (gen-guarded), never on frame count', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(content.includes('notifySnapPresented'), 'controller must expose notifySnapPresented');
  assert.ok(content.includes('snapGen'), 'snaps must carry a monotonic generation');
  assert.ok(content.includes('gen !== snapGen'), 'stale acks must be ignored');
  assert.ok(
    content.includes("invoke('set_overlay_preview', { enabled: expanded, gen })"),
    'resize invoke must carry the snap generation'
  );
  assert.ok(!content.includes('waitSnapTicks'), 'fixed 2-rAF unveil must be gone');

  const choreoRsPath = path.join(SRC_TAURI_DIR, 'choreo.rs');
  const choreoRs = fs.readFileSync(choreoRsPath, 'utf-8');
  assert.ok(choreoRs.includes('struct PreviewToggled'), 'ack payload must carry enabled+gen');
  assert.ok(
    choreoRs.includes('Duration::from_millis(60)'),
    'resize must settle 60ms before presenting'
  );
  assert.ok(choreoRs.includes('RedrawWindow'), 'resize must force a synchronous present pre-ack');

  const qoPath = path.join(SRC_DIR, 'components', 'QuickOverlay.tsx');
  const qo = fs.readFileSync(qoPath, 'utf-8');
  assert.ok(
    qo.includes('notifySnapPresented(e.payload.gen)'),
    'preview-toggled listener must complete the snap from the ack'
  );
});

test('FLASHFIX2 - Main open: gated instant show (v26 retires the 150ms settle)', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(content.includes('settleMs: number = 0'), 'executeWindowShow must accept a cloaked settle');
  const appPath = path.join(SRC_DIR, 'App.tsx');
  const app = fs.readFileSync(appPath, 'utf-8');
  assert.ok(
    app.includes("executeWindowShow('main', undefined, 0, token)"),
    'main open must run the zero-delay ack gate with a real token'
  );
  assert.ok(
    !app.includes("executeWindowShow('main', undefined, 150)"),
    'no tokenless 150ms boot settle may remain (it wedged cloaked-invisible)'
  );
});

test('FLASHFIX2 - Tab expand: layout commits a frame before native resize', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  const snapIdx = content.indexOf('options.setPreviewOpen(next);');
  const rafIdx = content.indexOf('rafId = requestAnimationFrame(() => {', snapIdx);
  const sizeIdx = content.indexOf('setWindowPreviewSize(next, snapId);');
  assert.ok(snapIdx !== -1 && rafIdx > snapIdx, 'snap must set React state first');
  assert.ok(sizeIdx > rafIdx, 'native resize must follow on the next frame');
});

test('FLASHFIX2 - Tab expand: single content fade, no pane-level double animation', () => {
  const cssPath = path.join(SRC_DIR, 'index.css');
  const css = fs.readFileSync(cssPath, 'utf-8');
  const baseIdx = css.indexOf('.overlay-preview {');
  assert.ok(baseIdx !== -1, 'pane base rule exists');
  const baseBlock = css.slice(baseIdx, css.indexOf('}', css.indexOf('}', baseIdx) + 1) + 1);
  assert.ok(baseBlock.includes('transition: none;'), 'pane base must not animate (children fade once)');
  assert.ok(
    css.includes('.overlay-preview:not(.collapsed) > *'),
    'children keep their own fade-in rules'
  );
});

test('MAIN-NOSHOW - Show/hide milestones are terminal-visible', () => {
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(content.includes('traceChoreo'), 'choreo.ts must expose traceChoreo');
  assert.ok(content.includes('show gate opened'), 'show gate must trace on open');
  assert.ok(content.includes('invoking ${paintedCmd} (uncloak)'), 'painted ack must trace');
  const appPath = path.join(SRC_DIR, 'App.tsx');
  const app = fs.readFileSync(appPath, 'utf-8');
  assert.ok(app.includes('main enlarged-opened received'), 'main open must trace receipt');
  assert.ok(app.includes('main doHide start'), 'main hide must trace its trigger');
  const hotkeyRsPath = path.join(SRC_TAURI_DIR, 'hotkey.rs');
  const hotkey = fs.readFileSync(hotkeyRsPath, 'utf-8');
  assert.ok(hotkey.includes('[SHOW_MAIN] uncloaked after forced present'), 'uncloak must log its result');
  assert.ok(hotkey.includes('post-show is_visible='), 'show must log post-show visibility');
  assert.ok(hotkey.includes('[HIDE_MAIN] hide-requested gen='), 'hide requests must log their gen');
  const libRsPath = path.join(SRC_TAURI_DIR, 'lib.rs');
  assert.ok(
    fs.readFileSync(libRsPath, 'utf-8').includes('[HIDE_MAIN] hide_enlarged invoked'),
    'native hide must log its invocation'
  );
});

test('TAB-NEAT - Kids-veil closes the unveil pop-blip synchronously', () => {
  const cssPath = path.join(SRC_DIR, 'index.css');
  const css = fs.readFileSync(cssPath, 'utf-8');
  assert.ok(css.includes('#content.kids-veil .overlay-preview > *'), 'kids-veil rule must exist');
  const choreoTsPath = path.join(SRC_DIR, 'lib', 'choreo.ts');
  const content = fs.readFileSync(choreoTsPath, 'utf-8');
  assert.ok(
    content.includes("classList.add('kids-veil')"),
    'unveil must apply the kids-veil synchronously'
  );
  assert.ok(
    content.includes("classList.remove('kids-veil')"),
    'kids-veil must be released and cleaned up'
  );
});

test('TAB-NEAT - Async preview media never pops white while decoding', () => {
  const cssPath = path.join(SRC_DIR, 'index.css');
  const css = fs.readFileSync(cssPath, 'utf-8');
  assert.ok(css.includes('.overlay-preview-content img'), 'preview images need a dark placeholder');
  assert.ok(css.includes('rgba(10, 10, 12, 0.35)'), 'placeholder must be dark, never white');
});
