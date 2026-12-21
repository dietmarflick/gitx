import { getConfig, getStatus, saveConfig, subscribeEvents } from './api.js';
import { initPalette } from './palette.js';
import { initSplitter } from './splitter.js';
import { branchDisplay, clear, el, emptyState } from './util.js';
import { createChangesView } from './views/changes.js';
import { createCommitsView, renderCommitDetail } from './views/commits.js';
import { renderFileViewer } from './views/diff.js';
import { createExploreView } from './views/explore.js';
import { createGraphView } from './views/graph.js';

const appShell = document.getElementById('app');
const listPane = document.getElementById('list-pane');
const detailPane = document.getElementById('detail-pane');
const mobileBackBtn = document.getElementById('btn-mobile-back');
const helpBackdrop = document.getElementById('help-backdrop');
const liveIndicator = document.getElementById('live-indicator');

const state = {
  view: 'explore',
  detail: null, // { type: 'file' | 'commit', ... }
  wrap: localStorage.getItem('gitx.wrap') === '1',
  theme: localStorage.getItem('gitx.theme') || '',
};

if (state.theme) {
  document.documentElement.dataset.theme = state.theme;
}

const showMobileDetail = (show) => {
  appShell.classList.toggle('show-detail', Boolean(show));
  mobileBackBtn.hidden = !show;
};

const renderWelcomeDetail = () => {
  clear(detailPane);
  detailPane.appendChild(
    emptyState('Select a file or commit', 'Press / or Ctrl+K for commands. Read-only web UI.'),
  );
};

const updateNavActive = () => {
  document.querySelectorAll('[data-view]').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.view === state.view);
  });
};

const writeHash = () => {
  if (state.detail && state.detail.type === 'file') {
    const p = new URLSearchParams({
      source: state.detail.source,
      path: state.detail.path,
      mode: state.detail.mode || 'diff',
    });
    if (state.detail.oid) p.set('oid', state.detail.oid);
    history.replaceState(null, '', `#/diff?${p}`);
    return;
  }
  if (state.detail && state.detail.type === 'commit') {
    history.replaceState(null, '', `#/commits/${encodeURIComponent(state.detail.commit.oid)}`);
    return;
  }
  history.replaceState(null, '', `#/${state.view}`);
};

const viewCtx = {
  openFile(params) {
    state.detail = { type: 'file', ...params };
    showMobileDetail(true);
    writeHash();
    renderCurrentDetail();
  },
  openCommit(commit) {
    state.detail = { type: 'commit', commit };
    showMobileDetail(true);
    writeHash();
    renderCurrentDetail();
  },
};

const views = {
  explore: createExploreView(viewCtx),
  changes: createChangesView(viewCtx),
  commits: createCommitsView(viewCtx),
  tree: createGraphView(viewCtx),
};

const goBackFromDetail = () => {
  if (state.detail && state.detail.type === 'file' && state.detail.parentCommit) {
    state.detail = { type: 'commit', commit: state.detail.parentCommit };
    showMobileDetail(true);
    writeHash();
    renderCurrentDetail();
    return true;
  }
  if (appShell.classList.contains('show-detail')) {
    showMobileDetail(false);
    state.detail = null;
    writeHash();
    return true;
  }
  return false;
};

async function renderCurrentDetail() {
  if (!state.detail) {
    renderWelcomeDetail();
    return;
  }
  if (state.detail.type === 'commit') {
    await renderCommitDetail(detailPane, state.detail.commit, viewCtx);
    return;
  }
  if (state.detail.type === 'file') {
    await renderFileViewer(
      detailPane,
      state.detail,
      state,
      (newMode) => {
        state.detail.mode = newMode;
        writeHash();
        renderCurrentDetail();
      },
      () => {
        state.wrap = !state.wrap;
        localStorage.setItem('gitx.wrap', state.wrap ? '1' : '0');
        renderCurrentDetail();
      },
      goBackFromDetail,
    );
  }
}

async function switchView(viewName, { keepDetail = false } = {}) {
  if (!views[viewName]) return;
  state.view = viewName;
  updateNavActive();
  if (!keepDetail) {
    showMobileDetail(false);
  }
  writeHash();
  try {
    await views[viewName].load(listPane);
  } catch (err) {
    clear(listPane);
    listPane.appendChild(emptyState('Error', err.message || String(err)));
  }
}

async function refreshStatus() {
  try {
    const status = await getStatus();
    document.getElementById('repo-name').textContent = status.repo_name || 'gitx';
    document.title = `gitx — ${status.repo_name || 'repo'}`;
    document.getElementById('branch-pill').textContent = branchDisplay(status);

    const chips = document.getElementById('status-chips');
    clear(chips);
    if (status.in_repo) {
      if (status.conflicted_count > 0) chips.appendChild(el('span', { class: 'chip conflicted', text: `${status.conflicted_count} conflict` }));
      if (status.staged_count > 0) chips.appendChild(el('span', { class: 'chip staged', text: `${status.staged_count} staged` }));
      if (status.unstaged_count > 0) chips.appendChild(el('span', { class: 'chip unstaged', text: `${status.unstaged_count} mod` }));
      if (status.untracked_count > 0) chips.appendChild(el('span', { class: 'chip untracked', text: `${status.untracked_count} new` }));
      if (status.staged_count === 0 && status.unstaged_count === 0 && status.untracked_count === 0 && status.conflicted_count === 0) {
        chips.appendChild(el('span', { class: 'chip clean', text: 'clean' }));
      }
    }
    const badge = document.getElementById('badge-changes');
    const total = (status.staged_count || 0) + (status.unstaged_count || 0) + (status.untracked_count || 0);
    badge.hidden = total === 0;
    badge.textContent = String(total);
  } catch {
    // Ignore transient status refresh errors
  }
}

const toggleTheme = () => {
  const current = document.documentElement.dataset.theme;
  const prefersLight = window.matchMedia('(prefers-color-scheme: light)').matches;
  const isLight = current === 'light' || (!current && prefersLight);
  const next = isLight ? 'dark' : 'light';
  document.documentElement.dataset.theme = next;
  state.theme = next;
  localStorage.setItem('gitx.theme', next);
};

const openHelp = () => { helpBackdrop.hidden = false; };
const closeHelp = () => { helpBackdrop.hidden = true; };

const fontSizeRange = document.getElementById('font-size-range');
const fontSizeValue = document.getElementById('font-size-value');
let currentFontSize = 14;
let saveFontTimer = null;

const applyFontSize = (size, { persist = false } = {}) => {
  const clamped = Math.min(28, Math.max(10, Math.round(Number(size) || 14)));
  currentFontSize = clamped;
  document.documentElement.style.setProperty('--font-size', `${clamped}px`);
  document.documentElement.style.setProperty('--code-font-size', `${Math.max(9, clamped - 1.5)}px`);
  fontSizeRange.value = String(clamped);
  fontSizeValue.textContent = `${clamped}px`;
  if (persist) {
    if (saveFontTimer) clearTimeout(saveFontTimer);
    saveFontTimer = setTimeout(() => {
      saveConfig({ font_size: clamped }).catch(() => {});
    }, 150);
  }
};

document.getElementById('btn-font').addEventListener('click', openHelp);
document.getElementById('btn-font-dec').addEventListener('click', () => applyFontSize(currentFontSize - 1, { persist: true }));
document.getElementById('btn-font-inc').addEventListener('click', () => applyFontSize(currentFontSize + 1, { persist: true }));
document.getElementById('btn-font-reset').addEventListener('click', () => applyFontSize(14, { persist: true }));
fontSizeRange.addEventListener('input', (ev) => applyFontSize(ev.target.value, { persist: true }));

const palette = initPalette([
  { name: '/explore', description: 'Browse repository files as a tree', action: () => switchView('explore') },
  { name: '/changes', description: 'View staged, unstaged, and untracked changes', action: () => switchView('changes') },
  { name: '/commits', description: 'Browse commit history', action: () => switchView('commits') },
  { name: '/tree', description: 'Visual Git commit graph', action: () => switchView('tree') },
  { name: '/font', description: 'Adjust font size (saved in ~/.gitx.conf)', action: openHelp },
  { name: '/theme', description: 'Toggle dark / light theme', action: toggleTheme },
  { name: '/help', description: 'Show keyboard and touch shortcuts', action: openHelp },
]);

document.querySelectorAll('[data-view]').forEach((btn) => {
  btn.addEventListener('click', () => switchView(btn.dataset.view));
});
document.getElementById('btn-theme').addEventListener('click', toggleTheme);
document.getElementById('btn-palette').addEventListener('click', () => palette.open());
document.getElementById('btn-help').addEventListener('click', openHelp);
document.getElementById('help-close').addEventListener('click', closeHelp);
helpBackdrop.addEventListener('click', (ev) => {
  if (ev.target === helpBackdrop) closeHelp();
});
mobileBackBtn.addEventListener('click', () => {
  goBackFromDetail();
});

// Swipe right to go back on mobile
let touchStartX = null;
let touchStartY = null;
detailPane.addEventListener('touchstart', (ev) => {
  if (ev.touches.length !== 1) return;
  touchStartX = ev.touches[0].clientX;
  touchStartY = ev.touches[0].clientY;
}, { passive: true });
detailPane.addEventListener('touchend', (ev) => {
  if (touchStartX === null || ev.changedTouches.length !== 1) return;
  const dx = ev.changedTouches[0].clientX - touchStartX;
  const dy = Math.abs(ev.changedTouches[0].clientY - touchStartY);
  touchStartX = null;
  touchStartY = null;
  if (dx > 80 && dy < 48 && appShell.classList.contains('show-detail')) {
    goBackFromDetail();
  }
}, { passive: true });

// Keyboard focus tracking between list and detail panes
let activePane = 'list';
const setActivePane = (pane) => {
  activePane = pane;
  listPane.classList.toggle('kbd-focus', pane === 'list');
  detailPane.classList.toggle('kbd-focus', pane === 'detail');
};
setActivePane('list');
listPane.addEventListener('pointerdown', () => setActivePane('list'));
detailPane.addEventListener('pointerdown', () => setActivePane('detail'));

const getSelectableRows = (container) =>
  Array.from(container.querySelectorAll('.list-row, .graph-row')).filter(
    (row) => !row.style.cursor || row.style.cursor !== 'default',
  );

const moveRowSelection = (container, delta) => {
  const rows = getSelectableRows(container);
  if (rows.length === 0) return null;
  const curIdx = rows.findIndex((r) => r.classList.contains('selected'));
  let nextIdx;
  if (curIdx === -1) {
    nextIdx = delta >= 0 ? 0 : rows.length - 1;
  } else {
    nextIdx = Math.max(0, Math.min(rows.length - 1, curIdx + delta));
  }
  rows.forEach((r) => r.classList.remove('selected'));
  const target = rows[nextIdx];
  target.classList.add('selected');
  target.scrollIntoView({ block: 'nearest' });
  return target;
};

const jumpRowSelection = (container, toEnd) => {
  const rows = getSelectableRows(container);
  if (rows.length === 0) return null;
  rows.forEach((r) => r.classList.remove('selected'));
  const target = toEnd ? rows[rows.length - 1] : rows[0];
  target.classList.add('selected');
  target.scrollIntoView({ block: 'nearest' });
  return target;
};

const activateSelectedRow = (container) => {
  const rows = getSelectableRows(container);
  if (rows.length === 0) return false;
  const target = rows.find((r) => r.classList.contains('selected')) || rows[0];
  target.classList.add('selected');
  target.click();
  return true;
};

// Keyboard shortcuts
window.addEventListener('keydown', (ev) => {
  const tag = ev.target && ev.target.tagName;
  const isFilterInput = Boolean(ev.target && ev.target.classList && ev.target.classList.contains('filter-input'));
  const inInput = tag === 'INPUT' || tag === 'TEXTAREA';

  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k') {
    ev.preventDefault();
    if (palette.isOpen()) palette.close();
    else palette.open();
    return;
  }

  if (ev.key === 'Escape') {
    if (palette.isOpen()) { palette.close(); return; }
    if (!helpBackdrop.hidden) { closeHelp(); return; }
    if (isFilterInput) {
      if (ev.target.value) {
        ev.target.value = '';
        ev.target.dispatchEvent(new Event('input', { bubbles: true }));
      } else {
        ev.target.blur();
      }
      setActivePane('list');
      return;
    }
    if (goBackFromDetail()) {
      return;
    }
  }

  if (palette.isOpen() || !helpBackdrop.hidden) return;

  // Inside filter inputs: allow arrow keys to pick items and Enter to open them.
  if (isFilterInput) {
    if (ev.key === 'ArrowDown') {
      ev.preventDefault();
      moveRowSelection(listPane, 1);
      return;
    }
    if (ev.key === 'ArrowUp') {
      ev.preventDefault();
      moveRowSelection(listPane, -1);
      return;
    }
    if (ev.key === 'Enter') {
      ev.preventDefault();
      if (activateSelectedRow(listPane)) {
        ev.target.blur();
      }
      return;
    }
    return;
  }

  if (inInput) return;

  if (ev.key === 'Tab') {
    ev.preventDefault();
    setActivePane(activePane === 'list' ? 'detail' : 'list');
    return;
  }

  const paneEl = activePane === 'detail' ? detailPane : listPane;
  const viewerEl = activePane === 'detail' ? detailPane.querySelector('.viewer-body') : null;

  if (ev.key === 'ArrowDown' || ev.key === 'j') {
    ev.preventDefault();
    if (viewerEl) viewerEl.scrollBy({ top: 44 });
    else moveRowSelection(paneEl, 1);
  } else if (ev.key === 'ArrowUp' || ev.key === 'k') {
    ev.preventDefault();
    if (viewerEl) viewerEl.scrollBy({ top: -44 });
    else moveRowSelection(paneEl, -1);
  } else if (ev.key === 'PageDown') {
    ev.preventDefault();
    const scroller = viewerEl || paneEl.querySelector('.pane-scroll');
    if (scroller) scroller.scrollBy({ top: Math.max(120, scroller.clientHeight - 48) });
  } else if (ev.key === 'PageUp') {
    ev.preventDefault();
    const scroller = viewerEl || paneEl.querySelector('.pane-scroll');
    if (scroller) scroller.scrollBy({ top: -Math.max(120, scroller.clientHeight - 48) });
  } else if (ev.key === 'Home' || ev.key === 'g') {
    ev.preventDefault();
    if (viewerEl) viewerEl.scrollTop = 0;
    else jumpRowSelection(paneEl, false);
  } else if (ev.key === 'End' || ev.key === 'G') {
    ev.preventDefault();
    if (viewerEl) viewerEl.scrollTop = viewerEl.scrollHeight;
    else jumpRowSelection(paneEl, true);
  } else if (ev.key === 'Enter') {
    if (!viewerEl && activateSelectedRow(paneEl)) {
      ev.preventDefault();
    }
  } else if ((ev.key === 'ArrowRight' || ev.key === 'l') && activePane === 'list' && state.view === 'explore') {
    const selected = listPane.querySelector('.tree-row.selected');
    const chevron = selected && selected.querySelector('.tree-chevron');
    if (selected && chevron) {
      if (chevron.textContent === '▸') {
        ev.preventDefault();
        selected.click();
      } else if (chevron.textContent === '▾') {
        ev.preventDefault();
        moveRowSelection(listPane, 1);
      }
    }
  } else if ((ev.key === 'ArrowLeft' || ev.key === 'h') && activePane === 'list' && state.view === 'explore') {
    const selected = listPane.querySelector('.tree-row.selected');
    const chevron = selected && selected.querySelector('.tree-chevron');
    if (selected && chevron && chevron.textContent === '▾') {
      ev.preventDefault();
      selected.click();
    }
  } else if (ev.key === 'c' && state.view === 'explore' && !ev.ctrlKey && !ev.metaKey && !ev.altKey) {
    const foldBtn = listPane.querySelector('.pane-header .pill-btn');
    if (foldBtn) {
      ev.preventDefault();
      foldBtn.click();
    }
  } else if (ev.key === '1') {
    ev.preventDefault();
    setActivePane('list');
    switchView('explore');
  } else if (ev.key === '2') {
    ev.preventDefault();
    setActivePane('list');
    switchView('changes');
  } else if (ev.key === '3') {
    ev.preventDefault();
    setActivePane('list');
    switchView('commits');
  } else if (ev.key === '4') {
    ev.preventDefault();
    setActivePane('list');
    switchView('tree');
  } else if (ev.key === 'f' && !ev.ctrlKey && !ev.metaKey && !ev.altKey) {
    const filterEl = listPane.querySelector('.filter-input');
    if (filterEl) {
      ev.preventDefault();
      setActivePane('list');
      showMobileDetail(false);
      filterEl.focus();
      filterEl.select();
    }
  } else if (ev.key === '/') {
    ev.preventDefault();
    palette.open();
  } else if (ev.key === '?') {
    ev.preventDefault();
    openHelp();
  } else if (ev.key === 't' && !ev.ctrlKey && !ev.metaKey && !ev.altKey) {
    ev.preventDefault();
    toggleTheme();
  } else if (ev.key === 'v' && state.detail && state.detail.type === 'file' && state.detail.source !== 'local') {
    ev.preventDefault();
    state.detail.mode = state.detail.mode === 'diff' ? 'file' : 'diff';
    writeHash();
    renderCurrentDetail();
  } else if (ev.key === 'w' && state.detail && state.detail.type === 'file') {
    ev.preventDefault();
    state.wrap = !state.wrap;
    localStorage.setItem('gitx.wrap', state.wrap ? '1' : '0');
    renderCurrentDetail();
  } else if (ev.key === 'Backspace' && (appShell.classList.contains('show-detail') || (state.detail && state.detail.parentCommit))) {
    ev.preventDefault();
    goBackFromDetail();
  }
});

initSplitter(document.getElementById('splitter'));

// Track active scrolling so live refreshes don't interrupt wheel/touch/drag scrolling.
let lastListScrollAt = 0;
listPane.addEventListener('scroll', () => {
  lastListScrollAt = Date.now();
}, { capture: true, passive: true });

// Live SSE refresh (debounced, deferred while scrolling, preserves scroll position)
let refreshTimer = null;
const runLiveRefresh = async () => {
  refreshTimer = null;
  if (Date.now() - lastListScrollAt < 800) {
    refreshTimer = setTimeout(runLiveRefresh, 400);
    return;
  }
  await refreshStatus();
  if (state.view === 'explore' || state.view === 'changes' || state.view === 'tree') {
    const scrollEl = listPane.querySelector('.pane-scroll');
    const prevScroll = scrollEl ? scrollEl.scrollTop : 0;
    await views[state.view].load(listPane, { background: true }).catch(() => {});
    const nextScroll = listPane.querySelector('.pane-scroll');
    if (nextScroll && nextScroll.scrollTop !== prevScroll) {
      nextScroll.scrollTop = prevScroll;
    }
  }
};
subscribeEvents(
  () => {
    liveIndicator.classList.add('pulse');
    setTimeout(() => liveIndicator.classList.remove('pulse'), 350);
    if (refreshTimer) clearTimeout(refreshTimer);
    refreshTimer = setTimeout(runLiveRefresh, 300);
  },
  (connected) => {
    liveIndicator.classList.toggle('connected', connected);
  },
);

// Restore initial route from hash
async function boot() {
  getConfig()
    .then((cfg) => {
      if (cfg && typeof cfg.font_size === 'number') {
        applyFontSize(cfg.font_size, { persist: false });
      }
    })
    .catch(() => {});
  await refreshStatus();
  const hash = location.hash || '#/explore';
  if (hash.startsWith('#/diff?')) {
    const p = new URLSearchParams(hash.slice('#/diff?'.length));
    const source = p.get('source') || 'working';
    const path = p.get('path') || '';
    const oid = p.get('oid') || '';
    const mode = p.get('mode') || 'diff';
    await switchView(source === 'commit' ? 'commits' : 'changes', { keepDetail: Boolean(path) });
    if (path) viewCtx.openFile({ source, path, oid, mode });
    else renderWelcomeDetail();
  } else if (hash.startsWith('#/commits/')) {
    const oid = decodeURIComponent(hash.slice('#/commits/'.length));
    await switchView('commits', { keepDetail: true });
    viewCtx.openCommit({ oid, short_oid: oid.slice(0, 7), subject: '' });
  } else {
    const name = hash.replace(/^#\//, '').split('/')[0];
    await switchView(views[name] ? name : 'explore');
    renderWelcomeDetail();
  }
}

boot();
