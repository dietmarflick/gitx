import { getTree } from '../api.js';
import { clear, el, emptyState, laneColor } from '../util.js';

const SVG_NS = 'http://www.w3.org/2000/svg';
const CELL_W = 10;
const ROW_H = 28;

function svgEl(tag, attrs = {}) {
  const node = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) {
    node.setAttribute(k, String(v));
  }
  return node;
}

function cellKind(cell) {
  if (!cell) return '';
  return typeof cell.kind === 'object' ? 'Other' : cell.kind;
}

function buildGraphSvg(cells, prevCells, nextCells, maxCols) {
  const w = Math.max(24, maxCols * CELL_W + 6);
  const svg = svgEl('svg', {
    width: w,
    height: ROW_H,
    viewBox: `0 0 ${w} ${ROW_H}`,
    class: 'graph-svg',
    style: 'overflow:visible',
    'aria-hidden': 'true',
  });
  const midY = ROW_H / 2;
  const lineBase = { 'stroke-width': 2, 'stroke-linecap': 'round' };

  cells.forEach((cell, idx) => {
    const cx = idx * CELL_W + CELL_W / 2 + 2;
    const color = laneColor(cell.lane || 0);
    const kind = cellKind(cell);
    if (kind === 'Vertical') {
      svg.appendChild(svgEl('line', { x1: cx, y1: 0, x2: cx, y2: ROW_H, stroke: color, ...lineBase }));
    } else if (kind === 'Horizontal') {
      svg.appendChild(svgEl('line', { x1: cx - CELL_W, y1: midY, x2: cx + CELL_W, y2: midY, stroke: color, ...lineBase }));
    } else if (kind === 'Slash') {
      svg.appendChild(svgEl('line', { x1: cx + CELL_W, y1: 0, x2: cx - CELL_W, y2: ROW_H, stroke: color, ...lineBase }));
    } else if (kind === 'Backslash') {
      svg.appendChild(svgEl('line', { x1: cx - CELL_W, y1: 0, x2: cx + CELL_W, y2: ROW_H, stroke: color, ...lineBase }));
    } else if (kind === 'Commit') {
      const hasPrev =
        ['Vertical', 'Commit'].includes(cellKind(prevCells && prevCells[idx])) ||
        cellKind(prevCells && prevCells[idx - 1]) === 'Backslash' ||
        cellKind(prevCells && prevCells[idx + 1]) === 'Slash';
      const hasNext =
        ['Vertical', 'Commit'].includes(cellKind(nextCells && nextCells[idx])) ||
        cellKind(nextCells && nextCells[idx - 1]) === 'Slash' ||
        cellKind(nextCells && nextCells[idx + 1]) === 'Backslash';

      if (hasPrev) {
        svg.appendChild(svgEl('line', { x1: cx, y1: 0, x2: cx, y2: midY, stroke: color, ...lineBase }));
      }
      if (hasNext) {
        svg.appendChild(svgEl('line', { x1: cx, y1: midY, x2: cx, y2: ROW_H, stroke: color, ...lineBase }));
      }
      svg.appendChild(svgEl('circle', { cx, cy: midY, r: 4, fill: color }));
    }
  });
  return svg;
}

function matchesGraphCommit(commit, q) {
  if (!commit) return false;
  if ((commit.subject || '').toLowerCase().includes(q)) return true;
  if ((commit.short_oid || '').toLowerCase().includes(q)) return true;
  if ((commit.oid || '').toLowerCase().includes(q)) return true;
  if ((commit.author || '').toLowerCase().includes(q)) return true;
  return (commit.refs || []).some((r) => (r.label || '').toLowerCase().includes(q));
}

export function createGraphView(ctx) {
  let selectedOid = null;
  let lastDigest = '';
  let filter = '';
  let cachedRows = [];

  const renderRows = (scroll) => {
    const prevScroll = scroll.scrollTop;
    clear(scroll);
    if (!cachedRows || cachedRows.length === 0) {
      scroll.appendChild(emptyState('No graph history', 'Not a Git repository or no commits yet.'));
      return;
    }

    const q = filter.trim().toLowerCase();
    if (q) {
      const matched = cachedRows.filter((r) => matchesGraphCommit(r.commit, q));
      if (matched.length === 0) {
        scroll.appendChild(emptyState('No matching commits', 'Try a different filter.'));
        return;
      }
      for (const r of matched) {
        const commit = r.commit;
        const refs = (commit.refs || []).map((ref) =>
          el('span', { class: `ref-badge ref-${ref.kind}`, text: ref.label }),
        );
        const row = el('div', {
          class: `graph-row${selectedOid === commit.oid ? ' selected' : ''}`,
          onClick: () => {
            selectedOid = commit.oid;
            scroll.querySelectorAll('.graph-row.selected').forEach((n) => n.classList.remove('selected'));
            row.classList.add('selected');
            ctx.openCommit(commit);
          },
        }, [
          el('div', { class: 'graph-info', style: 'padding-left:6px' }, [
            el('span', { class: 'oid', style: 'font-size:11.5px', text: commit.short_oid }),
            ...refs,
            el('span', { class: 'graph-subject', text: commit.subject }),
          ]),
        ]);
        scroll.appendChild(row);
      }
      scroll.scrollTop = prevScroll;
      return;
    }

    const maxCols = cachedRows.reduce((m, r) => Math.max(m, (r.graph || []).length), 1);
    cachedRows.forEach((r, i) => {
      const commit = r.commit;
      const prevCells = i > 0 ? cachedRows[i - 1].graph : null;
      const nextCells = i + 1 < cachedRows.length ? cachedRows[i + 1].graph : null;
      const graphSvg = buildGraphSvg(r.graph || [], prevCells, nextCells, maxCols);
      if (!commit) {
        scroll.appendChild(el('div', { class: 'graph-row', style: 'cursor:default' }, [graphSvg]));
        return;
      }
      const refs = (commit.refs || []).map((ref) =>
        el('span', { class: `ref-badge ref-${ref.kind}`, text: ref.label }),
      );
      const row = el('div', {
        class: `graph-row${selectedOid === commit.oid ? ' selected' : ''}`,
        onClick: () => {
          selectedOid = commit.oid;
          scroll.querySelectorAll('.graph-row.selected').forEach((n) => n.classList.remove('selected'));
          row.classList.add('selected');
          ctx.openCommit(commit);
        },
      }, [
        graphSvg,
        el('div', { class: 'graph-info' }, [
          el('span', { class: 'oid', style: 'font-size:11.5px', text: commit.short_oid }),
          ...refs,
          el('span', { class: 'graph-subject', text: commit.subject }),
        ]),
      ]);
      scroll.appendChild(row);
    });
    scroll.scrollTop = prevScroll;
  };

  return {
    async load(container, opts = {}) {
      const prevScroll = container.querySelector('.pane-scroll')?.scrollTop || 0;
      const rows = await getTree(150);
      const digest = JSON.stringify(rows);
      if (opts.background && digest === lastDigest) return;
      lastDigest = digest;
      cachedRows = rows || [];

      clear(container);
      container.appendChild(el('div', { class: 'pane-header' }, [
        el('span', { class: 'pane-title', text: 'Commit Graph' }),
      ]));
      const scroll = el('div', { class: 'pane-scroll' });
      const filterInput = el('input', {
        class: 'filter-input',
        type: 'search',
        placeholder: 'Filter graph… (f)',
        value: filter,
        onInput: (ev) => {
          filter = ev.target.value;
          renderRows(scroll);
        },
      });
      container.appendChild(el('div', { class: 'filter-bar' }, [filterInput]));
      container.appendChild(scroll);
      renderRows(scroll);
      scroll.scrollTop = prevScroll;
    },
  };
}
