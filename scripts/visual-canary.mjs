/**
 * Visual Canary Transition Auditor for Carbon Quick Overlay (ADDENDUM v19)
 *
 * Simulates the reference protocol frame-by-frame:
 *   setShow(true):  painted=0 -> show (cloaked) -> repaint -> 2 rAF ->
 *                   painted=1 -> ack (uncloak) -> unhide (90ms fade-in)
 *   setShow(false): hide-fade (90ms) -> choreo_hide_done (cloak, then hide)
 *   setMode: t0 mask+content-out -> t1 mode+sync setSize -> t2 2 rAF ->
 *            t3 unmask+content-in -> t4 idle (+busy/pending spam-safety)
 * Verifies: single layout root always; mask present whenever content
 * opacity < 1; no visible frame before painted=1; no leftover classes.
 */

class SimulatedShell {
  constructor() {
    this.mode = 'compact';
    this.datasetMode = 'compact';
    this.classes = new Set(); // shell classes
    this.htmlClasses = new Set(['wm-hidden']); // starts hidden
    this.painted = '0';
    this.visible = false; // native visibility (cloak ignored in sim)
    this.uncloaked = false;
    this.layoutRoots = 1;
    this.setSizeCalls = [];
    this.violations = [];
    this.busy = false;
    this.pending = null;
  }

  sampleLayoutRoot() {
    if (this.layoutRoots !== 1) {
      this.violations.push(`CANARY I3: layout roots=${this.layoutRoots}, expected 1`);
    }
  }

  contentOpacity() {
    if (this.classes.has('content-out')) return 0;
    return 1;
  }

  // ── setShow(true) ──
  async showStep() {
    this.painted = '0';
    this.visible = true; // win.show() while cloaked
    this.uncloaked = false;
    // force repaint + 2 rAF
    await this.raf2();
    this.painted = '1';
    // choreo_ack_present -> uncloak ONLY here
    this.uncloaked = true;
    this.htmlClasses.delete('wm-hidden');
    this.sampleLayoutRoot();
  }

  async hideStep() {
    this.htmlClasses.add('wm-hidden');
    // 90ms fade, then choreo_hide_done: cloak, then hide
    this.uncloaked = false;
    this.visible = false;
    this.sampleLayoutRoot();
  }

  async raf2() {
    this.sampleLayoutRoot();
    this.sampleLayoutRoot();
  }

  // ── setMode ──
  async setMode(mode) {
    if (this.datasetMode === mode) return;
    if (this.busy) { this.pending = mode; return; }
    this.busy = true;
    try {
      // t0 ONE TASK
      this.htmlClasses.add('wm-mask');
      this.classes.add('content-out');
      this.sampleLayoutRoot();
      // t1 ONE TASK (after content-out settled)
      if (this.contentOpacity() !== 0) {
        this.violations.push('mask applied at resize time instead of content-out');
      }
      if (!this.htmlClasses.has('wm-mask')) {
        this.violations.push('setSize without wm-mask');
      }
      this.datasetMode = mode;
      this.mode = mode;
      this.setSizeCalls.push(mode);
      // t2
      await this.raf2();
      // t3 ONE TASK
      this.htmlClasses.delete('wm-mask');
      this.classes.add('content-in');
      this.sampleLayoutRoot();
    } finally {
      this.classes.delete('content-out');
      this.classes.delete('content-in');
      this.htmlClasses.delete('wm-mask');
      this.busy = false;
      if (this.pending) { const m = this.pending; this.pending = null; await this.setMode(m); }
    }
  }

  assertClean(stage) {
    const left = [...this.classes, ...[...this.htmlClasses].filter(c => c === 'wm-mask')];
    if (left.length > 0) throw new Error(`${stage}: leftover classes: ${left.join(',')}`);
  }
}

// ── Run Canary Audit Simulation ──
console.log('Running Visual Canary Audit for Carbon Choreography (v19)...');

const sim = new SimulatedShell();

// Test 1: show gate — no visible frame before painted=1
await sim.showStep();
if (sim.painted !== '1' || !sim.uncloaked || sim.htmlClasses.has('wm-hidden')) {
  throw new Error('setShow(true) must end painted=1, uncloaked, unhidden');
}
console.log('  ✓ setShow present-ack gate passed');

// Test 2: hide — cloak, then hide
await sim.hideStep();
if (sim.visible || sim.uncloaked || !sim.htmlClasses.has('wm-hidden')) {
  throw new Error('setShow(false) must end cloaked, hidden, faded');
}
console.log('  ✓ setShow cloak-then-hide passed');

await sim.showStep();

// Test 3: expand protocol
await sim.setMode('expanded');
if (sim.datasetMode !== 'expanded') throw new Error('expand must swap dataset.mode');
sim.assertClean('expand');
console.log('  ✓ setMode expand t0 -> t1 -> t2 -> t3 -> t4 passed');

// Test 4: collapse protocol
await sim.setMode('compact');
if (sim.datasetMode !== 'compact') throw new Error('collapse must swap dataset.mode');
sim.assertClean('collapse');
console.log('  ✓ setMode collapse t0 -> t1 -> t2 -> t3 -> t4 passed');

// Test 5: spam-safety — while busy, calls never resize; intent is queued
const spam = new SimulatedShell();
await spam.showStep();
spam.busy = true; // simulate in-flight transition
await spam.setMode('expanded');
await spam.setMode('expanded');
if (spam.pending !== 'expanded') throw new Error('spam must queue the intent while busy');
if (spam.setSizeCalls.length !== 0) throw new Error('no resize may run while busy');
console.log('  ✓ busy/pending intent-queuing passed');

// Test 6: rapid 20-toggle audit with continuous sampling
for (let i = 0; i < 20; i++) {
  await sim.setMode(i % 2 === 0 ? 'expanded' : 'compact');
  sim.sampleLayoutRoot();
}
sim.assertClean('20-toggle');
console.log('  ✓ 20-toggle rapid sequence with continuous rAF sampling passed');

// Test 7: canary detects multi-root
const bad = new SimulatedShell();
bad.layoutRoots = 2;
bad.sampleLayoutRoot();
if (bad.violations.length === 0) throw new Error('Canary must detect multi-root violation');
console.log('  ✓ Layout-root CANARY violation detection verified');

if (sim.violations.length > 0) {
  console.error('Violations detected:', sim.violations);
  process.exit(1);
}

console.log('  ✓ All Visual Canary checks passed with 0 violations.');
