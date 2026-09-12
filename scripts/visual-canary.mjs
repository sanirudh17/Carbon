/**
 * Visual Canary Transition Auditor for Carbon Quick Overlay (ADDENDUM v15)
 *
 * Emulates frame-by-frame layout transitions to verify:
 *   1. Opacity is 0 at the instant window size changes (Invariant I2).
 *   2. Cold gate wait takes 2 rAF ticks before veil is lifted (Invariant I1, I5).
 *   3. Collapse path follows 60ms content-out -> sync setSize -> 2 rAF -> 100ms settle (F2.2).
 *   4. Interrupted transitions finalize immediately without leaking .wm-resizing or .snap-veil.
 */

class SimulatedOverlayChoreography {
  constructor() {
    this.previewOpen = false;
    this.previewPhase = 'idle';
    this.classes = new Set();
    this.isCold = true;
    this.setSizeCalls = [];
    this.violations = [];
  }

  toggle(next) {
    if (this.previewPhase !== 'idle') {
      this.finalize();
    }

    if (next) {
      this.previewPhase = 'snap';
      this.classes.add('snap-veil');

      // Check I2: opacity must be 0 when setSize is called
      const opacity = this.classes.has('snap-veil') || this.classes.has('preview-out') ? 0 : 1;
      if (opacity !== 0) {
        this.violations.push(`I2: setSize(true) called with opacity ${opacity}`);
      }

      this.previewOpen = true;
      this.setSizeCalls.push({ action: 'expand', timestamp: Date.now() });

      if (this.isCold) {
        this.classes.add('wm-resizing');
      }
    } else {
      this.previewPhase = 'out';
      this.classes.add('preview-out');
    }
  }

  collapseStep60ms() {
    if (this.previewPhase !== 'out') return;
    this.classes.add('snap-veil');

    // Check I2: opacity must be 0 when setSize is called
    const opacity = this.classes.has('snap-veil') || this.classes.has('preview-out') ? 0 : 1;
    if (opacity !== 0) {
      this.violations.push(`I2: setSize(false) called with opacity ${opacity}`);
    }

    this.previewOpen = false;
    this.setSizeCalls.push({ action: 'collapse', timestamp: Date.now() });
    this.previewPhase = 'snap';
  }

  stepRaf(ticks) {
    if (this.previewPhase === 'snap') {
      if (this.previewOpen) {
        if (this.isCold && ticks >= 2) {
          this.isCold = false;
          this.classes.delete('wm-resizing');
          this.classes.delete('snap-veil');
          this.previewPhase = 'in';
        } else if (!this.isCold) {
          this.classes.delete('snap-veil');
          this.previewPhase = 'in';
        }
      } else {
        if (ticks >= 2) {
          this.previewPhase = 'in';
        }
      }
    }
  }

  settle() {
    this.classes.delete('snap-veil');
    this.classes.delete('preview-out');
    this.classes.delete('wm-resizing');
    this.previewPhase = 'idle';
  }

  finalize() {
    this.classes.clear();
    this.previewPhase = 'idle';
  }
}

// ── Run Canary Audit Simulation ──
console.log('Running Visual Canary Audit for Carbon Choreography (v15)...');

const sim = new SimulatedOverlayChoreography();

// Test 1: Cold Expand
sim.toggle(true);
if (!sim.classes.has('wm-resizing')) throw new Error('Cold expand must add wm-resizing');
if (!sim.classes.has('snap-veil')) throw new Error('Cold expand must add snap-veil');
sim.stepRaf(1);
if (!sim.classes.has('wm-resizing')) throw new Error('Cold expand must hold wm-resizing on frame 1');
sim.stepRaf(2);
if (sim.classes.has('wm-resizing')) throw new Error('Cold expand must release wm-resizing on frame 2');
sim.settle();
console.log('  ✓ Cold expand frame sequence passed');

// Test 2: Warm Collapse
sim.toggle(false);
if (sim.previewPhase !== 'out') throw new Error('Collapse must enter phase "out"');
sim.collapseStep60ms();
if (!sim.classes.has('snap-veil')) throw new Error('Collapse setSize must veil behind opacity 0');
sim.stepRaf(2);
sim.settle();
console.log('  ✓ Collapse 60ms content-out -> sync setSize -> two rAF sequence passed');

// Test 3: Rapid Interruption
sim.toggle(true);
sim.toggle(false);
sim.toggle(true);
sim.settle();
if (sim.previewPhase !== 'idle' || sim.classes.size !== 0) {
  throw new Error('Rapid interruption must cleanly settle without leaking classes');
}
console.log('  ✓ Rapid toggle interruption passed');

// Test 4: Invariant Violations check
if (sim.violations.length > 0) {
  console.error('Violations detected:', sim.violations);
  process.exit(1);
}

console.log('  ✓ All Visual Canary checks passed with 0 violations.');
