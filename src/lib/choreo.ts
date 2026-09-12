import { getCurrentWindow, PhysicalSize } from '@tauri-apps/api/window';
import { invoke } from '@tauri-apps/api/core';

/* ADDENDUM v19: Delete-and-replace choreography with reference implementation.
   ALL window show, hide and resize lives here. Nothing else in src/ may
   resize or show/hide windows directly (grep-enforced). */

const win = getCurrentWindow();
const html = () => document.documentElement;
const raf2 = () => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r())));
const once = (el: Element, ev: string) => new Promise<void>(r => el.addEventListener(ev, () => r(), { once: true }));
const timer = (ms: number) => new Promise<void>(r => setTimeout(r, ms));
const race = (p: Promise<void>, ms: number) => Promise.race([p, timer(ms)]);
let busy = false, pending: null | 'compact' | 'expanded' = null;

export const SIZES = {
  compact: { w: 680, h: 440 },
  expanded: { w: 1020, h: 560 },
} as const;

export type ChoreoMode = 'compact' | 'expanded';

export async function setShow(shell: HTMLElement, visible: boolean) {
  if (visible) {
    html().dataset.painted = '0';
    trace('setShow(true): showing (cloaked)');
    // Warn-only stall watchdog: a stuck gate must scream, never blind-show.
    // Uses trace() (proven pipe) AND reportViolation so the stall is always
    // terminal-visible even if one sink fails.
    const stall = window.setTimeout(() => {
      trace('setShow(true): STALLED before ack_present (show/raf2/ack?)');
      reportViolation('I1', 'setShow(true) stalled before ack_present (show/raf2/ack?)');
    }, 3000);
    try {
      // Rust already showed the window (cloaked); this JS-side show is
      // belt-and-braces. It must never fail the show: surface the error
      // loudly and continue, since Rust-side show already happened.
      await win.show().catch((e: unknown) => {
        trace(`setShow(true): win.show() rejected (continuing): ${String(e)}`);
      });
      trace('setShow(true): shown, forcing repaint');
      void shell.offsetWidth;              // force repaint
      await raf2();                        // two presented frames
      trace('setShow(true): 2 rAF done, acking present');
      html().dataset.painted = '1';
      await invoke('choreo_ack_present');  // Rust uncloaks ONLY here
      trace('setShow(true): acked, fading in');
      html().classList.remove('wm-hidden');// 90ms fade-in
    } finally {
      window.clearTimeout(stall);
    }
  } else {
    trace('setShow(false): fading out');
    html().classList.add('wm-hidden');   // 90ms fade-out
    await race(once(html(), 'transitionend'), 120);
    await invoke('choreo_hide_done');    // Rust: cloak, then hide
    trace('setShow(false): hide done');
  }
}

export async function setMode(shell: HTMLElement, mode: 'compact' | 'expanded',
                              size: { w: number; h: number }) {
  if (shell.dataset.mode === mode) return;
  if (busy) { pending = mode; return; }  // spam-safe: last intent wins
  busy = true;
  try {
    // t0 ONE TASK: mask + content-out
    trace(`setMode(${mode}): t0 mask+content-out`);
    html().classList.add('wm-mask');
    shell.classList.add('content-out');
    await race(once(shell, 'transitionend'), 70);
    // t1 ONE TASK: invisible swap + SYNCHRONOUS resize
    trace(`setMode(${mode}): t1 swap+resize`);
    shell.dataset.mode = mode;
    await win.setSize(new PhysicalSize(size.w, size.h));
    // t2: new-size raster
    await raf2();
    // t3 ONE TASK: unmask + content-in
    trace(`setMode(${mode}): t3 unmask+content-in`);
    html().classList.remove('wm-mask');
    shell.classList.add('content-in');
    await race(once(shell, 'transitionend'), 120);
  } finally {                              // stuck-proof cleanup, always
    shell.classList.remove('content-out', 'content-in');
    html().classList.remove('wm-mask');
    busy = false;
    if (pending) { const m = pending; pending = null; setMode(shell, m, SIZES[m]); }
  }
}

// ── Log-only invariant diagnostics (F0: nothing visual ever renders) ──

let bootTraced = false;

function trace(msg: string): void {
  try {
    if (!bootTraced) {
      bootTraced = true;
      console.log('[CHOREO] v19 reference frontend loaded');
    }
    invoke('log_client_event', { event: `[CHOREO] ${msg}` }).catch(() => {});
  } catch { /* tracing must never break choreography */ }
}

export function reportViolation(id: string, message: string): void {
  console.error(`CANARY ${id}`, message);
  invoke('choreo_log_canary', { invariant: id, detail: message }).catch(() => {});
}

// ── STEP 2 SELF-TEST (dev-only, Ctrl+Alt+Shift+T) ──
// Runs 10 show/hide + 10 mode toggles while rAF-sampling:
// (a) layout-root count === 1 always; (b) whenever #content opacity < 1,
// html.wm-mask present; (c) no visible frame before data-painted="1" during
// show; (d) no class left over after each cycle.

export async function runChoreoSelfTest(shell: HTMLElement): Promise<boolean> {
  const htmlEl = html();
  const content = shell.querySelector('#content') as HTMLElement | null;
  const failures: string[] = [];
  let sampling = true;
  let showInFlight = false;

  const sampler = () => {
    if (!sampling) return;
    try {
      const roots = document.querySelectorAll('.shell[data-mode]').length;
      if (roots !== 1) failures.push(`layout-root count=${roots}, expected 1`);
      const op = content ? parseFloat(getComputedStyle(content).opacity || '1') : 1;
      if (op < 1 && !htmlEl.classList.contains('wm-mask') && !htmlEl.classList.contains('wm-hidden')) {
        failures.push(`#content opacity=${op} without wm-mask`);
      }
      if (showInFlight && !htmlEl.classList.contains('wm-hidden') && htmlEl.dataset.painted !== '1') {
        failures.push('visible before data-painted="1" during show');
      }
    } catch { /* sampling must never break the test */ }
    requestAnimationFrame(sampler);
  };
  requestAnimationFrame(sampler);

  const assertClean = (stage: string) => {
    const leftover: string[] = [];
    if (htmlEl.classList.contains('wm-mask')) leftover.push('wm-mask');
    if (shell.classList.contains('content-out')) leftover.push('content-out');
    if (shell.classList.contains('content-in')) leftover.push('content-in');
    if (leftover.length > 0) failures.push(`${stage}: leftover classes: ${leftover.join(',')}`);
  };

  try {
    for (let i = 0; i < 10; i++) {
      showInFlight = true;
      await setShow(shell, true);
      showInFlight = false;
      assertClean(`show[${i}]`);
      await setShow(shell, false);
      assertClean(`hide[${i}]`);
    }
    await setShow(shell, true);
    for (let i = 0; i < 10; i++) {
      const mode = i % 2 === 0 ? 'expanded' : 'compact';
      await setMode(shell, mode as ChoreoMode, SIZES[mode as ChoreoMode]);
      assertClean(`mode[${i}]=${mode}`);
    }
    await setMode(shell, 'expanded', SIZES.expanded);
  } catch (e) {
    failures.push(`exception: ${String(e)}`);
  } finally {
    sampling = false;
    showInFlight = false;
  }

  const pass = failures.length === 0;
  const summary = `CHOREO SELF-TEST: ${pass ? 'PASS' : `FAIL (${failures.slice(0, 8).join(' | ')})`}`;
  console.log(summary);
  invoke('choreo_log_canary', {
    invariant: 'SELFTEST',
    detail: pass ? 'PASS with zero violations' : `FAIL: ${failures.slice(0, 8).join(' | ')}`,
  }).catch(() => {});
  return pass;
}
