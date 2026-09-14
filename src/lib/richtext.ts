/**
 * Rich-text sanitize + contrast resolution (ADDENDUM v25-B).
 *
 * Single pipeline shared by the preview renderer and the re-copy path so the
 * clipboard always carries the *resolved* colors (B4), never the raw capture.
 *
 * - Sanitization is deny-list based (executable / window-escaping stripped,
 *   author colors kept verbatim for fidelity).
 * - Contrast resolution (B1/B2) then drops only the *foreground* declarations
 *   that fall below 4.5:1 against their effective background, so the text
 *   inherits the theme token ink. Explicit backgrounds are never stripped
 *   (atomic pairs), and unresolvable backgrounds (gradients) keep author
 *   colors untouched.
 * - Fragments without color info pass through unchanged and inherit theme
 *   tokens in the renderer (B3).
 */
import { useEffect, useState } from 'react';
import {
  RICH_CONTRAST_MIN,
  RICH_SURFACE_DARK,
  RICH_SURFACE_LIGHT,
  isTransparentColor,
  meetsContrast,
} from './richcolor';

export type RichTheme = 'dark' | 'light';

/** Reads the live app theme from the document root (dark when unset). */
export function getAppTheme(): RichTheme {
  if (typeof document === 'undefined') return 'dark';
  return document.documentElement.getAttribute('data-theme') === 'light' ? 'light' : 'dark';
}

/** Reactive app theme (follows the `data-theme` attribute on `<html>`). */
export function useAppTheme(): RichTheme {
  const [theme, setTheme] = useState<RichTheme>(() => getAppTheme());
  useEffect(() => {
    const sync = () => setTheme(getAppTheme());
    sync();
    const obs = new MutationObserver(sync);
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    return () => obs.disconnect();
  }, []);
  return theme;
}

export function richSurfaceFor(theme: RichTheme): string {
  return theme === 'light' ? RICH_SURFACE_LIGHT : RICH_SURFACE_DARK;
}

const BANNED_TAGS = new Set([
  'script', 'style', 'iframe', 'object', 'embed', 'link', 'meta', 'base',
  'form', 'input', 'button', 'select', 'textarea', 'svg', 'math', 'head',
]);
const BANNED_PROTOCOLS = ['javascript:', 'vbscript:'];

export function extractFragment(html: string): string {
  if (!html) return '';
  const cleanStr = html.replace(/\0/g, '').trim();

  const startMarker = '<!--StartFragment-->';
  const endMarker = '<!--EndFragment-->';
  const s = cleanStr.indexOf(startMarker);
  const e = cleanStr.indexOf(endMarker);
  if (s !== -1 && e !== -1 && e > s) {
    return cleanStr.slice(s + startMarker.length, e).trim();
  }

  const startMatch = cleanStr.match(/StartFragment:(\d+)/i);
  const endMatch = cleanStr.match(/EndFragment:(\d+)/i);
  if (startMatch && endMatch) {
    const startOffset = parseInt(startMatch[1], 10);
    const endOffset = parseInt(endMatch[1], 10);
    if (!isNaN(startOffset) && !isNaN(endOffset) && endOffset > startOffset && endOffset <= cleanStr.length) {
      const slice = cleanStr.slice(startOffset, endOffset).trim();
      if (slice) return slice;
    }
  }

  if (cleanStr.startsWith('Version:')) {
    const bodyIdx = cleanStr.indexOf('<body');
    if (bodyIdx !== -1) {
      const tagEnd = cleanStr.indexOf('>', bodyIdx);
      if (tagEnd !== -1) {
        const bodyEnd = cleanStr.indexOf('</body>', tagEnd);
        return cleanStr.slice(tagEnd + 1, bodyEnd !== -1 ? bodyEnd : undefined).trim();
      }
    }
  }

  return cleanStr;
}

function explicitBackgroundOf(el: Element): { color: string } | { unknown: true } | null {
  const htmlEl = el as HTMLElement;
  const bgColor = htmlEl.style?.getPropertyValue('background-color') ?? '';
  if (bgColor && !isTransparentColor(bgColor)) {
    return { color: bgColor };
  }
  const bgImage = htmlEl.style?.getPropertyValue('background-image') ?? '';
  if (bgImage && bgImage !== 'none') {
    // Gradient / image fill: explicit but unresolvable — keep the pair (B2).
    return { unknown: true };
  }
  const bgAttr = el.getAttribute?.('bgcolor');
  if (bgAttr) return { color: bgAttr };
  return null;
}

/**
 * B1/B2 contrast pass over a parsed fragment container. Drops only the fg
 * declarations that fail 4.5:1 against their effective background; explicit
 * backgrounds are preserved so pairs stay atomic.
 */
export function resolveInlineColors(container: Element, theme: RichTheme): void {
  const surface = richSurfaceFor(theme);
  const elements = [container, ...Array.from(container.querySelectorAll('*'))];
  for (const node of elements) {
    const el = node as HTMLElement;
    const inlineColor = el.style?.getPropertyValue('color') ?? '';
    const fontColor = el.getAttribute?.('color');
    const tag = el.tagName?.toLowerCase() ?? '';
    const fgRaw = inlineColor || (tag === 'font' && fontColor ? fontColor : '');
    if (!fgRaw) continue;

    // Nearest explicit background up the chain (self first).
    let bg: string | null = null;
    let unknownBg = false;
    let cursor: Element | null = el;
    while (cursor && cursor !== container.parentElement) {
      const found = explicitBackgroundOf(cursor);
      if (found) {
        if ('unknown' in found) unknownBg = true;
        else bg = found.color;
        break;
      }
      cursor = cursor.parentElement;
    }
    if (unknownBg) continue;

    if (!meetsContrast(fgRaw, bg, surface, RICH_CONTRAST_MIN)) {
      if (inlineColor) {
        el.style.removeProperty('color');
        if (!el.getAttribute?.('style')) el.removeAttribute?.('style');
      } else if (tag === 'font') {
        el.removeAttribute?.('color');
      }
    }
  }
}

function stripExecutable(node: Element): void {
  for (const child of Array.from(node.children)) {
    const tag = child.tagName.toLowerCase();
    if (BANNED_TAGS.has(tag) || tag === 'head') {
      child.remove();
      continue;
    }
    if (tag === 'img') {
      const src = child.getAttribute('src')?.trim() || '';
      if (src) {
        if (src.toLowerCase().startsWith('blob:')) {
          (child as HTMLElement).style.display = 'none';
        } else {
          child.setAttribute('referrerpolicy', 'no-referrer');
          child.setAttribute('loading', 'lazy');
          child.setAttribute(
            'onerror',
            "this.style.display='none'; var p=document.createElement('span'); p.className='rich-img-fallback'; p.textContent=' [Image] '; this.parentNode.insertBefore(p, this);"
          );
          (child as HTMLElement).style.maxWidth = '100%';
          (child as HTMLElement).style.height = 'auto';
          (child as HTMLElement).style.display = 'block';
          (child as HTMLElement).style.margin = '8px 0';
        }
      }
    }
    // Keep the original background for genuine rich captures (e.g., a
    // website's white question card). Stripping it was hiding the
    // website's own white background that the user expects to see.
    // Contrast resolution (B1) only ever drops the *foreground*, so pairs
    // stay atomic (B2).
    for (const attr of Array.from(child.attributes)) {
      const name = attr.name.toLowerCase();
      const val = attr.value.trim().toLowerCase();
      if (
        name.startsWith('on') ||
        ((name === 'href' || name === 'src') && BANNED_PROTOCOLS.some((p) => val.startsWith(p)))
      ) {
        if (tag === 'img' && name === 'onerror') continue;
        child.removeAttribute(attr.name);
      }
    }
    stripExecutable(child);
  }
}

/**
 * Full pipeline: fragment extraction -> executable stripping -> optional
 * post-processing (e.g. math prettifier) -> B1/B2 contrast resolution.
 * Returns render-ready inner HTML with *resolved* colors (B4 re-copy source).
 */
export function sanitizeRichHtmlFragment(
  rawHtml: string,
  theme: RichTheme,
  postProcess?: (body: Element) => void
): string {
  try {
    const doc = new DOMParser().parseFromString(extractFragment(rawHtml), 'text/html');
    stripExecutable(doc.body);
    postProcess?.(doc.body);
    resolveInlineColors(doc.body, theme);
    return doc.body.innerHTML.replace(/<!--[\s\S]*?-->/g, '');
  } catch {
    return '';
  }
}

/**
 * Resolved-HTML source for the re-copy path (B4): same sanitize + contrast
 * pipeline as the preview, so the clipboard carries resolved colors plus the
 * plain-text fallback the Rust writer always adds.
 */
export function getResolvedCopyHtml(rawHtml: string): string {
  if (!rawHtml) return '';
  return sanitizeRichHtmlFragment(rawHtml, getAppTheme());
}

/**
 * Contrast-only pass for already-sanitized HTML strings (e.g. markdown
 * renders with embedded source colors). Returns the resolved HTML.
 */
export function resolveHtmlColors(html: string, theme: RichTheme): string {
  try {
    const doc = new DOMParser().parseFromString(html, 'text/html');
    resolveInlineColors(doc.body, theme);
    return doc.body.innerHTML;
  } catch {
    return html;
  }
}
