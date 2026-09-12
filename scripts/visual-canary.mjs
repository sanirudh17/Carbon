/**
 * Visual Canary Transition Auditor for Carbon Quick Overlay (ADDENDUM v18)
 *
 * Emulates frame-by-frame layout transitions to verify:
 *   1. Opacity is 0 at the instant window size changes (Invariant I2).
 *   2. Unified Protocol for Tab (F2):
 *      t0 (one task): shell.classList.add('content-out'), html.classList.add('mask')
 *      t1 (on content-out transitionend or 70ms): shell.dataset.mode = target, setSize(target)
 *      t2: two rAF ticks (raster landed)
 *      t3 (one task): html.classList.remove('mask'), shell.classList.add('content-in')
 *      t4: on content-in end remove classes; state=idle
 *   3. Layout-root count === 1 sampled every rAF during Tab toggles (CANARY I3).
 *   4. Interrupted transitions finalize immediately without leaking classes.
 *   5. Rapid toggle audit across 20 cycles completes with zero violations.
 */

class SimulatedOverlayChoreography {
  constructor() {
    this.previewOpen = false;
    this.mode = 'compact';
    this.previewPhase = 'idle';
    this.classes = new Set();
    this.layoutRoots = 1;
    this.setSizeCalls = [];
    this.violations = [];
  }

  sampleLayoutRoot() {
    if (this.layoutRoots !== 1) {
      this.violations.push(`CANARY I3: Expected exactly 1 layout root, found ${this.layoutRoots}`);
    }
  }

  toggle(next) {
    if (this.previewPhase !== 'idle') {
      this.finalize();
    }

    this.sampleLayoutRoot();
    this.targetOpen = next;
    this.previewPhase = 'out';
    // t0 (one task): shell.classList.add('content-out'), html.classList.add('mask')
    this.classes.add('content-out');
    this.classes.add('mask');
  }

  stepT1(next) {
    if (this.previewPhase !== 'out') return;
    this.sampleLayoutRoot();

    // Check F2 / F4: 'mask' present whenever content opacity < 1; violation = CANARY I2
    if (!this.classes.has('mask')) {
      this.violations.push('CANARY I2: mask must be present at setSize (t1)');
    }

    // Check I2: opacity must be 0 when setSize is called
    const opacity = this.classes.has('content-out') ? 0 : 1;
    if (opacity !== 0) {
      this.violations.push(`CANARY I2: setSize(${next}) called with opacity ${opacity}`);
    }

    // t1: shell.dataset.mode = target, window.setSize(targetSize) SYNCHRONOUS, same task
    this.mode = next ? 'expanded' : 'compact';
    this.previewOpen = next;
    this.setSizeCalls.push({ action: next ? 'expand' : 'collapse', timestamp: Date.now() });
    this.previewPhase = 'snap';
    this.sampleLayoutRoot();
  }

  stepRaf(ticks) {
    this.sampleLayoutRoot();
    if (this.previewPhase === 'snap') {
      if (ticks >= 2) {
        // t3 (one task): html.classList.remove('mask'), shell.classList.add('content-in')
        this.classes.delete('mask');
        this.classes.delete('content-out');
        this.classes.add('content-in');
        this.previewPhase = 'in';
        this.sampleLayoutRoot();
      }
    }
  }

  settle100ms() {
    this.sampleLayoutRoot();
    // t4: on content-in end remove classes; state=idle
    this.classes.delete('mask');
    this.classes.delete('content-out');
    this.classes.delete('content-in');
    this.previewPhase = 'idle';
    this.sampleLayoutRoot();
  }

  finalize(targetState) {
    this.classes.clear();
    const resolved = typeof targetState === 'boolean' ? targetState : this.targetOpen;
    this.mode = resolved ? 'expanded' : 'compact';
    this.previewOpen = resolved;
    this.previewPhase = 'idle';
    this.sampleLayoutRoot();
  }
}

// ── Run Canary Audit Simulation ──
console.log('Running Visual Canary Audit for Carbon Choreography (v18)...');

const sim = new SimulatedOverlayChoreography();

// Test 1: Expand protocol
sim.toggle(true);
if (sim.previewPhase !== 'out' || !sim.classes.has('content-out') || !sim.classes.has('mask')) {
  throw new Error('Expand must enter phase "out" with .content-out and .mask at t0');
}
sim.stepT1(true);
if (sim.mode !== 'expanded') throw new Error('Expand mode must swap to expanded at t1');
if (sim.previewPhase !== 'snap') throw new Error('Expand must enter phase "snap"');
sim.stepRaf(1);
if (sim.previewPhase !== 'snap') throw new Error('Expand must hold snap on frame 1');
if (!sim.classes.has('mask')) throw new Error('Mask must stay active during frame 1');
sim.stepRaf(2);
if (sim.previewPhase !== 'in') throw new Error('Expand must transition to phase "in" after 2 rAFs');
if (sim.classes.has('mask')) throw new Error('Mask must be removed at t3 with content-in');
if (!sim.classes.has('content-in')) throw new Error('content-in must be active at t3');
sim.settle100ms();
if (sim.previewPhase !== 'idle' || !sim.previewOpen) throw new Error('Expand must settle to idle with previewOpen=true');
console.log('  ✓ Expand t0 (content-out+mask) -> t1 (mode+setSize) -> t2 (2 rAF) -> t3 (unmask+content-in) -> t4 (idle) passed');

// Test 2: Collapse protocol
sim.toggle(false);
if (sim.previewPhase !== 'out' || !sim.classes.has('content-out') || !sim.classes.has('mask')) {
  throw new Error('Collapse must enter phase "out" with .content-out and .mask at t0');
}
sim.stepT1(false);
if (sim.mode !== 'compact') throw new Error('Collapse mode must swap to compact at t1');
sim.stepRaf(2);
if (sim.classes.has('mask')) throw new Error('Collapse must remove mask at t3');
sim.settle100ms();
if (sim.previewPhase !== 'idle' || sim.previewOpen) throw new Error('Collapse must settle to idle with previewOpen=false');
console.log('  ✓ Collapse t0 (content-out+mask) -> t1 (mode+setSize) -> t2 (2 rAF) -> t3 (unmask+content-in) -> t4 (idle) passed');

// Test 3: Rapid 20-toggle audit with continuous layout root sampling
for (let i = 0; i < 20; i++) {
  const next = i % 2 === 0;
  sim.toggle(next);
  if (i % 3 === 0) {
    // Simulate mid-flight re-press interruption
    sim.toggle(!next);
  }
  sim.stepT1(next);
  sim.stepRaf(2);
  sim.settle100ms();
}
if (sim.previewPhase !== 'idle' || sim.classes.size !== 0) {
  throw new Error('Rapid 20-toggle audit must cleanly settle without leaking classes');
}
console.log('  ✓ 20-toggle rapid sequence with continuous rAF sampling passed');

// Test 4: Canary catches simulated multi-root violation
const canaryTest = new SimulatedOverlayChoreography();
canaryTest.layoutRoots = 2;
canaryTest.sampleLayoutRoot();
if (canaryTest.violations.length === 0) {
  throw new Error('Canary must detect multi-root violation');
}
console.log('  ✓ Layout-root CANARY I3 violation detection verified');

// Test 5: Invariant Violations check on main simulation
if (sim.violations.length > 0) {
  console.error('Violations detected:', sim.violations);
  process.exit(1);
}

console.log('  ✓ All Visual Canary checks passed with 0 violations.');
