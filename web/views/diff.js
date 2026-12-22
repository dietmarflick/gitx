import { getDiff, getFile, getRawText, rawUrl } from '../api.js';
import { renderBpmnToElement, unmountBpmn } from '../bpmn-viewer.js';
import { renderMarkdownToElement } from '../markdown.js';
import { clear, el, emptyState } from '../util.js';

const MARKDOWN_EXT_RE = /\.(md|markdown|mdown|mkd|mkdn)$/i;
const BPMN_EXT_RE = /\.bpmn$/i;
const SVG_EXT_RE = /\.svg$/i;
const RASTER_IMAGE_EXT_RE = /\.(png|jpe?g|gif|webp|bmp|ico|avif)$/i;

export function isMarkdownPath(path) {
  return MARKDOWN_EXT_RE.test(String(path || ''));
}

export function isBpmnPath(path) {
  return BPMN_EXT_RE.test(String(path || ''));
}

export function isSvgPath(path) {
  return SVG_EXT_RE.test(String(path || ''));
}

export function isImagePath(path) {
  return isSvgPath(path) || RASTER_IMAGE_EXT_RE.test(String(path || ''));
}

export function isRichRenderablePath(path) {
  return isMarkdownPath(path) || isBpmnPath(path) || isImagePath(path);
}

export function availableModesForFile(source, path) {
  const hasDiff = source !== 'local';
  if (isMarkdownPath(path) || isBpmnPath(path) || isSvgPath(path)) {
    return hasDiff ? ['diff', 'render', 'file'] : ['render', 'file'];
  }
  if (isImagePath(path)) {
    return hasDiff ? ['diff', 'render'] : ['render'];
  }
  return hasDiff ? ['diff', 'file'] : ['file'];
}

function modeLabel(mode, path) {
  if (mode === 'diff') return 'Diff';
  if (mode === 'render') return isImagePath(path) && !isSvgPath(path) ? 'Preview' : 'Rendered';
  return isRichRenderablePath(path) ? 'Code' : 'File';
}

function rgbToCss(fg) {
  if (!Array.isArray(fg) || fg.length !== 3) return '';
  return `rgb(${fg[0]}, ${fg[1]}, ${fg[2]})`;
}

function renderImageViewer(body, params) {
  const src = rawUrl({ source: params.source, path: params.path, oid: params.oid || '' });
  let zoom = 1;
  let checkerboard = isSvgPath(params.path);

  const metaSpan = el('span', { class: 'image-viewer__meta', text: '' });
  const zoomBadge = el('span', { class: 'image-viewer__badge', text: 'Fit' });

  const stage = el('div', {
    class: `image-viewer__stage${checkerboard ? ' image-viewer__checkerboard' : ''}`,
  });
  const img = el('img', {
    class: 'image-viewer__img image-viewer__img--fit',
    src,
    alt: params.path,
  });

  const applyZoom = (mode) => {
    if (mode === 'fit') {
      zoom = 1;
      img.classList.add('image-viewer__img--fit');
      img.style.width = '';
      img.style.maxWidth = '';
      zoomBadge.textContent = 'Fit';
    } else {
      zoom = Math.max(0.1, Math.min(8, mode));
      img.classList.remove('image-viewer__img--fit');
      if (img.naturalWidth) {
        img.style.width = `${Math.round(img.naturalWidth * zoom)}px`;
        img.style.maxWidth = 'none';
      }
      zoomBadge.textContent = `${Math.round(zoom * 100)}%`;
    }
  };

  img.addEventListener('load', () => {
    const ext = (params.path.split('.').pop() || '').toUpperCase();
    const dims = img.naturalWidth && img.naturalHeight
      ? `${img.naturalWidth} × ${img.naturalHeight} px`
      : '';
    metaSpan.textContent = [ext, dims].filter(Boolean).join(' · ');
  });
  img.addEventListener('error', () => {
    clear(body);
    body.appendChild(emptyState('Failed to load image', params.path));
  });

  const checkerBtn = el('button', {
    class: `pill-btn${checkerboard ? ' active' : ''}`,
    type: 'button',
    text: 'Grid',
    title: 'Toggle checkerboard background',
    onClick: () => {
      checkerboard = !checkerboard;
      stage.classList.toggle('image-viewer__checkerboard', checkerboard);
      checkerBtn.classList.toggle('active', checkerboard);
    },
  });

  const toolbar = el('div', { class: 'image-viewer__toolbar' }, [
    metaSpan,
    el('span', { class: 'pane-spacer' }),
    el('button', { class: 'pill-btn', type: 'button', text: '−', title: 'Zoom out', onClick: () => applyZoom(img.classList.contains('image-viewer__img--fit') ? 0.75 : zoom / 1.25) }),
    zoomBadge,
    el('button', { class: 'pill-btn', type: 'button', text: '+', title: 'Zoom in', onClick: () => applyZoom(img.classList.contains('image-viewer__img--fit') ? 1.25 : zoom * 1.25) }),
    el('button', { class: 'pill-btn', type: 'button', text: '100%', title: 'Actual size', onClick: () => applyZoom(1) }),
    el('button', { class: 'pill-btn', type: 'button', text: 'Fit', title: 'Fit to pane', onClick: () => applyZoom('fit') }),
    checkerBtn,
  ]);

  stage.appendChild(img);
  body.appendChild(el('div', { class: 'image-viewer' }, [toolbar, stage]));
}

export async function renderFileViewer(container, params, state, onChangeMode, onToggleWrap, onBack) {
  unmountBpmn();
  clear(container);

  const modes = availableModesForFile(params.source, params.path);
  let mode = params.mode;
  if (!modes.includes(mode)) {
    mode = modes[0];
  }

  const showHistoryBtn = Boolean(params.path);
  const segmented = modes.length > 1
    ? el('div', { class: 'segmented' }, modes.map((m) => el('button', {
      type: 'button',
      class: mode === m ? 'active' : '',
      text: modeLabel(m, params.path),
      onClick: () => onChangeMode(m),
    })))
    : null;

  const showWrap = mode !== 'render';
  const wrapBtn = showWrap
    ? el('button', {
      class: `pill-btn${state.wrap ? ' active' : ''}`,
      type: 'button',
      text: 'Wrap',
      onClick: () => onToggleWrap(),
    })
    : null;

  const backBtn = params.parentCommit && onBack
    ? el('button', {
      class: 'icon-btn',
      type: 'button',
      title: `Back to commit ${params.parentCommit.short_oid || ''}`.trim(),
      'aria-label': 'Back to commit',
      onClick: () => onBack(),
      style: 'width:28px;height:28px;flex-shrink:0',
    }, [
      el('span', { text: '‹', style: 'font-size:20px;line-height:1' }),
    ])
    : null;

  const header = el('div', { class: 'pane-header' }, [
    backBtn,
    el('span', { class: 'pane-title mono', text: params.path, title: params.path }),
    el('span', { class: 'pane-spacer' }),
    showHistoryBtn ? el('span', { class: 'row-sub', id: 'viewer-stat' }) : null,
    wrapBtn,
    segmented,
  ]);
  const body = el('div', {
    class: `viewer-body${state.wrap && showWrap ? ' wrap' : ''}${mode === 'render' && (isBpmnPath(params.path) || isImagePath(params.path)) ? ' viewer-body--full' : ''}`,
  });
  container.appendChild(header);
  container.appendChild(body);
  body.appendChild(emptyState('Loading…', params.path));

  try {
    if (mode === 'render') {
      if (isImagePath(params.path)) {
        clear(body);
        renderImageViewer(body, params);
        return;
      }
      if (isBpmnPath(params.path)) {
        const xml = await getRawText({ source: params.source, path: params.path, oid: params.oid || '' });
        clear(body);
        await renderBpmnToElement(xml, body);
        return;
      }
      if (isMarkdownPath(params.path)) {
        const text = await getRawText({ source: params.source, path: params.path, oid: params.oid || '' });
        clear(body);
        const mdHost = el('article', { class: 'md-viewer' });
        body.appendChild(mdHost);
        await renderMarkdownToElement(text, mdHost, {
          source: params.source,
          path: params.path,
          oid: params.oid || '',
        });
        return;
      }
    }

    if (mode === 'diff' && params.source !== 'local') {
      const doc = await getDiff({ source: params.source, path: params.path, oid: params.oid || '' });
      clear(body);
      const stat = header.querySelector('#viewer-stat');
      if (stat && !doc.is_binary) {
        stat.appendChild(el('span', { class: 'stat-add', text: `+${doc.additions} ` }));
        stat.appendChild(el('span', { class: 'stat-del', text: `-${doc.deletions}` }));
      }
      if (doc.notice) {
        body.appendChild(el('div', { class: 'notice-bar', text: doc.notice }));
      }
      if (doc.is_binary) {
        body.appendChild(emptyState('Binary file', 'Diff preview is not available for binary files.'));
        return;
      }
      if (!doc.hunks || doc.hunks.length === 0) {
        if (!doc.notice) {
          body.appendChild(emptyState('No diff changes', 'Switch to File view to inspect contents.'));
        }
        return;
      }
      for (const hunk of doc.hunks) {
        const linesWrap = el('div');
        const chevron = el('span', { text: '▾' });
        const hunkHeader = el('div', {
          class: 'hunk-header',
          onClick: () => {
            const hidden = linesWrap.hidden;
            linesWrap.hidden = !hidden;
            chevron.textContent = hidden ? '▾' : '▸';
          },
        }, [chevron, el('span', { text: hunk.header })]);

        for (const line of hunk.lines || []) {
          const sig = line.kind === 'Added' ? '+' : line.kind === 'Removed' ? '-' : ' ';
          const textNode = el('span', { class: 'code-text' });
          for (const seg of line.segments || []) {
            if (seg.emphasized) {
              textNode.appendChild(el('span', {
                class: `seg-emph kind-${line.kind}`,
                text: seg.text,
              }));
            } else {
              textNode.appendChild(document.createTextNode(seg.text));
            }
          }
          linesWrap.appendChild(el('div', { class: `code-line kind-${line.kind}` }, [
            el('span', { class: 'line-num', text: line.old_line ?? '' }),
            el('span', { class: 'line-num', text: line.new_line ?? '' }),
            el('span', { class: 'line-sig', text: sig }),
            textNode,
          ]));
        }
        body.appendChild(el('div', { class: 'diff-hunk' }, [hunkHeader, linesWrap]));
      }
    } else {
      const doc = await getFile({ source: params.source, path: params.path, oid: params.oid || '' });
      clear(body);
      if (doc.notice) {
        body.appendChild(el('div', { class: 'notice-bar', text: doc.notice }));
      }
      if (doc.is_binary) {
        body.appendChild(emptyState('Binary file', 'Preview is not available for binary files.'));
        return;
      }
      if (!doc.lines || doc.lines.length === 0) {
        if (!doc.notice) body.appendChild(emptyState('Empty file', params.path));
        return;
      }
      const frag = document.createDocumentFragment();
      for (const line of doc.lines) {
        const textNode = el('span', { class: 'code-text' });
        for (const span of line.spans || []) {
          const styleParts = [];
          const col = rgbToCss(span.fg);
          if (col) styleParts.push(`color:${col}`);
          if (span.bold) styleParts.push('font-weight:700');
          if (span.italic) styleParts.push('font-style:italic');
          if (span.underline) styleParts.push('text-decoration:underline');
          if (styleParts.length > 0) {
            textNode.appendChild(el('span', { style: styleParts.join(';'), text: span.text }));
          } else {
            textNode.appendChild(document.createTextNode(span.text));
          }
        }
        frag.appendChild(el('div', {
          class: `code-line${line.is_added ? ' added-file-line' : ''}`,
        }, [
          el('span', { class: 'line-num', text: line.line_no }),
          textNode,
        ]));
      }
      body.appendChild(frag);
    }
  } catch (err) {
    clear(body);
    body.appendChild(emptyState('Failed to load', err.message || String(err)));
  }
}
