import { getCommitFiles, getCommits } from '../api.js';
import { clear, el, emptyState, statusCode, statusKey } from '../util.js';

function matchesCommit(commit, q) {
  if (!q) return true;
  if ((commit.subject || '').toLowerCase().includes(q)) return true;
  if ((commit.short_oid || '').toLowerCase().includes(q)) return true;
  if ((commit.oid || '').toLowerCase().includes(q)) return true;
  if ((commit.author || '').toLowerCase().includes(q)) return true;
  return (commit.refs || []).some((r) => (r.label || '').toLowerCase().includes(q));
}

export function createCommitsView(ctx) {
  let commits = [];
  let hasMore = false;
  let fileFilter = '';
  let textFilter = '';
  let selectedOid = null;

  const renderRows = (container, scroll) => {
    const prevScroll = scroll.scrollTop;
    clear(scroll);
    const q = textFilter.trim().toLowerCase();
    const filtered = q ? commits.filter((c) => matchesCommit(c, q)) : commits;

    if (commits.length === 0) {
      scroll.appendChild(emptyState('No commits', 'This repository has no commits yet.'));
      return;
    }
    if (filtered.length === 0) {
      scroll.appendChild(emptyState('No matching commits', 'Try a different filter.'));
      return;
    }

    for (const c of filtered) {
      const refs = (c.refs || []).map((r) =>
        el('span', { class: `ref-badge ref-${r.kind}`, text: r.label }),
      );
      const row = el('div', {
        class: `list-row commit-row${selectedOid === c.oid ? ' selected' : ''}`,
        onClick: () => {
          selectedOid = c.oid;
          scroll.querySelectorAll('.list-row.selected').forEach((r) => r.classList.remove('selected'));
          row.classList.add('selected');
          ctx.openCommit(c);
        },
      }, [
        el('div', { class: 'commit-subject', text: c.subject }),
        el('div', { class: 'commit-meta' }, [
          el('span', { class: 'oid', text: c.short_oid }),
          ...refs,
          el('span', { text: c.author }),
          el('span', { text: `· ${c.relative_date}` }),
        ]),
      ]);
      scroll.appendChild(row);
    }

    if (hasMore) {
      const btn = el('button', {
        class: 'pill-btn',
        type: 'button',
        text: 'Load more commits',
        onClick: async () => {
          btn.disabled = true;
          btn.textContent = 'Loading…';
          const more = await getCommits({ skip: commits.length, limit: 50, file: fileFilter });
          commits = commits.concat(more.commits || []);
          hasMore = Boolean(more.has_more);
          renderRows(container, scroll);
        },
      });
      scroll.appendChild(el('div', { class: 'load-more-wrap' }, [btn]));
    }
    scroll.scrollTop = prevScroll;
  };

  const renderList = (container) => {
    clear(container);
    const title = fileFilter ? `History: ${fileFilter}` : 'Commits';
    const header = el('div', { class: 'pane-header' }, [
      el('span', { class: 'pane-title', text: title }),
      el('span', { class: 'pane-spacer' }),
      fileFilter ? el('button', {
        class: 'pill-btn',
        type: 'button',
        text: 'Clear filter',
        onClick: () => {
          fileFilter = '';
          loadInitial(container);
        },
      }) : null,
    ]);
    const scroll = el('div', { class: 'pane-scroll' });
    const filterInput = el('input', {
      class: 'filter-input',
      type: 'search',
      placeholder: 'Filter commits… (f)',
      value: textFilter,
      onInput: (ev) => {
        textFilter = ev.target.value;
        renderRows(container, scroll);
      },
    });
    container.appendChild(header);
    container.appendChild(el('div', { class: 'filter-bar' }, [filterInput]));
    container.appendChild(scroll);
    renderRows(container, scroll);
  };

  const loadInitial = async (container) => {
    const data = await getCommits({ skip: 0, limit: 50, file: fileFilter });
    commits = data.commits || [];
    hasMore = Boolean(data.has_more);
    renderList(container);
  };

  return {
    async load(container, opts = {}) {
      if (typeof opts.file === 'string') fileFilter = opts.file;
      await loadInitial(container);
    },
  };
}

export async function renderCommitDetail(container, commit, ctx) {
  clear(container);
  const header = el('div', { class: 'pane-header' }, [
    el('span', { class: 'oid', text: commit.short_oid }),
    el('span', { class: 'pane-title', text: commit.subject || 'Commit details' }),
  ]);
  const scroll = el('div', { class: 'pane-scroll' });
  container.appendChild(header);
  container.appendChild(scroll);

  if (commit.author || commit.relative_date) {
    scroll.appendChild(el('div', { class: 'notice-bar' }, [
      el('div', { style: 'color:var(--text);font-weight:600;margin-bottom:4px', text: commit.subject || commit.oid }),
      el('div', { text: `${commit.author || ''} ${commit.relative_date ? `· ${commit.relative_date}` : ''}`.trim() }),
    ]));
  }

  const files = await getCommitFiles(commit.oid);
  if (!files || files.length === 0) {
    scroll.appendChild(emptyState('No file changes', 'This commit did not modify any files.'));
    return;
  }

  scroll.appendChild(el('div', { class: 'section-header' }, [
    el('span', { text: 'Changed files' }),
    el('span', { text: String(files.length) }),
  ]));

  for (const f of files) {
    const sk = statusKey(f.status);
    const code = statusCode(f.status);
    const stats = [];
    if (f.is_binary) {
      stats.push(el('span', { class: 'row-sub', text: 'binary' }));
    } else {
      if (f.additions > 0) stats.push(el('span', { class: 'stat-add', text: `+${f.additions}` }));
      if (f.deletions > 0) stats.push(el('span', { class: 'stat-del', text: `-${f.deletions}` }));
    }
    const row = el('div', {
      class: 'list-row',
      onClick: () => ctx.openFile({
        source: 'commit',
        oid: commit.oid,
        path: f.path,
        mode: 'diff',
        parentCommit: commit,
      }),
    }, [
      el('span', { class: `status-badge st-${sk}`, text: code }),
      el('span', { class: 'row-name', style: 'font-family:var(--font-mono);font-size:var(--code-font-size)', text: f.path }),
      el('span', { class: 'diff-stat', style: 'display:flex;gap:6px' }, stats),
    ]);
    scroll.appendChild(row);
  }
}
