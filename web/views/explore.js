import { getExplore } from '../api.js';
import { clear, el, emptyState, exploreBadge } from '../util.js';
import { isRichRenderablePath } from './diff.js';

const RANK = {
  Clean: 0,
  Untracked: 1,
  Added: 2,
  Modified: 3,
  Deleted: 4,
  Conflicted: 5,
};

const SVG_NS = 'http://www.w3.org/2000/svg';

function createChevronSvg() {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('width', '14');
  svg.setAttribute('height', '14');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.75');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(SVG_NS, 'path');
  path.setAttribute('d', 'M6 3.5L10.5 8L6 12.5');
  svg.appendChild(path);
  return svg;
}

function createGitIconSvg() {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('width', '13');
  svg.setAttribute('height', '13');
  svg.setAttribute('fill', 'currentColor');
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(SVG_NS, 'path');
  path.setAttribute(
    'd',
    'M23.546 10.93L13.067.452c-.604-.603-1.582-.603-2.188 0L8.708 2.627l2.76 2.76c.645-.215 1.379-.07 1.889.441.516.515.658 1.258.438 1.9l2.658 2.66c.645-.223 1.387-.078 1.9.435.721.72.721 1.884 0 2.604-.719.719-1.881.719-2.6 0-.539-.541-.674-1.337-.404-1.996L12.86 8.955v6.525c.176.086.342.203.488.348.713.721.713 1.883 0 2.6-.719.721-1.889.721-2.609 0-.719-.719-.719-1.879 0-2.598.182-.18.387-.316.605-.406V8.835c-.217-.091-.424-.222-.6-.401-.545-.545-.676-1.342-.396-2.009L7.636 3.7.45 10.881c-.6.605-.6 1.584 0 2.189l10.48 10.477c.604.604 1.582.604 2.186 0l10.43-10.43c.605-.603.605-1.582 0-2.187',
  );
  svg.appendChild(path);
  return svg;
}

function buildTree(entries) {
  const root = { name: '', relPath: '', isDir: true, status: 'Clean', children: new Map(), entry: null };
  for (const entry of entries) {
    const parts = entry.rel_path.split('/').filter(Boolean);
    let node = root;
    let acc = '';
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      acc = acc ? `${acc}/${part}` : part;
      const isLast = i === parts.length - 1;
      if (!node.children.has(part)) {
        node.children.set(part, {
          name: part,
          relPath: acc,
          isDir: !isLast,
          status: isLast ? entry.status : 'Clean',
          children: new Map(),
          entry: isLast ? entry : null,
        });
      }
      const next = node.children.get(part);
      if (RANK[entry.status] > RANK[next.status]) {
        next.status = entry.status;
      }
      node = next;
    }
  }
  return root;
}

function flatten(node, expanded, depth, out) {
  const children = Array.from(node.children.values()).sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
    return a.name.localeCompare(b.name);
  });
  for (const child of children) {
    out.push({ ...child, depth });
    if (child.isDir && expanded.has(child.relPath)) {
      flatten(child, expanded, depth + 1, out);
    }
  }
}

export function createExploreView(ctx) {
  const expanded = new Set();
  let allDirs = [];
  let rawEntries = [];
  let inRepo = true;
  let filter = '';
  let initialized = false;
  let selectedPath = null;
  let lastDigest = '';

  const renderList = (container) => {
    clear(container);
    const foldBtn = el('button', {
      class: 'pill-btn',
      type: 'button',
      text: expanded.size > 0 ? 'Collapse' : 'Expand',
      onClick: () => {
        if (expanded.size > 0) expanded.clear();
        else allDirs.forEach((d) => expanded.add(d));
        renderRows(scroll);
        foldBtn.textContent = expanded.size > 0 ? 'Collapse' : 'Expand';
      },
    });
    const header = el('div', { class: 'pane-header' }, [
      el('span', { class: 'pane-title', text: 'Explore' }),
      el('span', { class: 'pane-spacer' }),
      foldBtn,
    ]);
    const filterInput = el('input', {
      class: 'filter-input',
      type: 'search',
      placeholder: 'Filter files… (f)',
      value: filter,
      onInput: (ev) => {
        filter = ev.target.value;
        renderRows(scroll);
      },
    });
    const scroll = el('div', { class: 'pane-scroll' });
    container.appendChild(header);
    container.appendChild(el('div', { class: 'filter-bar' }, [filterInput]));
    container.appendChild(scroll);
    renderRows(scroll);
  };

  const renderRows = (scroll) => {
    const prevScroll = scroll.scrollTop;
    clear(scroll);
    const q = filter.trim().toLowerCase();
    const filtered = q
      ? rawEntries.filter((e) => e.rel_path.toLowerCase().includes(q))
      : rawEntries;

    if (filtered.length === 0) {
      scroll.appendChild(emptyState('No files', q ? 'Try a different filter.' : 'Directory is empty.'));
      return;
    }

    if (q) {
      for (const entry of filtered) {
        const badge = exploreBadge(entry.status);
        const row = el('div', {
          class: `list-row tree-row${selectedPath === entry.rel_path ? ' selected' : ''}`,
          dataset: { path: entry.rel_path },
          onClick: () => openEntry(entry, scroll, row),
        }, [
          el('span', { class: `row-name st-${entry.status}`, text: entry.rel_path }),
          badge ? el('span', { class: `status-badge st-${entry.status}`, text: badge }) : null,
        ]);
        scroll.appendChild(row);
      }
      return;
    }

    const tree = buildTree(filtered);
    const rows = [];
    flatten(tree, expanded, 0, rows);
    const childRepos = ctx.getChildRepos ? ctx.getChildRepos() : null;
    const childRepoStatuses = ctx.getChildRepoStatuses ? ctx.getChildRepoStatuses() : {};
    for (const item of rows) {
      const isChildRepo = Boolean(
        !inRepo && item.isDir && item.depth === 0 && childRepos && childRepos.has(item.name),
      );
      const badge = item.isDir && item.status === 'Clean' ? '' : exploreBadge(item.status);
      const isOpen = expanded.has(item.relPath);
      const repoStatus = isChildRepo ? (childRepoStatuses[item.name] || 'clean') : 'clean';
      const repoStatusClass = repoStatus && repoStatus !== 'clean' ? ` status-${repoStatus}` : '';
      const repoBadge = isChildRepo
        ? el('button', {
            class: `repo-git-badge${repoStatusClass}`,
            type: 'button',
            title: `Open ${item.name} as Git repository`,
            'aria-label': `Open ${item.name} as Git repository`,
            onClick: (ev) => {
              ev.stopPropagation();
              if (ctx.switchRepo) ctx.switchRepo(item.name);
            },
          }, [createGitIconSvg()])
        : null;
      const row = el('div', {
        class: `list-row tree-row${selectedPath === item.relPath ? ' selected' : ''}`,
        style: `padding-left:${10 + item.depth * 14}px`,
        dataset: { path: item.relPath },
        onClick: () => {
          if (item.isDir) {
            if (expanded.has(item.relPath)) expanded.delete(item.relPath);
            else expanded.add(item.relPath);
            renderRows(scroll);
          } else if (item.entry) {
            openEntry(item.entry, scroll, row);
          }
        },
      }, [
        el(
          'span',
          {
            class: `tree-chevron${item.isDir ? (isOpen ? ' is-dir open' : ' is-dir') : ''}`,
          },
          item.isDir ? [createChevronSvg()] : [],
        ),
        repoBadge,
        el('span', { class: `row-name st-${item.status}`, text: item.name }),
        badge ? el('span', { class: `status-badge st-${item.status}`, text: badge }) : null,
      ]);
      scroll.appendChild(row);
    }
    scroll.scrollTop = prevScroll;
  };

  const openEntry = (entry, scroll, row) => {
    selectedPath = entry.rel_path;
    if (scroll) {
      scroll.querySelectorAll('.list-row.selected').forEach((r) => r.classList.remove('selected'));
    }
    if (row) {
      row.classList.add('selected');
    }
    let source = 'working';
    if (!inRepo) source = 'local';
    else if (entry.working_group === 'Staged') source = 'staged';
    else if (entry.working_group === 'Unstaged') source = 'unstaged';
    else if (entry.working_group === 'Untracked') source = 'untracked';
    const defaultMode = isRichRenderablePath(entry.rel_path) ? 'render' : 'file';
    ctx.openFile({ source, path: entry.rel_path, mode: defaultMode });
  };

  return {
    async load(container, opts = {}) {
      const prevScroll = container.querySelector('.pane-scroll')?.scrollTop || 0;
      const data = await getExplore();
      const digest = JSON.stringify(data);
      if (opts.background && digest === lastDigest) return;
      lastDigest = digest;
      inRepo = data.in_repo;
      rawEntries = data.entries || [];
      const dirSet = new Set();
      for (const e of rawEntries) {
        const parts = e.rel_path.split('/');
        let acc = '';
        for (let i = 0; i < parts.length - 1; i++) {
          acc = acc ? `${acc}/${parts[i]}` : parts[i];
          dirSet.add(acc);
        }
      }
      allDirs = Array.from(dirSet);
      if (!initialized) {
        initialized = true;
      }
      renderList(container);
      const scroll = container.querySelector('.pane-scroll');
      if (scroll) scroll.scrollTop = prevScroll;
    },
    setSelected(path) {
      selectedPath = path;
    },
    reset() {
      expanded.clear();
      allDirs = [];
      rawEntries = [];
      filter = '';
      initialized = false;
      selectedPath = null;
      lastDigest = '';
    },
  };
}
