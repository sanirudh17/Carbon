/**
 * Rich-text color resolution (ADDENDUM v25-B).
 *
 * Clipboard HTML carries author-fixed ink (e.g. `color:#000`) that is only
 * legible on the author's own background. Pasted into Carbon's themed
 * preview surfaces those fixed colors produce black-on-black / white-on-white
 * holes. This module implements the v25-B contrast guarantee:
 *
 * - B1: if an element's effective fg/bg contrast is < 4.5:1, the fg is
 *   dropped so the fragment inherits the theme token ink.
 * - B2: color/background pairs are atomic — an explicit background is never
 *   stripped; only the fg is overridden, and pairs whose bg can't be resolved
 *   (gradients/images) are left author-intact.
 * - B3: fragments without color info are untouched, so they inherit theme
 *   tokens (white-on-dark in dark mode).
 *
 * Pure color math lives here (unit-tested). DOM walking lives in
 * `richtext.ts` so tests never need a DOM.
 */

export const RICH_CONTRAST_MIN = 4.5;

/** Approximate composite preview surface (translucent pane over glass base). */
export const RICH_SURFACE_DARK = '#141518';
/** Light-mode paper card background. */
export const RICH_SURFACE_LIGHT = '#ffffff';

export type Rgb = [r: number, g: number, b: number];

const NAMED_COLORS: Record<string, Rgb> = {
  black: [0, 0, 0],
  white: [255, 255, 255],
  red: [255, 0, 0],
  darkred: [139, 0, 0],
  lime: [0, 255, 0],
  green: [0, 128, 0],
  darkgreen: [0, 100, 0],
  blue: [0, 0, 255],
  darkblue: [0, 0, 139],
  mediumblue: [0, 0, 205],
  yellow: [255, 255, 0],
  cyan: [0, 255, 255],
  aqua: [0, 255, 255],
  darkcyan: [0, 139, 139],
  teal: [0, 128, 128],
  magenta: [255, 0, 255],
  fuchsia: [255, 0, 255],
  purple: [128, 0, 128],
  orange: [255, 165, 0],
  darkorange: [255, 140, 0],
  gray: [128, 128, 128],
  grey: [128, 128, 128],
  darkgray: [169, 169, 169],
  darkgrey: [169, 169, 169],
  dimgray: [105, 105, 105],
  dimgrey: [105, 105, 105],
  lightgray: [211, 211, 211],
  lightgrey: [211, 211, 211],
  gainsboro: [220, 220, 220],
  silver: [192, 192, 192],
  maroon: [128, 0, 0],
  navy: [0, 0, 128],
  olive: [128, 128, 0],
  brown: [165, 42, 42],
  pink: [255, 192, 203],
  coral: [255, 127, 80],
  tomato: [255, 99, 71],
  gold: [255, 215, 0],
  khaki: [240, 230, 140],
  lavender: [230, 230, 250],
  beige: [245, 245, 220],
  ivory: [255, 255, 240],
  snow: [255, 250, 250],
  whitesmoke: [245, 245, 245],
  ghostwhite: [248, 248, 255],
  azure: [240, 255, 255],
  aliceblue: [240, 248, 255],
  antiquewhite: [250, 235, 215],
  lightyellow: [255, 255, 224],
  lightcyan: [224, 255, 255],
  darkslategray: [47, 79, 79],
  darkslategrey: [47, 79, 79],
  slategray: [112, 128, 144],
  slategrey: [112, 128, 144],
  lightslategray: [119, 136, 153],
  lightslategrey: [119, 136, 153],
  steelblue: [70, 130, 180],
  royalblue: [65, 105, 225],
  dodgerblue: [30, 144, 255],
  deepskyblue: [0, 191, 255],
  skyblue: [135, 206, 235],
  lightskyblue: [135, 206, 250],
  lightblue: [173, 216, 230],
  powderblue: [176, 224, 230],
  cadetblue: [95, 158, 160],
  cornflowerblue: [100, 149, 237],
  midnightblue: [25, 25, 112],
  indigo: [75, 0, 130],
  darkviolet: [148, 0, 211],
  blueviolet: [138, 43, 226],
  mediumpurple: [147, 112, 219],
  darkorchid: [153, 50, 204],
  orchid: [218, 112, 214],
  violet: [238, 130, 238],
  plum: [221, 160, 221],
  thistle: [216, 191, 216],
  crimson: [220, 20, 60],
  firebrick: [178, 34, 34],
  indianred: [205, 92, 92],
  salmon: [250, 128, 114],
  lightsalmon: [255, 160, 122],
  darksalmon: [233, 150, 122],
  orangered: [255, 69, 0],
  chocolate: [210, 105, 30],
  peru: [205, 133, 63],
  tan: [210, 180, 140],
  burlywood: [222, 184, 135],
  wheat: [245, 222, 179],
  sandybrown: [244, 164, 96],
  seagreen: [46, 139, 87],
  mediumseagreen: [60, 179, 113],
  darkseagreen: [143, 188, 143],
  lightgreen: [144, 238, 144],
  palegreen: [152, 251, 152],
  springgreen: [0, 255, 127],
  mediumspringgreen: [0, 250, 154],
  forestgreen: [34, 139, 34],
  limegreen: [50, 205, 50],
  yellowgreen: [154, 205, 50],
  olivedrab: [107, 142, 35],
  darkolivegreen: [85, 107, 47],
  darkkhaki: [189, 183, 107],
  palegoldenrod: [238, 232, 170],
  lemonchiffon: [255, 250, 205],
  lightgoldenrodyellow: [250, 250, 210],
  papayawhip: [255, 239, 213],
  moccasin: [255, 228, 181],
  peachpuff: [255, 218, 185],
  navajowhite: [255, 222, 173],
  mistyrose: [255, 228, 225],
  blanchedalmond: [255, 235, 205],
  bisque: [255, 228, 196],
  cornsilk: [255, 248, 220],
  oldlace: [253, 245, 230],
  floralwhite: [255, 250, 240],
  linen: [250, 240, 230],
  seashell: [255, 245, 238],
  honeydew: [240, 255, 240],
  mintcream: [245, 255, 250],
  aquamarine: [127, 255, 212],
  turquoise: [64, 224, 208],
  mediumturquoise: [72, 209, 204],
  darkturquoise: [0, 206, 209],
  lightseagreen: [32, 178, 170],
  mediumaquamarine: [102, 205, 170],
  paleturquoise: [175, 238, 238],
  lightsteelblue: [176, 196, 222],
  darkslateblue: [72, 61, 139],
  slateblue: [106, 90, 205],
  mediumslateblue: [123, 104, 238],
  rebeccapurple: [102, 51, 153],
  saddlebrown: [139, 69, 19],
  sienna: [160, 82, 45],
  rosybrown: [188, 143, 143],
  hotpink: [255, 105, 180],
  deeppink: [255, 20, 147],
  mediumvioletred: [199, 21, 133],
  palevioletred: [219, 112, 147],
  lightpink: [255, 182, 193],
  lightcoral: [240, 128, 128],
};

function clamp255(n: number): number {
  return Math.min(255, Math.max(0, Math.round(n)));
}

function parseHex(hex: string): Rgb | null {
  const h = hex.replace(/^#/, '');
  if (/^[0-9a-fA-F]{3}$/.test(h)) {
    return [
      parseInt(h[0] + h[0], 16),
      parseInt(h[1] + h[1], 16),
      parseInt(h[2] + h[2], 16),
    ];
  }
  if (/^[0-9a-fA-F]{6}$/.test(h)) {
    return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
  }
  return null;
}

function parseComponent(comp: string, max: number): number | null {
  const c = comp.trim();
  if (c.endsWith('%')) {
    const v = parseFloat(c.slice(0, -1));
    if (Number.isNaN(v)) return null;
    return (v / 100) * max;
  }
  const v = parseFloat(c);
  return Number.isNaN(v) ? null : v;
}

function parseRgbFn(body: string): { rgb: Rgb; alpha: number } | null {
  // Supports rgb(r,g,b), rgba(r,g,b,a) with comma or space/slash syntax.
  let b = body.trim();
  let alpha = 1;
  const slash = b.split('/');
  if (slash.length === 2) {
    b = slash[0].trim();
    alpha = parseComponent(slash[1], 1) ?? NaN;
    if (Number.isNaN(alpha)) return null;
  }
  const parts = b.includes(',') ? b.split(',') : b.split(/\s+/);
  if (parts.length < 3 || parts.length > 4) return null;
  const r = parseComponent(parts[0], 255);
  const g = parseComponent(parts[1], 255);
  const bl = parseComponent(parts[2], 255);
  if (r === null || g === null || bl === null) return null;
  if (parts.length === 4) {
    alpha = parseComponent(parts[3], 1) ?? NaN;
    if (Number.isNaN(alpha)) return null;
  }
  return { rgb: [clamp255(r), clamp255(g), clamp255(bl)], alpha };
}

function hueToRgb(p: number, q: number, t: number): number {
  if (t < 0) t += 1;
  if (t > 1) t -= 1;
  if (t < 1 / 6) return p + (q - p) * 6 * t;
  if (t < 1 / 2) return q;
  if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
  return p;
}

function parseHslFn(body: string): { rgb: Rgb; alpha: number } | null {
  let b = body.trim();
  let alpha = 1;
  const slash = b.split('/');
  if (slash.length === 2) {
    b = slash[0].trim();
    alpha = parseComponent(slash[1], 1) ?? NaN;
    if (Number.isNaN(alpha)) return null;
  }
  const parts = b.includes(',') ? b.split(',') : b.split(/\s+/);
  if (parts.length < 3 || parts.length > 4) return null;
  const hRaw = parts[0].trim();
  const hMatch = /^(-?[\d.]+)(deg|turn|rad|grad)?$/.exec(hRaw);
  if (!hMatch) return null;
  let h = parseFloat(hMatch[1]);
  const unit = hMatch[2] ?? 'deg';
  if (unit === 'turn') h *= 360;
  else if (unit === 'rad') h = (h * 180) / Math.PI;
  else if (unit === 'grad') h *= 0.9;
  h = ((h % 360) + 360) % 360;
  const s = parseComponent(parts[1], 100);
  const l = parseComponent(parts[2], 100);
  if (s === null || l === null) return null;
  if (parts.length === 4) {
    alpha = parseComponent(parts[3], 1) ?? NaN;
    if (Number.isNaN(alpha)) return null;
  }
  const sn = Math.min(100, Math.max(0, s)) / 100;
  const ln = Math.min(100, Math.max(0, l)) / 100;
  if (sn === 0) {
    const v = clamp255(ln * 255);
    return { rgb: [v, v, v], alpha };
  }
  const q = ln < 0.5 ? ln * (1 + sn) : ln + sn - ln * sn;
  const p = 2 * ln - q;
  const hk = h / 360;
  return {
    rgb: [
      clamp255(hueToRgb(p, q, hk + 1 / 3) * 255),
      clamp255(hueToRgb(p, q, hk) * 255),
      clamp255(hueToRgb(p, q, hk - 1 / 3) * 255),
    ],
    alpha,
  };
}

export interface ParsedColor {
  rgb: Rgb;
  alpha: number;
}

/** Parses hex / rgb() / hsl() / named colors. Returns null when unresolvable. */
export function parseCssColor(input: string): ParsedColor | null {
  const c = input.trim().toLowerCase();
  if (!c || c === 'transparent') return { rgb: [0, 0, 0], alpha: 0 };
  if (c === 'currentcolor' || c.startsWith('var(') || c.startsWith('color-mix(') || c.startsWith('light-dark(')) {
    return null;
  }
  if (c[0] === '#') {
    const rgb = parseHex(c);
    return rgb ? { rgb, alpha: 1 } : null;
  }
  const fn = /^([a-z]+)\((.*)\)$/.exec(c);
  if (fn) {
    const [, name, body] = fn;
    if (name === 'rgb' || name === 'rgba') return parseRgbFn(body);
    if (name === 'hsl' || name === 'hsla') return parseHslFn(body);
    return null;
  }
  const named = NAMED_COLORS[c];
  return named ? { rgb: named, alpha: 1 } : null;
}

/** True when the color contributes no visible fill (transparent / 0 alpha). */
export function isTransparentColor(input: string): boolean {
  const p = parseCssColor(input);
  return p !== null && p.alpha === 0;
}

function linearize(ch: number): number {
  const s = ch / 255;
  return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

/** WCAG relative luminance of an opaque rgb triple. */
export function relativeLuminance(rgb: Rgb): number {
  return 0.2126 * linearize(rgb[0]) + 0.7152 * linearize(rgb[1]) + 0.0722 * linearize(rgb[2]);
}

/** Composites a possibly-translucent fg over an opaque bg. */
export function compositeOver(fg: ParsedColor, bg: Rgb): Rgb {
  const a = Math.min(1, Math.max(0, fg.alpha));
  return [
    clamp255(fg.rgb[0] * a + bg[0] * (1 - a)),
    clamp255(fg.rgb[1] * a + bg[1] * (1 - a)),
    clamp255(fg.rgb[2] * a + bg[2] * (1 - a)),
  ];
}

/** WCAG contrast ratio of two opaque rgb triples (1..21). */
export function contrastRatio(a: Rgb, b: Rgb): number {
  const l1 = relativeLuminance(a);
  const l2 = relativeLuminance(b);
  const [hi, lo] = l1 >= l2 ? [l1, l2] : [l2, l1];
  return (hi + 0.05) / (lo + 0.05);
}

/**
 * True when `fgRaw` text is legible on `bgRaw` (both CSS colors).
 * Unparseable fg is treated as legible (B2: never destroy what we can't judge).
 * Translucent fg is composited over bg first. Transparent bg resolves against
 * `fallbackBg` (the theme surface).
 */
export function meetsContrast(
  fgRaw: string,
  bgRaw: string | null,
  fallbackBg: string,
  minRatio: number = RICH_CONTRAST_MIN
): boolean {
  const fg = parseCssColor(fgRaw);
  if (!fg) return true;
  let bgRgb: Rgb | null = null;
  if (bgRaw) {
    const bg = parseCssColor(bgRaw);
    if (!bg) return true; // unresolvable bg (gradient keyword etc.) — keep pair
    bgRgb = bg.alpha >= 1 ? bg.rgb : compositeOver(bg, parseCssColor(fallbackBg)?.rgb ?? [0, 0, 0]);
  }
  if (!bgRgb) {
    const fb = parseCssColor(fallbackBg);
    if (!fb) return true;
    bgRgb = fb.rgb;
  }
  const effectiveFg = fg.alpha >= 1 ? fg.rgb : compositeOver(fg, bgRgb);
  return contrastRatio(effectiveFg, bgRgb) >= minRatio;
}
