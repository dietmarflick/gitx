import { getChanges } from '../api.js';
import { clear, el, emptyState, statusCode, statusKey } from '../util.js';

export function createChangesView(ctx) {
  let selectedKey = null;
  let lastDigest = '';
  let filter = '';
  let cachedData = null;

  const renderGroup = (scroll, title, items, source, q) => {
    const filtered = q
      ? (items || []).filter((ch) => ch.path.toLowerCase().includes(q))
      : (items || []);
    if (filtered.length === 0) return 0;
    scroll.appendChild(el('div', { class: 'section-header' }, [
      el('span', { text: title }),
      el('span', { text: String(filtered.length) }),
    ]));
    for (const ch of filtered) {
      const key = `${source}:${ch.path}`;
      const sk = statusKey(ch.status);
      const code = statusCode(ch.status);
      const row = el('div', {
        class: `list-row${selectedKey === key ? ' selected' : ''}`,
        dataset: { key },
        onClick: () => {
          selectedKey = key;
          ctx.openFile({ source, path: ch.path, mode: 'diff' });
          scroll.querySelectorAll('.list-row.selected').forEach((r) => r.classList.remove('selected'));
          row.classList.add('selected');
        },
      }, [
        el('span', { class: `status-badge st-${sk}`, text: code }),
        el('span', { class: 'row-name', style: 'font-family:var(--font-mono);font-size:var(--code-font-size)', text: ch.path }),
      ]);
      scroll.appendChild(row);
    }
    return filtered.length;
  };

  const renderRows = (scroll) => {
    const prevScroll = scroll.scrollTop;
    clear(scroll);
    const data = cachedData;
    if (!data || !data.in_repo) {
      scroll.appendChild(emptyState('Not a Git repository', 'Open Explore to browse files in this folder.'));
      return;
    }

    const total = data.staged.length + data.unstaged.length + data.untracked.length;
    if (total === 0) {
      scroll.appendChild(emptyState('Working tree clean', 'No staged, unstaged, or untracked changes.'));
      return;
    }

    const q = filter.trim().toLowerCase();
    let shown = 0;
    shown += renderGroup(scroll, 'Staged', data.staged, 'staged', q);
    shown += renderGroup(scroll, 'Unstaged', data.unstaged, 'unstaged', q);
    shown += renderGroup(scroll, 'Untracked', data.untracked, 'untracked', q);
    if (shown === 0) {
      scroll.appendChild(emptyState('No matching changes', 'Try a different filter.'));
    }
    scroll.scrollTop = prevScroll;
  };

  return {
    async load(container, opts = {}) {
      const prevScroll = container.querySelector('.pane-scroll')?.scrollTop || 0;
      const data = await getChanges();
      const digest = JSON.stringify(data);
      if (opts.background && digest === lastDigest) return;
      lastDigest = digest;
      cachedData = data;

      clear(container);
      container.appendChild(el('div', { class: 'pane-header' }, [
        el('span', { class: 'pane-title', text: 'Working Changes' }),
      ]));
      const scroll = el('div', { class: 'pane-scroll' });
      const filterInput = el('input', {
        class: 'filter-input',
        type: 'search',
        placeholder: 'Filter changes… (f)',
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
