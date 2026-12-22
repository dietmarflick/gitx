// mermaid-viewer.js — Interactive pan, zoom, mini-map, and fullscreen viewer for Mermaid diagrams
// Adapted from ExoDeck's frontend/mermaid-viewer.js (read-only, inline SVGs).

const SVG_ZOOM_IN = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>';
const SVG_ZOOM_OUT = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="8" y1="11" x2="14" y2="11"/></svg>';
const SVG_RESET = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3"/></svg>';
const SVG_MAP = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="1 6 1 22 8 18 16 22 23 18 23 2 16 6 8 2 1 6"/><line x1="8" y1="2" x2="8" y2="18"/><line x1="16" y1="6" x2="16" y2="22"/></svg>';
const SVG_EXPAND = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" y1="3" x2="14" y2="10"/><line x1="3" y1="21" x2="10" y2="14"/></svg>';
const SVG_COLLAPSE = '<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="4 14 10 14 10 20"/><polyline points="20 10 14 10 14 4"/><line x1="14" y1="10" x2="21" y2="3"/><line x1="3" y1="21" x2="10" y2="14"/></svg>';
const SVG_CLOSE = '<svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>';

function createViewerButton(title, svgIcon) {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'mermaid-viewer__btn';
  btn.title = title;
  btn.setAttribute('aria-label', title);
  btn.innerHTML = svgIcon;
  return btn;
}

export function getSvgNaturalBounds(svg) {
  let vbX = 0;
  let vbY = 0;
  let vbW = 0;
  let vbH = 0;

  const viewBoxAttr = svg.getAttribute('viewBox');
  if (viewBoxAttr) {
    const parts = viewBoxAttr.trim().split(/[\s,]+/).map(Number);
    if (parts.length === 4 && parts.every((n) => !Number.isNaN(n))) {
      [vbX, vbY, vbW, vbH] = parts;
    }
  }

  if (!vbW || !vbH) {
    try {
      const bbox = svg.getBBox();
      vbX = bbox.x;
      vbY = bbox.y;
      vbW = bbox.width;
      vbH = bbox.height;
    } catch {
      const rect = svg.getBoundingClientRect();
      vbW = rect.width || 500;
      vbH = rect.height || 350;
    }
  }

  if (!vbW || !vbH) {
    vbW = 500;
    vbH = 350;
  }

  return { vbX, vbY, vbW, vbH };
}

export function initMermaidViewer(mermaidNode) {
  if (!mermaidNode || mermaidNode.closest('.mermaid-viewer')) return;

  const svg = mermaidNode.querySelector('svg');
  if (!svg) return;

  const { vbX, vbY, vbW, vbH } = getSvgNaturalBounds(svg);
  if (!svg.getAttribute('viewBox')) {
    svg.setAttribute('viewBox', `${vbX} ${vbY} ${vbW} ${vbH}`);
  }
  svg.style.maxWidth = 'none';
  svg.style.width = `${vbW}px`;
  svg.style.height = `${vbH}px`;
  svg.style.display = 'block';

  const viewer = document.createElement('div');
  viewer.className = 'mermaid-viewer';
  viewer.tabIndex = 0;

  const aspect = vbW / vbH;
  viewer.classList.add(aspect < 0.8 ? 'mermaid-viewer--portrait' : 'mermaid-viewer--landscape');

  const toolbar = document.createElement('div');
  toolbar.className = 'mermaid-viewer__toolbar';
  toolbar.setAttribute('role', 'toolbar');
  toolbar.setAttribute('aria-label', 'Mermaid Diagram Controls');

  const badge = document.createElement('span');
  badge.className = 'mermaid-viewer__badge';
  badge.textContent = '100%';
  badge.title = 'Reset to fit (0)';

  const zoomInBtn = createViewerButton('Zoom in (+)', SVG_ZOOM_IN);
  const zoomOutBtn = createViewerButton('Zoom out (-)', SVG_ZOOM_OUT);
  const resetBtn = createViewerButton('Fit to view (0)', SVG_RESET);
  const minimapBtn = createViewerButton('Toggle mini-map (m)', SVG_MAP);
  const fullscreenBtn = createViewerButton('Fullscreen (f)', SVG_EXPAND);

  toolbar.append(badge, zoomInBtn, zoomOutBtn, resetBtn, minimapBtn, fullscreenBtn);

  const viewport = document.createElement('div');
  viewport.className = 'mermaid-viewer__viewport';

  const canvas = document.createElement('div');
  canvas.className = 'mermaid-viewer__canvas';

  mermaidNode.parentNode.insertBefore(viewer, mermaidNode);
  canvas.appendChild(mermaidNode);
  viewport.appendChild(canvas);

  const hint = document.createElement('div');
  hint.className = 'mermaid-viewer__hint';
  hint.textContent = 'Hold Ctrl + scroll to zoom diagram';
  hint.hidden = true;
  viewport.appendChild(hint);

  const minimap = document.createElement('div');
  minimap.className = 'mermaid-viewer__minimap';
  minimap.hidden = true;

  const minimapHeader = document.createElement('div');
  minimapHeader.className = 'mermaid-viewer__minimap-header';
  const minimapTitle = document.createElement('span');
  minimapTitle.textContent = 'Mini-map';
  const minimapCloseBtn = document.createElement('button');
  minimapCloseBtn.type = 'button';
  minimapCloseBtn.className = 'mermaid-viewer__minimap-close';
  minimapCloseBtn.title = 'Close mini-map';
  minimapCloseBtn.setAttribute('aria-label', 'Close mini-map');
  minimapCloseBtn.innerHTML = SVG_CLOSE;
  minimapHeader.append(minimapTitle, minimapCloseBtn);

  const minimapCanvas = document.createElement('div');
  minimapCanvas.className = 'mermaid-viewer__minimap-canvas';

  const clonedSvg = svg.cloneNode(true);
  clonedSvg.removeAttribute('id');
  clonedSvg.style.width = '100%';
  clonedSvg.style.height = '100%';
  clonedSvg.style.maxWidth = 'none';
  clonedSvg.style.pointerEvents = 'none';
  clonedSvg.setAttribute('preserveAspectRatio', 'xMidYMid meet');
  clonedSvg.setAttribute('viewBox', `${vbX} ${vbY} ${vbW} ${vbH}`);
  minimapCanvas.appendChild(clonedSvg);

  const minimapViewport = document.createElement('div');
  minimapViewport.className = 'mermaid-viewer__minimap-viewport';
  minimapViewport.title = 'Drag to pan view';

  minimap.append(minimapHeader, minimapCanvas, minimapViewport);
  viewport.appendChild(minimap);
  viewer.append(toolbar, viewport);

  const MM_BASE_WIDTH = 150;
  const mmWidth = MM_BASE_WIDTH;
  const mmHeight = Math.max(70, Math.min(130, Math.round(mmWidth * (vbH / vbW))));
  minimap.style.width = `${mmWidth}px`;
  minimapCanvas.style.height = `${mmHeight}px`;

  let currentScale = 1;
  let fitScale = 1;
  let panX = 0;
  let panY = 0;
  let isFullscreen = false;
  let isMinimapVisible = false;
  let manuallyToggledAt100 = false;
  let userManuallyClosedAbove100 = false;
  let hintTimeout = null;

  const MIN_SCALE_FACTOR = 0.2;
  const MAX_SCALE_FACTOR = 10;

  function updateMinimap() {
    if (!isMinimapVisible || !viewport.isConnected) return;
    const vw = viewport.clientWidth;
    const vh = viewport.clientHeight;
    if (!vw || !vh || !currentScale) return;

    const scaleX = mmWidth / vbW;
    const scaleY = mmHeight / vbH;
    const visLeft = -panX / currentScale;
    const visTop = -panY / currentScale;
    const visW = vw / currentScale;
    const visH = vh / currentScale;

    const boxLeft = Math.max(0, Math.min(mmWidth, visLeft * scaleX));
    const boxTop = Math.max(0, Math.min(mmHeight, visTop * scaleY));
    const boxRight = Math.max(0, Math.min(mmWidth, (visLeft + visW) * scaleX));
    const boxBottom = Math.max(0, Math.min(mmHeight, (visTop + visH) * scaleY));

    minimapViewport.style.left = `${boxLeft}px`;
    minimapViewport.style.top = `${boxTop}px`;
    minimapViewport.style.width = `${Math.max(6, boxRight - boxLeft)}px`;
    minimapViewport.style.height = `${Math.max(6, boxBottom - boxTop)}px`;
  }

  function setMinimapVisible(visible) {
    isMinimapVisible = visible;
    minimap.hidden = !visible;
    minimapBtn.classList.toggle('mermaid-viewer__btn--active', visible);
    minimapBtn.setAttribute('aria-pressed', String(visible));
    if (visible) updateMinimap();
  }

  function syncMinimapWithZoom(pct) {
    if (pct > 100) {
      manuallyToggledAt100 = false;
      if (!userManuallyClosedAbove100 && !isMinimapVisible) setMinimapVisible(true);
    } else {
      userManuallyClosedAbove100 = false;
      if (!manuallyToggledAt100 && isMinimapVisible) setMinimapVisible(false);
    }
  }

  function updateTransform() {
    canvas.style.transform = `translate(${panX}px, ${panY}px) scale(${currentScale})`;
    const pct = Math.round((currentScale / fitScale) * 100);
    badge.textContent = `${pct}%`;
    syncMinimapWithZoom(pct);
    updateMinimap();
  }

  function clampPan() {
    const vw = viewport.clientWidth;
    const vh = viewport.clientHeight;
    if (!vw || !vh) return;
    const contentW = vbW * currentScale;
    const contentH = vbH * currentScale;
    const marginX = Math.min(vw * 0.7, 100);
    const marginY = Math.min(vh * 0.7, 100);
    panX = Math.max(-contentW + marginX, Math.min(vw - marginX, panX));
    panY = Math.max(-contentH + marginY, Math.min(vh - marginY, panY));
  }

  function zoomByPercentStep(stepPercent, clientX, clientY) {
    const currentPercent = Math.round((currentScale / fitScale) * 100);
    let targetPercent = stepPercent > 0
      ? Math.floor(currentPercent / 10) * 10 + stepPercent
      : Math.ceil(currentPercent / 10) * 10 + stepPercent;
    targetPercent = Math.max(Math.round(MIN_SCALE_FACTOR * 100), Math.min(Math.round(MAX_SCALE_FACTOR * 100), targetPercent));
    const targetScale = fitScale * (targetPercent / 100);
    if (Math.abs(targetScale - currentScale) < 0.0001) return;

    const rect = viewport.getBoundingClientRect();
    const cursorX = clientX != null ? clientX - rect.left : rect.width / 2;
    const cursorY = clientY != null ? clientY - rect.top : rect.height / 2;
    panX = cursorX - (cursorX - panX) * (targetScale / currentScale);
    panY = cursorY - (cursorY - panY) * (targetScale / currentScale);
    currentScale = targetScale;
    clampPan();
    updateTransform();
  }

  function applyAdaptiveDimensions() {
    if (isFullscreen) {
      viewport.style.height = '';
      return;
    }
    const parentW = viewer.parentElement ? viewer.parentElement.clientWidth : 700;
    if (aspect < 0.8) {
      viewport.style.height = `${Math.min(580, Math.max(420, Math.round(Math.min(parentW, 580) * 0.9)))}px`;
    } else {
      const pad = 24;
      const availW = Math.max(60, parentW - pad * 2);
      const neededH = Math.round(availW / aspect) + pad * 2;
      viewport.style.height = `${Math.min(540, Math.max(260, neededH))}px`;
    }
  }

  function fitDiagram() {
    applyAdaptiveDimensions();
    const vw = viewport.clientWidth;
    const vh = viewport.clientHeight;
    if (!vw || !vh) return;
    const pad = 24;
    const availW = Math.max(60, vw - pad * 2);
    const availH = Math.max(60, vh - pad * 2);
    fitScale = Math.min(availW / vbW, availH / vbH);
    currentScale = fitScale;
    panX = Math.round((vw - vbW * currentScale) / 2);
    panY = Math.round((vh - vbH * currentScale) / 2);
    manuallyToggledAt100 = false;
    userManuallyClosedAbove100 = false;
    setMinimapVisible(false);
    updateTransform();
  }

  function toggleFullscreen() {
    isFullscreen = !isFullscreen;
    viewer.classList.toggle('mermaid-viewer--fullscreen', isFullscreen);
    fullscreenBtn.innerHTML = isFullscreen ? SVG_COLLAPSE : SVG_EXPAND;
    fullscreenBtn.title = isFullscreen ? 'Exit fullscreen (Esc)' : 'Fullscreen (f)';
    fullscreenBtn.setAttribute('aria-label', fullscreenBtn.title);
    document.body.classList.toggle('mermaid-viewer-open', isFullscreen);
    if (!isFullscreen) applyAdaptiveDimensions();
    requestAnimationFrame(() => fitDiagram());
  }

  zoomInBtn.addEventListener('click', (e) => { e.stopPropagation(); zoomByPercentStep(10); });
  zoomOutBtn.addEventListener('click', (e) => { e.stopPropagation(); zoomByPercentStep(-10); });
  resetBtn.addEventListener('click', (e) => { e.stopPropagation(); fitDiagram(); });
  badge.addEventListener('click', (e) => { e.stopPropagation(); fitDiagram(); });

  minimapBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    const pct = Math.round((currentScale / fitScale) * 100);
    const next = !isMinimapVisible;
    if (pct <= 100) manuallyToggledAt100 = next;
    else userManuallyClosedAbove100 = !next;
    setMinimapVisible(next);
  });

  minimapCloseBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    const pct = Math.round((currentScale / fitScale) * 100);
    if (pct <= 100) manuallyToggledAt100 = false;
    else userManuallyClosedAbove100 = true;
    setMinimapVisible(false);
  });

  fullscreenBtn.addEventListener('click', (e) => { e.stopPropagation(); toggleFullscreen(); });

  let wheelDeltaY = 0;
  let wheelResetTimer = null;
  viewport.addEventListener('wheel', (e) => {
    if (e.ctrlKey || e.metaKey || isFullscreen) {
      e.preventDefault();
      const norm = e.deltaMode === 1 ? e.deltaY * 33 : (e.deltaMode === 2 ? e.deltaY * 100 : e.deltaY);
      wheelDeltaY += norm;
      if (wheelResetTimer) clearTimeout(wheelResetTimer);
      wheelResetTimer = setTimeout(() => { wheelDeltaY = 0; }, 150);
      if (Math.abs(wheelDeltaY) >= 80) {
        const steps = Math.trunc(wheelDeltaY / 80);
        wheelDeltaY -= steps * 80;
        zoomByPercentStep(-steps * 10, e.clientX, e.clientY);
      }
    } else {
      hint.hidden = false;
      hint.classList.add('mermaid-viewer__hint--visible');
      if (hintTimeout) clearTimeout(hintTimeout);
      hintTimeout = setTimeout(() => {
        hint.classList.remove('mermaid-viewer__hint--visible');
        setTimeout(() => { hint.hidden = true; }, 300);
      }, 1500);
    }
  }, { passive: false });

  let isDragging = false;
  let dragStartX = 0;
  let dragStartY = 0;
  let initialPanX = 0;
  let initialPanY = 0;

  viewport.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || e.target.closest('.mermaid-viewer__toolbar, .mermaid-viewer__minimap')) return;
    isDragging = true;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    initialPanX = panX;
    initialPanY = panY;
    viewport.classList.add('mermaid-viewer__viewport--dragging');
  });

  const onMouseMove = (e) => {
    if (!viewer.isConnected) {
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      return;
    }
    if (isDragging) {
      panX = initialPanX + (e.clientX - dragStartX);
      panY = initialPanY + (e.clientY - dragStartY);
      clampPan();
      updateTransform();
    } else if (isMmDragging) {
      const dx = e.clientX - mmStartX;
      const dy = e.clientY - mmStartY;
      panX = mmStartPanX - (dx / (mmWidth / vbW)) * currentScale;
      panY = mmStartPanY - (dy / (mmHeight / vbH)) * currentScale;
      clampPan();
      updateTransform();
    }
  };

  let isMmDragging = false;
  let mmStartX = 0;
  let mmStartY = 0;
  let mmStartPanX = 0;
  let mmStartPanY = 0;

  const onMouseUp = () => {
    if (isDragging) {
      isDragging = false;
      viewport.classList.remove('mermaid-viewer__viewport--dragging');
    }
    if (isMmDragging) {
      isMmDragging = false;
      minimapViewport.classList.remove('mermaid-viewer__minimap-viewport--active');
    }
  };

  window.addEventListener('mousemove', onMouseMove);
  window.addEventListener('mouseup', onMouseUp);

  minimapViewport.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    isMmDragging = true;
    mmStartX = e.clientX;
    mmStartY = e.clientY;
    mmStartPanX = panX;
    mmStartPanY = panY;
    minimapViewport.classList.add('mermaid-viewer__minimap-viewport--active');
  });

  minimapCanvas.addEventListener('click', (e) => {
    e.stopPropagation();
    const rect = minimapCanvas.getBoundingClientRect();
    const targetContentX = (e.clientX - rect.left) / (mmWidth / vbW);
    const targetContentY = (e.clientY - rect.top) / (mmHeight / vbH);
    panX = (viewport.clientWidth / 2) - targetContentX * currentScale;
    panY = (viewport.clientHeight / 2) - targetContentY * currentScale;
    clampPan();
    updateTransform();
  });

  viewer.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && isFullscreen) {
      e.preventDefault();
      e.stopPropagation();
      toggleFullscreen();
    } else if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      e.stopPropagation();
      zoomByPercentStep(10);
    } else if (e.key === '-' || e.key === '_') {
      e.preventDefault();
      e.stopPropagation();
      zoomByPercentStep(-10);
    } else if (e.key === '0') {
      e.preventDefault();
      e.stopPropagation();
      fitDiagram();
    } else if (e.key === 'm' || e.key === 'M') {
      e.preventDefault();
      e.stopPropagation();
      minimapBtn.click();
    } else if (e.key === 'f' || e.key === 'F') {
      e.preventDefault();
      e.stopPropagation();
      toggleFullscreen();
    }
  });

  let lastObservedWidth = 0;
  const resizeObserver = new ResizeObserver(() => {
    if (!viewer.isConnected) {
      resizeObserver.disconnect();
      return;
    }
    const currentW = viewport.clientWidth;
    if (currentW && Math.abs(currentW - lastObservedWidth) > 5) {
      lastObservedWidth = currentW;
      const wasAtFit = Math.abs(currentScale - fitScale) < 0.001;
      applyAdaptiveDimensions();
      if (wasAtFit) fitDiagram();
    }
    clampPan();
    updateTransform();
  });
  resizeObserver.observe(viewport);

  requestAnimationFrame(() => fitDiagram());
}
