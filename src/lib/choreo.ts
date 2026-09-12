import { invoke } from '@tauri-apps/api/core';

/**
 * ADDENDUM v15: Choreography as a single invariant-enforced module (merge-proof).
 *
 * Consolidates ALL window show/hide/resize/fade for overlay, library, settings.
 * Enforces Invariants I1 through I7:
 *   I1: Window becomes visible ONLY after (load complete AND data-painted="1" AND two rAFs).
 *       No time-based show fallback, ever (timeouts only warn in DEV).
 *   I2: Window size may change ONLY while content layer opacity == 0 (content-out complete),
 *       and setSize is SYNCHRONOUS in the same task as the opacity-0 commit.
 *   I3: Exactly one layout root mounted at all times (no snapshot/ghost layers).
 *   I4: Fade target per mode: Glass -> html element; Solid -> #root.
 *   I5: Cold gate (data-painted-<layout>) applies ONLY to the FIRST-EVER expand of a layout.
 *       Collapse is NEVER gated (raster is warm).
 *   I6: Text/label changes swap INSTANTLY: no opacity/transform transitions on text nodes.
 *   I7: Watchdog 250ms force-finalizes stuck states; dev OSD canary flashes red corner.
 */

export type InvariantId = 'I1' | 'I2' | 'I3' | 'I4' | 'I5' | 'I6' | 'I7';

export interface InvariantViolation {
  id: InvariantId;
  message: string;
  timestamp: number;
}

const violations: InvariantViolation[] = [];

/**
 * Reports an invariant violation. Logs console.error and triggers dev OSD canary badge.
 */
export function reportViolation(id: InvariantId, message: string): void {
  const v: InvariantViolation = { id, message, timestamp: performance.now() };
  violations.push(v);
  if (violations.length > 100) violations.shift();

  console.error(`[CHOREO INVARIANT VIOLATION ${id}] ${message}`);

  if (typeof document !== 'undefined') {
    flashCanaryBadge(id);
  }
}

export function getViolations(): readonly InvariantViolation[] {
  return violations;
}

export function clearViolations(): void {
  violations.length = 0;
}

function flashCanaryBadge(id: InvariantId): void {
  try {
    let canary = document.getElementById('carbon-choreo-canary');
    if (!canary) {
      canary = document.createElement('div');
      canary.id = 'carbon-choreo-canary';
      canary.setAttribute('data-testid', 'choreo-canary');
      canary.style.cssText = `
        position: fixed;
        top: 0;
        right: 0;
        width: 14px;
        height: 14px;
        background: #ff0044;
        z-index: 2147483647;
        pointer-events: none;
        border-bottom-left-radius: 4px;
        box-shadow: 0 0 8px rgba(255, 0, 68, 0.9);
        transition: opacity 200ms linear;
      `;
      document.body?.appendChild(canary);
    }
    canary.setAttribute('data-last-violation', id);
    canary.style.opacity = '1';
    canary.style.display = 'block';

    window.setTimeout(() => {
      if (canary) canary.style.opacity = '0';
    }, 2000);
  } catch {}
}

// ── Invariant I3: Single Layout Root ──

export function assertLayoutRoot(): boolean {
  if (typeof document === 'undefined') return true;
  const roots = document.querySelectorAll(
    '[data-carbon-layout-root], [data-carbon-layout-layer="overlay"]'
  );
  if (roots.length > 1) {
    reportViolation('I3', `Expected exactly 1 live layout root mounted, found ${roots.length}`);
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

  html.classList.add('wm-hiding', 'wm-hidden');

  let cancelled = false;
  let finished = false;

  const finish = () => {
    if (cancelled || finished) return;
    finished = true;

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
  let lastSentSize: boolean | null = null;

  // Dedicated central setSize call: ONLY called within choreo.ts
  const setWindowPreviewSize = (expanded: boolean) => {
    if (lastSentSize === expanded) return;
    lastSentSize = expanded;

    // Verify Invariant I2: content layer opacity must be 0
    const pane = options.previewPaneRef.current;
    if (pane) {
      const style = window.getComputedStyle(pane);
      const isVeiled =
        pane.classList.contains('snap-veil') ||
        pane.classList.contains('preview-out') ||
        options.previewPhaseRef.current === 'out' ||
        options.previewPhaseRef.current === 'snap';
      if (!isVeiled && style.opacity !== '0' && parseFloat(style.opacity) > 0.05) {
        reportViolation(
          'I2',
          `Window size change called while content layer opacity is not 0 (opacity=${style.opacity})`
        );
      }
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

    document.documentElement.classList.remove('wm-resizing');
    if (options.previewPaneRef.current) {
      options.previewPaneRef.current.classList.remove('snap-veil', 'preview-out');
    }

    const prevPhase = options.previewPhaseRef.current;
    const resolvedTarget = typeof targetState === 'boolean' ? targetState : options.targetPreviewOpenRef.current;
    options.previewOpenRef.current = resolvedTarget;
    options.targetPreviewOpenRef.current = resolvedTarget;
    options.setPreviewOpen(resolvedTarget);
    setWindowPreviewSize(resolvedTarget);

    options.previewPhaseRef.current = 'idle';
    options.setPreviewPhase('idle');
    if (options.recordTransition) {
      options.recordTransition(prevPhase, 'idle', `finalize(${resolvedTarget})`);
    }
    requestAnimationFrame(assertLayoutRoot);
  };

  const toggle = (next: boolean) => {
    // If an in-flight transition exists, instantly finalize current phase first
    if (options.previewPhaseRef.current !== 'idle') {
      finalize();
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

    // Invariant I7: 250ms Watchdog timer
    if (watchdogId) window.clearTimeout(watchdogId);
    watchdogId = window.setTimeout(() => {
      reportViolation('I7', 'Preview transition watchdog triggered (>250ms)');
      finalize(next);
    }, 250);

    const html = document.documentElement;

    if (next) {
      // ── EXPAND PATH (Compact -> Expanded Preview) ──
      // 1. Commit opacity 0 on preview pane
      options.previewPhaseRef.current = 'snap';
      options.setPreviewPhase('snap');
      if (options.recordTransition) {
        options.recordTransition('idle', 'snap', 'open-snap');
      }

      options.previewPaneRef.current?.classList.add('snap-veil');

      // 2. Invariant I2: setSize SYNCHRONOUS in the same task as opacity-0 commit
      options.previewOpenRef.current = true;
      options.setPreviewOpen(true);
      setWindowPreviewSize(true);

      // 3. Invariant I5: Cold gate applies ONLY to first-ever expand
      const isColdExpand = html.getAttribute('data-painted-expanded') !== '1';

      if (isColdExpand) {
        html.classList.add('wm-resizing');
        let snapTicks = 0;
        const waitColdTicks = () => {
          rafId = requestAnimationFrame(() => {
            snapTicks += 1;
            if (snapTicks < 2) {
              waitColdTicks();
              return;
            }
            // Double rAF completed: stamp cold gate attribute, release mask & veil
            html.setAttribute('data-painted-expanded', '1');
            html.classList.remove('wm-resizing');
            options.previewPaneRef.current?.classList.remove('snap-veil');

            const prev = options.previewPhaseRef.current;
            options.previewPhaseRef.current = 'in';
            options.setPreviewPhase('in');
            if (options.recordTransition) {
              options.recordTransition(prev, 'in', 'cold-content-in');
            }

            timerId = window.setTimeout(() => {
              options.previewPhaseRef.current = 'idle';
              options.setPreviewPhase('idle');
              if (watchdogId) {
                window.clearTimeout(watchdogId);
                watchdogId = null;
              }
              timerId = null;
              requestAnimationFrame(assertLayoutRoot);
            }, 130);
          });
        };
        waitColdTicks();
      } else {
        // Warm expand: immediate next frame lifts veil
        rafId = requestAnimationFrame(() => {
          options.previewPaneRef.current?.classList.remove('snap-veil');

          const prev = options.previewPhaseRef.current;
          options.previewPhaseRef.current = 'in';
          options.setPreviewPhase('in');
          if (options.recordTransition) {
            options.recordTransition(prev, 'in', 'warm-content-in');
          }

          timerId = window.setTimeout(() => {
            options.previewPhaseRef.current = 'idle';
            options.setPreviewPhase('idle');
            if (watchdogId) {
              window.clearTimeout(watchdogId);
              watchdogId = null;
            }
            timerId = null;
            requestAnimationFrame(assertLayoutRoot);
          }, 130);
        });
      }
    } else {
      // ── COLLAPSE PATH (F2.2: content-out 60ms -> SYNCHRONOUS setSize -> two rAF -> content-in 100ms) ──
      // Invariant I5: Collapse is NEVER gated
      const prev = options.previewPhaseRef.current;
      options.previewPhaseRef.current = 'out';
      options.setPreviewPhase('out');
      options.previewPaneRef.current?.classList.add('preview-out');
      if (options.recordTransition) {
        options.recordTransition(prev, 'out', 'collapse-out');
      }

      timerId = window.setTimeout(() => {
        // Invariant I2: Content layer is opacity 0, setSize called SYNCHRONOUSLY
        options.previewPaneRef.current?.classList.add('snap-veil');
        options.previewOpenRef.current = false;
        options.setPreviewOpen(false);
        setWindowPreviewSize(false);

        options.previewPhaseRef.current = 'snap';
        options.setPreviewPhase('snap');

        // Two rAFs post-collapse
        let collapseTicks = 0;
        const waitCollapseTicks = () => {
          rafId = requestAnimationFrame(() => {
            collapseTicks += 1;
            if (collapseTicks < 2) {
              waitCollapseTicks();
              return;
            }

            options.previewPhaseRef.current = 'in';
            options.setPreviewPhase('in');

            timerId = window.setTimeout(() => {
              options.previewPaneRef.current?.classList.remove('snap-veil', 'preview-out');
              options.previewPhaseRef.current = 'idle';
              options.setPreviewPhase('idle');
              if (watchdogId) {
                window.clearTimeout(watchdogId);
                watchdogId = null;
              }
              timerId = null;
              requestAnimationFrame(assertLayoutRoot);
            }, 100);
          });
        };
        waitCollapseTicks();
      }, 60);
    }
  };

  return { toggle, finalize };
}
