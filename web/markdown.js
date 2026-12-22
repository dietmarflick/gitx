// markdown.js — Read-only Markdown viewer with highlight.js and Mermaid support
// Lazy-loads bundled vendor libraries from /assets/vendor/ (no CDN).

import { rawUrl } from './api.js';
import { initMermaidViewer } from './mermaid-viewer.js';

const SVG_COPY = '<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>';
const SVG_CHECK = '<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>';

let depsLoadingPromise = null;
let currentMermaidTheme = null;
let copyHandlerInstalled = false;

function escapeHtml(text) {
  return String(text ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function loadStylesheet(href, id) {
  if (document.getElementById(id)) return Promise.resolve();
  return new Promise((resolve) => {
    const link = document.createElement('link');
    link.id = id;
    link.rel = 'stylesheet';
    link.href = href;
    link.onload = resolve;
    link.onerror = resolve;
    document.head.appendChild(link);
  });
}

function loadScript(src) {
  return new Promise((resolve, reject) => {
    const script = document.createElement('script');
    script.src = src;
    script.onload = resolve;
    script.onerror = () => reject(new Error(`Failed to load ${src}`));
    document.head.appendChild(script);
  });
}

export async function loadMarkdownDependencies() {
  if (typeof window.marked !== 'undefined' && typeof window.hljs !== 'undefined' && typeof window.mermaid !== 'undefined') {
    return;
  }
  if (!depsLoadingPromise) {
    depsLoadingPromise = Promise.all([
      loadStylesheet('/assets/vendor/highlight-github-dark.css', 'gitx-hljs-css'),
      loadScript('/assets/vendor/highlight.min.js'),
      loadScript('/assets/vendor/marked.min.js'),
      loadScript('/assets/vendor/mermaid.min.js'),
    ]);
  }
  return depsLoadingPromise;
}

function resolveRelativePath(baseFilePath, rawHref) {
  if (!rawHref) return null;
  const cleaned = rawHref.split('#')[0].split('?')[0].trim();
  if (!cleaned) return null;
  const dirParts = String(baseFilePath || '').split('/').slice(0, -1);
  const relParts = cleaned.replaceAll('\\', '/').split('/');
  const combined = cleaned.startsWith('/') ? [] : [...dirParts];
  for (const part of relParts) {
    if (!part || part === '.') continue;
    if (part === '..') {
      if (combined.length === 0) return null;
      combined.pop();
    } else {
      combined.push(part);
    }
  }
  return combined.length > 0 ? combined.join('/') : null;
}

function isExternalHref(href) {
  return /^(https?:|mailto:|tel:|data:|javascript:)/i.test(href);
}

function buildRenderer(context) {
  const renderer = new window.marked.Renderer();

  // Escape raw HTML tokens for safety on untrusted repositories.
  renderer.html = (tokenOrHtml) => {
    const raw = typeof tokenOrHtml === 'object' ? tokenOrHtml.text : tokenOrHtml;
    return escapeHtml(raw);
  };

  renderer.code = (codeInfo, maybeLang) => {
    const code = typeof codeInfo === 'object' ? codeInfo.text : codeInfo;
    const language = (typeof codeInfo === 'object' ? codeInfo.lang : maybeLang) || '';
    const langTrimmed = language.trim().toLowerCase();

    if (langTrimmed === 'mermaid') {
      return `<div class="mermaid">${escapeHtml(code)}</div>`;
    }

    if (langTrimmed && typeof window.hljs !== 'undefined' && window.hljs.getLanguage(langTrimmed)) {
      try {
        const highlighted = window.hljs.highlight(code, { language: langTrimmed }).value;
        return `<div class="code-block-wrapper"><button type="button" class="code-copy-btn" title="Copy code" aria-label="Copy code">${SVG_COPY}</button><pre><code class="hljs language-${escapeHtml(langTrimmed)}">${highlighted}</code></pre></div>`;
      } catch {
        // Fall through to plain escaped rendering
      }
    }

    return `<div class="code-block-wrapper"><button type="button" class="code-copy-btn" title="Copy code" aria-label="Copy code">${SVG_COPY}</button><pre><code class="hljs">${escapeHtml(code)}</code></pre></div>`;
  };

  renderer.image = (tokenInfo, maybeTitle, maybeText) => {
    let href = (typeof tokenInfo === 'object' ? tokenInfo.href : tokenInfo) || '';
    const title = (typeof tokenInfo === 'object' ? tokenInfo.title : maybeTitle) || '';
    const text = (typeof tokenInfo === 'object' ? tokenInfo.text : maybeText) || '';

    if (href && !/^(https?:\/\/|data:)/i.test(href)) {
      const resolved = resolveRelativePath(context.path, href);
      if (resolved) {
        href = rawUrl({ source: context.source, path: resolved, oid: context.oid || '' });
      } else {
        href = '';
      }
    }

    const titleAttr = title ? ` title="${escapeHtml(title)}"` : '';
    return `<img src="${escapeHtml(href)}" alt="${escapeHtml(text)}" class="md-img"${titleAttr} loading="lazy" />`;
  };

  renderer.link = (tokenInfo, maybeTitle, maybeText) => {
    const href = (typeof tokenInfo === 'object' ? tokenInfo.href : tokenInfo) || '';
    const title = (typeof tokenInfo === 'object' ? tokenInfo.title : maybeTitle) || '';
    const text = (typeof tokenInfo === 'object' ? tokenInfo.text : maybeText) ?? '';

    const safeHref = /^javascript:/i.test(href.trim()) ? '#' : href;
    const titleAttr = title ? ` title="${escapeHtml(title)}"` : '';
    const extAttrs = isExternalHref(safeHref) ? ' target="_blank" rel="noopener noreferrer"' : '';
    return `<a href="${escapeHtml(safeHref)}"${titleAttr}${extAttrs}>${text}</a>`;
  };

  renderer.checkbox = (checkedInfo) => {
    const checked = typeof checkedInfo === 'object' ? checkedInfo.checked : checkedInfo;
    return `<input type="checkbox" class="md-task-checkbox" disabled ${checked ? 'checked' : ''} /> `;
  };

  return renderer;
}

function detectIsLightTheme() {
  const explicit = document.documentElement.dataset.theme;
  if (explicit === 'light') return true;
  if (explicit === 'dark') return false;
  return window.matchMedia('(prefers-color-scheme: light)').matches;
}

function ensureMermaidTheme() {
  if (typeof window.mermaid === 'undefined') return;
  const targetTheme = detectIsLightTheme() ? 'default' : 'dark';
  if (currentMermaidTheme !== targetTheme) {
    window.mermaid.initialize({
      startOnLoad: false,
      theme: targetTheme,
      securityLevel: 'strict',
    });
    currentMermaidTheme = targetTheme;
  }
}

function installCopyHandler() {
  if (copyHandlerInstalled) return;
  copyHandlerInstalled = true;
  document.addEventListener('click', async (event) => {
    const btn = event.target.closest('.code-copy-btn');
    if (!btn) return;
    const wrapper = btn.closest('.code-block-wrapper');
    const codeEl = wrapper && wrapper.querySelector('code');
    if (!codeEl) return;
    try {
      await navigator.clipboard.writeText(codeEl.textContent || '');
      const prev = btn.innerHTML;
      btn.innerHTML = SVG_CHECK;
      btn.classList.add('copied');
      setTimeout(() => {
        if (btn.classList.contains('copied')) {
          btn.innerHTML = prev;
          btn.classList.remove('copied');
        }
      }, 1800);
    } catch {
      // Clipboard API may be unavailable in some contexts
    }
  });
}

export async function renderMarkdownToElement(markdown, containerElement, context = {}) {
  installCopyHandler();
  const renderSeq = (containerElement._gitxRenderSeq || 0) + 1;
  containerElement._gitxRenderSeq = renderSeq;

  await loadMarkdownDependencies();
  if (renderSeq !== containerElement._gitxRenderSeq || !containerElement.isConnected) return;

  if (typeof window.marked === 'undefined') {
    containerElement.textContent = markdown || '';
    return;
  }

  ensureMermaidTheme();

  const renderer = buildRenderer(context);
  const html = window.marked.parse(markdown || '', {
    renderer,
    gfm: true,
    breaks: false,
  });
  containerElement.innerHTML = html;

  const mermaidNodes = containerElement.querySelectorAll('.mermaid');
  if (mermaidNodes.length > 0 && typeof window.mermaid !== 'undefined') {
    try {
      await window.mermaid.run({ nodes: mermaidNodes, suppressErrors: true });
      if (renderSeq !== containerElement._gitxRenderSeq || !containerElement.isConnected) return;
      mermaidNodes.forEach((node) => initMermaidViewer(node));
    } catch {
      // Leave Mermaid block visible with raw source on render failure
    }
  }
}
