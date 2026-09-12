import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

/**
 * ADDENDUM v18: Single-shell Tab swap + present-ack show + log-only canary
 *
 * Consolidates ALL window show/hide/resize/fade for overlay, library, settings.
 * Enforces Invariants I1 through I7:
 *   I1: Window becomes visible ONLY after (load complete AND data-painted="1" AND two rAFs).
 *       No time-based show fallback, ever (timeouts only warn in DEV).
 *   I2: Window size may change ONLY while content layer opacity == 0 (content-out complete),
 *       'mask' present whenever content opacity < 1, and setSize is SYNCHRONOUS in same task.
 *   I3: Exactly one layout root mounted at all times (no snapshot/ghost layers).
 *   I4: Fade target per mode: Glass -> html element; Solid -> #root.
 *   I5: Cold gate applies ONLY to the FIRST-EVER expand of a layout.
 *   I6: Text/label changes swap INSTANTLY: no opacity/transform transitions on text nodes.
 *   I7: Watchdog 250ms force-finalizes stuck states; log-only canary (silence is proof).
 */

export type InvariantId = 'I1' | 'I2' | 'I3' | 'I4' | 'I5' | 'I6' | 'I7';

export interface InvariantViolation {
  id: InvariantId;
  message: string;
  timestamp: number;
}

const violations: InvariantViolation[] = [];

/**
 * Reports an invariant violation. Emits console.error("CANARY I<n>", detail) + Rust log line.
 * F0: Nothing visual ever renders for diagnostics.
 */
export function reportViolation(id: InvariantId, message: string): void {
  const v: InvariantViolation = { id, message, timestamp: performance.now() };
  violations.push(v);
  if (violations.length > 100) violations.shift();

  console.error(`CANARY ${id}`, message);

  if (typeof window !== 'undefined') {
    invoke('choreo_log_canary', { invariant: id, detail: message }).catch(() => {});
  }
}

export function getViolations(): readonly InvariantViolation[] {
  return violations;
}

export function clearViolations(): void {
  violations.length = 0;
}

function getWindowLabel(): string {
  if (typeof window === 'undefined') return 'overlay';
  try {
    return getCurrentWindow().label || 'overlay';
  } catch {
    return 'overlay';
  }
}

if (typeof window !== 'undefined') {
  listen<string>('choreo-hide-fallback', (e) => {
    console.warn(`[choreo] hide fallback triggered for ${e.payload} (cloaked flash-safe)`);
  }).catch(() => {});

  // F3 Show sequence: win.show() WHILE CLOAKED -> Rust sends "choreo:present-check"
  // -> JS forces a repaint (void root.offsetWidth; toggle transform), waits TWO rAFs, replies ack(token=N)
  listen<number>('choreo:present-check', (e) => {
    const token = e.payload;

    // 1. Force a repaint: toggle transform on #root and force reflow
    const root = document.getElementById('root');
    if (root) {
      root.style.transform = root.style.transform === 'translateZ(0.01px)' ? 'translateZ(0px)' : 'translateZ(0.01px)';
      void root.offsetWidth;
    }

    // 2. Wait TWO rAFs, reply ack(token=N) with monotonically increasing token
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        document.documentElement.dataset.painted = '1';
        invoke('choreo_present_ack', {
          windowLabel: getWindowLabel(),
          token,
        }).catch(console.error);
      });
    });
  }).catch(() => {});
}

// ── Invariant I3: Single Layout Root (F1: Exactly one shell forever) ──

export function assertLayoutRoot(): boolean {
  if (typeof document === 'undefined') return true;
  const roots = document.querySelectorAll(
    '.shell[data-mode], [data-carbon-layout-root]'
  );
  if (roots.length !== 1) {
    const rootDetails = Array.from(roots).map((el, i) => {
      const tag = el.tagName.toLowerCase();
      const id = el.id ? `#${el.id}` : '';
      const cls = el.className ? `.${String(el.className).trim().split(/\s+/).filter(Boolean).join('.')}` : '';
      return `[${i}] <${tag}${id}${cls}>`;
    }).join(', ');
    const msg = `Expected exactly 1 live layout root mounted, found ${roots.length}: ${rootDetails || '(none)'}`;
    reportViolation('I3', msg);
    return false;
  }
  return true;
}

// ── Invariant I4: Fade Target Per Mode ──

export function getWindowMaterial(): 'glass' | 'solid' {
  if (typeof document === 'undefined') return 'glass';
  const mat = document.documentElement.dataset.material;
  return mat === 'solid' ? 'solid' : 'glass';
}

export function getFadeTarget(): HTMLElement {
  const html = document.documentElement;
  return html.dataset.material === 'solid'
    ? (document.getElementById('root') ?? html)
    : html;
}

// ── Invariant I1: Window Show & Paint Gate ──

export function initPaintGate(): () => void {
  if (typeof document === 'undefined') return () => {};
  const html = document.documentElement;
  html.dataset.painted = '0';
  let firstFrame = requestAnimationFrame(() => {
    firstFrame = requestAnimationFrame(() => {
      html.dataset.painted = '1';
    });
  });
  return () => cancelAnimationFrame(firstFrame);
}

let showEpoch = 0;

export function executeWindowShow(
  windowName: 'overlay' | 'main' | 'settings',
  onRevealed?: () => void
): () => void {
  const epoch = ++showEpoch;
  const html = document.documentElement;
  const started = performance.now();
  let framesSinceShow = 0;
  let warned = false;
  let cancelled = false;

  // I1: window stays .wm-hidden until gate opens
  html.classList.remove('wm-hiding');
  if (!html.classList.contains('wm-hidden')) {
    html.classList.add('wm-hidden', 'no-anim');
    void html.offsetWidth;
    html.classList.remove('no-anim');
  }

  let rafId: number | null = null;

  const wait = () => {
    rafId = requestAnimationFrame(() => {
      if (cancelled || epoch !== showEpoch) return;
      framesSinceShow += 1;

      const windowLoaded = document.readyState === 'complete';
      const isPainted = html.dataset.painted === '1';

      // I1: ONLY after (load complete AND data-painted="1" AND two rAFs)
      if (windowLoaded && isPainted && framesSinceShow >= 2) {
        assertLayoutRoot();

        // Release native DWM cloak gate first
        const paintedCmd = windowName === 'overlay' ? 'overlay_painted' : 'enlarged_painted';
        invoke(paintedCmd).catch(() => {});
        invoke('choreo_notify_painted', { windowLabel: windowName }).catch(() => {});

        // Lift .wm-hidden
        html.classList.remove('wm-hiding', 'wm-hidden');

        if (windowName === 'overlay') {
          invoke('overlay_phase_ack', { phase: 'shown' }).catch(() => {});
        }

        if (onRevealed) onRevealed();
        return;
      }

      // No time-based fallback ever! (Timeouts may only warn in DEV)
      if (import.meta.env.DEV && !warned && performance.now() - started > 3000) {
        console.warn(
          `[choreo] ${windowName} window paint gate stayed closed >3s (load=${windowLoaded}, painted=${isPainted}, frames=${framesSinceShow})`
        );
        warned = true;
      }

      wait();
    });
  };

  wait();

  return () => {
    cancelled = true;
    if (rafId) cancelAnimationFrame(rafId);
  };
}

// ── Invariant I4: Window Hide ──

export function executeWindowHide(
  windowName: 'overlay' | 'main' | 'settings',
  onFinished?: () => void
): { cancel: () => void } {
  const html = document.documentElement;

  if (windowName === 'overlay') {
    invoke('overlay_phase_ack', { phase: 'hiding' }).catch(() => {});
  }

  // F1.1: Re-arm data-painted to "0" across hide
  html.dataset.painted = '0';
  html.classList.add('wm-hiding', 'wm-hidden');

  let cancelled = false;
  let finished = false;

  const finish = () => {
    if (cancelled || finished) return;
    finished = true;

    html.dataset.painted = '0';
    html.classList.remove('wm-hiding');
    if (windowName === 'overlay') {
      invoke('overlay_phase_ack', { phase: 'hidden' }).catch(() => {});
      invoke('hide_overlay').catch(console.error);
    } else if (windowName === 'main') {
      invoke('hide_enlarged').catch(console.error);
    }
    if (onFinished) onFinished();
  };

  const timer = window.setTimeout(finish, 90);

  return {
    cancel: () => {
      if (cancelled || finished) return;
      cancelled = true;
      finished = true;
      window.clearTimeout(timer);
      html.classList.remove('wm-hiding');
    },
  };
}

// ── Invariants I2, I5, I7 & F2.2: Preview Layout Sizing ──

export type PreviewPhase = 'idle' | 'out' | 'snap' | 'in';

export interface LayoutTransitionController {
  toggle: (targetExpanded: boolean) => void;
  finalize: (targetState?: boolean) => void;
}

/**
 * Creates an invariant-enforced layout transition manager for the overlay preview.
 * Enforces:
 *   I2: setSize called ONLY while content layer opacity == 0, SYNCHRONOUS in same task.
 *   I5: Cold gate applied ONLY on first-ever expand; collapse is NEVER gated.
 *   I7: 250ms watchdog force-finalizes with canary alert if stuck.
 *   F2.2: Collapse: content-out (60ms) -> SYNCHRONOUS setSize(compact) -> two rAF -> content-in (100ms).
 */
export function createPreviewLayoutController(options: {
  shellRef?: React.RefObject<HTMLDivElement | null>;
  previewPaneRef: React.RefObject<HTMLDivElement | null>;
  previewOpenRef: React.MutableRefObject<boolean>;
  targetPreviewOpenRef: React.MutableRefObject<boolean>;
  previewPhaseRef: React.MutableRefObject<PreviewPhase>;
  setPreviewOpen: (open: boolean) => void;
  setPreviewPhase: (phase: PreviewPhase) => void;
  recordTransition?: (from: PreviewPhase, to: PreviewPhase, trigger: string) => void;
}): LayoutTransitionController {
  let timerId: number | null = null;
  let rafId: number | null = null;
  let watchdogId: number | null = null;
  let sampleRafId: number | null = null;
  let transitionEndCleanup: (() => void) | null = null;
  let lastSentSize: boolean | null = null;

  const getShell = (): HTMLElement | null => {
    return options.shellRef?.current || (typeof document !== 'undefined' ? document.querySelector('.shell') : null);
  };

  const startLayoutRootSampling = () => {
    if (sampleRafId) cancelAnimationFrame(sampleRafId);
    const sample = () => {
      assertLayoutRoot();
      // Runtime assertion: 'mask' present whenever content opacity < 1 during protocol; violation = CANARY I2
      const phase = options.previewPhaseRef.current;
      if (phase === 'out' || phase === 'snap') {
        const html = document.documentElement;
        if (!html.classList.contains('mask') && !html.classList.contains('wm-resizing')) {
          reportViolation('I2', "'mask' present whenever content opacity < 1 during protocol");
        }
      }
      if (options.previewPhaseRef.current !== 'idle') {
        sampleRafId = requestAnimationFrame(sample);
      } else {
        sampleRafId = null;
      }
    };
    sampleRafId = requestAnimationFrame(sample);
  };

  // Dedicated central setSize call: ONLY called within choreo.ts
  const setWindowPreviewSize = (expanded: boolean) => {
    if (lastSentSize === expanded) return;
    lastSentSize = expanded;

    // Runtime assertion: 'mask' present whenever content opacity < 1 during protocol; violation = CANARY I2
    const html = document.documentElement;
    if (!html.classList.contains('mask') && !html.classList.contains('wm-resizing')) {
      reportViolation('I2', "'mask' present whenever content opacity < 1 during protocol");
    }

    // Call Rust native resize via choreo shim
    invoke('set_overlay_preview', { enabled: expanded }).catch(console.error);
  };

  const finalize = (targetState?: boolean) => {
    if (timerId) {
      window.clearTimeout(timerId);
      timerId = null;
    }
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
    if (watchdogId) {
      window.clearTimeout(watchdogId);
      watchdogId = null;
    }
    if (sampleRafId) {
      cancelAnimationFrame(sampleRafId);
      sampleRafId = null;
    }
    if (transitionEndCleanup) {
      transitionEndCleanup();
      transitionEndCleanup = null;
    }

    const html = document.documentElement;
    const shell = getShell();
    html.classList.remove('mask', 'wm-resizing');
    shell?.classList.remove('content-out', 'content-in');
    if (options.previewPaneRef.current) {
      options.previewPaneRef.current.classList.remove('snap-veil', 'preview-out');
    }

    const prevPhase = options.previewPhaseRef.current;
    const resolvedTarget = typeof targetState === 'boolean' ? targetState : options.targetPreviewOpenRef.current;
    const targetMode = resolvedTarget ? 'expanded' : 'compact';
    if (shell) shell.dataset.mode = targetMode;
    options.previewOpenRef.current = resolvedTarget;
    options.targetPreviewOpenRef.current = resolvedTarget;
    options.setPreviewOpen(resolvedTarget);
    if (resolvedTarget !== lastSentSize) {
      setWindowPreviewSize(resolvedTarget);
    }

    options.previewPhaseRef.current = 'idle';
    options.setPreviewPhase('idle');
    if (options.recordTransition) {
      options.recordTransition(prevPhase, 'idle', `finalize(${resolvedTarget})`);
    }
    assertLayoutRoot();
  };

  const toggle = (next: boolean) => {
    // If an in-flight transition exists, cleanly cancel any pending work
    if (options.previewPhaseRef.current !== 'idle') {
      if (timerId) {
        window.clearTimeout(timerId);
        timerId = null;
      }
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      if (watchdogId) {
        window.clearTimeout(watchdogId);
        watchdogId = null;
      }
      if (transitionEndCleanup) {
        transitionEndCleanup();
        transitionEndCleanup = null;
      }
    }

    const isReduced =
      typeof window !== 'undefined' &&
      window.matchMedia &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches;

    if (isReduced) {
      finalize(next);
      return;
    }

    options.targetPreviewOpenRef.current = next;

    // F2.3: layout-root count === 1 sampled every rAF during Tab toggles
    startLayoutRootSampling();

    // Invariant I7: 250ms Watchdog timer (accommodates high-frequency burst spam via clean cancellation)
    if (watchdogId) window.clearTimeout(watchdogId);
    watchdogId = window.setTimeout(() => {
      reportViolation('I7', 'Preview transition watchdog triggered (>250ms)');
      finalize(next);
    }, 250);

    const html = document.documentElement;
    const shell = getShell();

    // F2 Protocol:
    // t0 (one task): shell.classList.add('content-out'), html.classList.add('mask')
    html.classList.add('mask');
    html.classList.add('wm-resizing');
    shell?.classList.add('content-out');
    options.previewPaneRef.current?.classList.add('preview-out');
    const prev = options.previewPhaseRef.current;
    options.previewPhaseRef.current = 'out';
    options.setPreviewPhase('out');
    if (options.recordTransition) {
      options.recordTransition(prev, 'out', next ? 'expand-out' : 'collapse-out');
    }

    let t1Triggered = false;

    // t1 (on content-out transitionend or 60ms fallback):
    const commitT1 = () => {
      if (t1Triggered) return;
      t1Triggered = true;
      if (transitionEndCleanup) {
        transitionEndCleanup();
        transitionEndCleanup = null;
      }
      if (timerId) {
        window.clearTimeout(timerId);
        timerId = null;
      }

      // F4 Runtime assertion: 'mask' present whenever content opacity < 1 during protocol; violation = CANARY I2
      if (!html.classList.contains('mask') && !html.classList.contains('wm-resizing')) {
        reportViolation('I2', "'mask' present whenever content opacity < 1 during protocol");
      }

      // shell.dataset.mode = target (layout swaps INVISIBLE)
      const targetMode = next ? 'expanded' : 'compact';
      if (shell) shell.dataset.mode = targetMode;
      options.previewPaneRef.current?.classList.add('snap-veil');
      options.previewOpenRef.current = next;
      options.setPreviewOpen(next);

      // window.setSize(targetSize) - SYNCHRONOUS, same task
      setWindowPreviewSize(next);
      if (next) {
        setWindowPreviewSize(true);
      } else {
        setWindowPreviewSize(false);
      }

      options.previewPhaseRef.current = 'snap';
      options.setPreviewPhase('snap');
      if (options.recordTransition) {
        options.recordTransition('out', 'snap', next ? 'expand-snap' : 'collapse-snap');
      }

      // t2: two requestAnimationFrame ticks (new-size raster landed)
      let snapTicks = 0;
      const waitSnapTicks = () => {
        rafId = requestAnimationFrame(() => {
          snapTicks += 1;
          if (snapTicks < 2) {
            waitSnapTicks();
            return;
          }

          const startContentIn = () => {
            // t3 (one task): html.classList.remove('mask'); shell.classList.add('content-in')
            html.classList.remove('mask');
            html.classList.remove('wm-resizing');
            shell?.classList.remove('content-out');
            options.previewPaneRef.current?.classList.remove('snap-veil', 'preview-out');
            shell?.classList.add('content-in');

            // Step 4: Content-in (100ms, translateX settle)
            options.previewPhaseRef.current = 'in';
            options.setPreviewPhase('in');
            if (options.recordTransition) {
              options.recordTransition('snap', 'in', next ? 'expand-in' : 'collapse-in');
            }

            let t4Triggered = false;
            let inTransitionEndCleanup: (() => void) | null = null;

            const commitT4 = () => {
              if (t4Triggered) return;
              t4Triggered = true;
              if (inTransitionEndCleanup) {
                inTransitionEndCleanup();
                inTransitionEndCleanup = null;
              }
              if (timerId) {
                window.clearTimeout(timerId);
                timerId = null;
              }

              // t4: on content-in end remove classes; state=idle
              shell?.classList.remove('content-in');
              options.previewPhaseRef.current = 'idle';
              options.setPreviewPhase('idle');
              if (watchdogId) {
                window.clearTimeout(watchdogId);
                watchdogId = null;
              }
              assertLayoutRoot();
            };

            const onInTransitionEnd = (evt: TransitionEvent) => {
              if (evt.target === shell && evt.propertyName === 'opacity') {
                commitT4();
              }
            };
            shell?.addEventListener('transitionend', onInTransitionEnd);
            inTransitionEndCleanup = () => {
              shell?.removeEventListener('transitionend', onInTransitionEnd);
            };

            timerId = window.setTimeout(() => {
              commitT4();
            }, 100);
          };

          // Invariant I5 & F2.2: Cold gate applies ONLY to first-ever expand.
          const isColdExpand = next && html.getAttribute('data-painted-expanded') !== '1';
          if (isColdExpand) {
            html.setAttribute('data-painted-expanded', '1');
            requestAnimationFrame(() => {
              startContentIn();
            });
          } else {
            startContentIn();
          }
        });
      };
      waitSnapTicks();
    };

    const onOutTransitionEnd = (evt: TransitionEvent) => {
      if (evt.target === shell && evt.propertyName === 'opacity') {
        commitT1();
      }
    };
    shell?.addEventListener('transitionend', onOutTransitionEnd);
    transitionEndCleanup = () => {
      shell?.removeEventListener('transitionend', onOutTransitionEnd);
    };

    // 60ms content-out timeout for t1
    timerId = window.setTimeout(() => {
      commitT1();
    }, 60);
  };

  return { toggle, finalize };
}
