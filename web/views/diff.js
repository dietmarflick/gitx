import { getDiff, getFile } from '../api.js';
import { clear, el, emptyState } from '../util.js';

function rgbToCss(fg) {
  if (!Array.isArray(fg) || fg.length !== 3) return '';
  return `rgb(${fg[0]}, ${fg[1]}, ${fg[2]})`;
}

export async function renderFileViewer(container, params, state, onChangeMode, onToggleWrap, onBack) {
  clear(container);
  const mode = params.mode === 'file' ? 'file' : 'diff';
  const showHistoryBtn = Boolean(params.path);

  const segmented = el('div', { class: 'segmented' }, [
    el('button', {
      type: 'button',
      class: mode === 'diff' ? 'active' : '',
      text: 'Diff',
      onClick: () => onChangeMode('diff'),
    }),
    el('button', {
      type: 'button',
      class: mode === 'file' ? 'active' : '',
      text: 'File',
      onClick: () => onChangeMode('file'),
    }),
  ]);

  const wrapBtn = el('button', {
    class: `pill-btn${state.wrap ? ' active' : ''}`,
    type: 'button',
    text: 'Wrap',
    onClick: () => onToggleWrap(),
  });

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
    params.source !== 'local' ? segmented : null,
  ]);
  const body = el('div', { class: `viewer-body${state.wrap ? ' wrap' : ''}` });
  container.appendChild(header);
  container.appendChild(body);
  body.appendChild(emptyState('Loading…', params.path));

  try {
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
