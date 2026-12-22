// bpmn-viewer.js — Read-only BPMN 2.0 viewer using bundled bpmn-navigated-viewer
// Lazy-loads vendor files from /assets/vendor/ (no CDN).

import { el, emptyState } from './util.js';

const SVG_ZOOM_IN = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>';
const SVG_ZOOM_OUT = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="8" y1="11" x2="14" y2="11"/></svg>';
const SVG_RESET = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3"/></svg>';

let depsPromise = null;
let activeInstance = null;
let activeResizeObserver = null;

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

export async function loadBpmnDependencies() {
  if (typeof window.BpmnJS !== 'undefined') return;
  if (!depsPromise) {
    depsPromise = Promise.all([
      loadStylesheet('/assets/vendor/diagram-js.css', 'gitx-diagram-css'),
      loadStylesheet('/assets/vendor/bpmn-js.css', 'gitx-bpmn-css'),
      loadScript('/assets/vendor/bpmn-navigated-viewer.production.min.js'),
    ]);
  }
  return depsPromise;
}

export function unmountBpmn() {
  if (activeResizeObserver) {
    activeResizeObserver.disconnect();
    activeResizeObserver = null;
  }
  if (activeInstance) {
    try {
      activeInstance.destroy();
    } catch {
      // Ignore cleanup errors
    }
    activeInstance = null;
  }
}

function makeToolbarBtn(title, svgMarkup, onClick) {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'bpmn-viewer__btn';
  btn.title = title;
  btn.setAttribute('aria-label', title);
  btn.innerHTML = svgMarkup;
  btn.addEventListener('click', onClick);
  return btn;
}

export async function renderBpmnToElement(xml, container) {
  unmountBpmn();
  await loadBpmnDependencies();
  if (!container.isConnected) return;

  if (typeof window.BpmnJS === 'undefined') {
    container.appendChild(emptyState('BPMN viewer unavailable', 'Failed to load bundled bpmn-js library.'));
    return;
  }

  const root = el('div', { class: 'bpmn-viewer' });
  const toolbar = el('div', { class: 'bpmn-viewer__toolbar', role: 'toolbar', 'aria-label': 'BPMN Controls' });
  const badge = el('span', { class: 'bpmn-viewer__badge', text: '100%' });
  const canvasHost = el('div', { class: 'bpmn-viewer__canvas' });
  root.append(toolbar, canvasHost);
  container.appendChild(root);

  const viewer = new window.BpmnJS({ container: canvasHost });
  activeInstance = viewer;

  const updateBadge = () => {
    try {
      const zoom = viewer.get('canvas').zoom();
      badge.textContent = `${Math.round(zoom * 100)}%`;
    } catch {
      // Ignore
    }
  };

  const fit = () => {
    try {
      const canvas = viewer.get('canvas');
      canvas.resized();
      canvas.zoom('fit-viewport', 'auto');
      updateBadge();
    } catch {
      // Ignore
    }
  };

  const zoomStep = (factor) => {
    try {
      const canvas = viewer.get('canvas');
      const next = Math.max(0.2, Math.min(4, canvas.zoom() * factor));
      canvas.zoom(next);
      updateBadge();
    } catch {
      // Ignore
    }
  };

  toolbar.append(
    badge,
    makeToolbarBtn('Zoom in', SVG_ZOOM_IN, () => zoomStep(1.2)),
    makeToolbarBtn('Zoom out', SVG_ZOOM_OUT, () => zoomStep(1 / 1.2)),
    makeToolbarBtn('Fit to view', SVG_RESET, fit),
  );

  try {
    await viewer.importXML(xml || '');
    if (activeInstance !== viewer || !container.isConnected) {
      viewer.destroy();
      return;
    }
    requestAnimationFrame(fit);
    viewer.get('eventBus').on('canvas.viewbox.changed', updateBadge);
    activeResizeObserver = new ResizeObserver(() => {
      if (!container.isConnected) {
        unmountBpmn();
        return;
      }
      try {
        viewer.get('canvas').resized();
      } catch {
        // Ignore
      }
    });
    activeResizeObserver.observe(canvasHost);
  } catch (err) {
    unmountBpmn();
    root.remove();
    container.appendChild(emptyState('Invalid BPMN diagram', err?.message || String(err)));
  }
}
