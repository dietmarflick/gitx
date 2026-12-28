import { getConfig, getRepos, getStatus, saveConfig, subscribeEvents, switchRepo as apiSwitchRepo } from './api.js';
import { initPalette } from './palette.js';
import { initSplitter } from './splitter.js';
import { branchDisplay, clear, el, emptyState } from './util.js';
import { createBranchesView, renderRefCommitsDetail } from './views/branches.js';
import { createChangesView } from './views/changes.js';
import { createCommitsView, renderCommitDetail } from './views/commits.js';
import { availableModesForFile, isMarkdownPath, renderFileViewer } from './views/diff.js';
import { createExploreView } from './views/explore.js';
import { createGraphView } from './views/graph.js';
import { createPrsView, renderPrDetail } from './views/prs.js';

const appShell = document.getElementById('app');
const listPane = document.getElementById('list-pane');
const detailPane = document.getElementById('detail-pane');
const mobileBackBtn = document.getElementById('btn-mobile-back');
const settingsBackdrop = document.getElementById('settings-backdrop');
const helpBackdrop = document.getElementById('help-backdrop');
const liveIndicator = document.getElementById('live-indicator');

const state = {
  view: 'explore',
  inRepo: true,
  rootIsRepo: true,
  rootName: '',
  activeRepo: null,
  childRepos: [],
  childRepoStatuses: {},
  detail: null, // { type: 'file' | 'commit', ... }
  wrap: localStorage.getItem('gitx.wrap') === '1',
  theme: localStorage.getItem('gitx.theme') || '',
  railCollapsed: localStorage.getItem('gitx.railCollapsed') !== '0',
};

const repoRootCrumb = document.getElementById('repo-root-crumb');
const repoCrumbSep = document.getElementById('repo-crumb-sep');
const repoNameEl = document.getElementById('repo-name');
const repoSwitcherWrap = document.getElementById('repo-switcher-wrap');
const repoNameBtn = document.getElementById('repo-name-btn');
const repoNameBtnLabel = document.getElementById('repo-name-btn-label');
const repoMenu = document.getElementById('repo-menu');

if (state.theme) {
  document.documentElement.dataset.theme = state.theme;
}

const railToggleBtn = document.getElementById('btn-rail-toggle');
const applyRailCollapsed = (collapsed) => {
  state.railCollapsed = Boolean(collapsed);
  appShell.classList.toggle('rail-collapsed', state.railCollapsed);
  if (railToggleBtn) {
    const label = state.railCollapsed ? 'Expand sidebar' : 'Collapse sidebar';
    railToggleBtn.title = label;
    railToggleBtn.setAttribute('aria-label', label);
    railToggleBtn.setAttribute('aria-pressed', String(state.railCollapsed));
  }
};
applyRailCollapsed(state.railCollapsed);
if (railToggleBtn) {
  railToggleBtn.addEventListener('click', () => {
    const next = !state.railCollapsed;
    localStorage.setItem('gitx.railCollapsed', next ? '1' : '0');
    applyRailCollapsed(next);
  });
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

const buildHash = () => {
  if (state.detail && state.detail.type === 'file') {
    const p = new URLSearchParams({
      source: state.detail.source,
      path: state.detail.path,
      mode: state.detail.mode || 'diff',
      view: state.view,
    });
    if (state.detail.oid) p.set('oid', state.detail.oid);
    return `#/diff?${p}`;
  }
  if (state.detail && state.detail.type === 'commit') {
    return `#/commits/${encodeURIComponent(state.detail.commit.oid)}`;
  }
  return `#/${state.view}`;
};

const writeHash = ({ replace = false } = {}) => {
  const next = buildHash();
  if (location.hash === next) return;
  if (replace) history.replaceState(null, '', next);
  else history.pushState(null, '', next);
};

const viewCtx = {
  openFile(params, { replace = false, skipHistory = false } = {}) {
    state.detail = { type: 'file', ...params };
    showMobileDetail(true);
    if (!skipHistory) writeHash({ replace });
    renderCurrentDetail();
  },
  openCommit(commit, { replace = false, skipHistory = false } = {}) {
    state.detail = { type: 'commit', commit };
    showMobileDetail(true);
    if (!skipHistory) writeHash({ replace });
    renderCurrentDetail();
  },
  openPr(pr, { replace = false, skipHistory = false } = {}) {
    state.detail = { type: 'pr', pr };
    showMobileDetail(true);
    if (!skipHistory) writeHash({ replace });
    renderCurrentDetail();
  },
  openRef(refEntry, { baseBranch = null, replace = false, skipHistory = false } = {}) {
    state.detail = { type: 'ref', refEntry, baseBranch };
    showMobileDetail(true);
    if (!skipHistory) writeHash({ replace });
    renderCurrentDetail();
  },
  refreshStatus,
  getChildRepos: () => new Set(state.childRepos),
  getChildRepoStatuses: () => state.childRepoStatuses,
  switchRepo: (name) => handleSwitchRepo(name),
};

const views = {
  explore: createExploreView(viewCtx),
  changes: createChangesView(viewCtx),
  commits: createCommitsView(viewCtx),
  tree: createGraphView(viewCtx),
  branches: createBranchesView(viewCtx),
  prs: createPrsView(viewCtx),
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
  if (state.detail.type === 'pr') {
    renderPrDetail(detailPane, state.detail.pr);
    return;
  }
  if (state.detail.type === 'ref') {
    await renderRefCommitsDetail(detailPane, state.detail.refEntry, viewCtx, {
      baseBranch: state.detail.baseBranch || null,
    });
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

async function switchView(viewName, { keepDetail = false, replace = false, skipHistory = false } = {}) {
  if (!views[viewName]) return;
  state.view = viewName;
  updateNavActive();
  if (!keepDetail) {
    showMobileDetail(false);
    state.detail = null;
    renderWelcomeDetail();
  }
  if (!skipHistory) writeHash({ replace });
  try {
    await views[viewName].load(listPane);
  } catch (err) {
    clear(listPane);
    listPane.appendChild(emptyState('Error', err.message || String(err)));
  }
}

const hasRepoSwitcher = () =>
  !state.rootIsRepo && (state.childRepos.length > 0 || Boolean(state.activeRepo));

const isRepoMenuOpen = () => Boolean(repoMenu && !repoMenu.hidden);

const closeRepoMenu = () => {
  if (!repoMenu || !repoNameBtn) return;
  repoMenu.hidden = true;
  repoNameBtn.setAttribute('aria-expanded', 'false');
};

const openRepoMenu = () => {
  if (!repoMenu || !repoNameBtn || !hasRepoSwitcher()) return;
  repoMenu.hidden = false;
  repoNameBtn.setAttribute('aria-expanded', 'true');
  const activeItem = repoMenu.querySelector('.repo-menu-item.active') || repoMenu.querySelector('.repo-menu-item');
  if (activeItem) activeItem.focus();
};

const toggleRepoMenu = () => {
  if (isRepoMenuOpen()) closeRepoMenu();
  else openRepoMenu();
};

const updateHeaderBreadcrumb = (statusRepoName) => {
  const showSwitcher = hasRepoSwitcher();
  if (showSwitcher && state.activeRepo) {
    const rootLabel = state.rootName || 'root';
    repoRootCrumb.textContent = rootLabel;
    repoRootCrumb.hidden = false;
    repoCrumbSep.hidden = false;
    repoNameEl.hidden = true;
    repoSwitcherWrap.hidden = false;
    repoNameBtnLabel.textContent = state.activeRepo;
    document.title = `gitx — ${rootLabel} / ${state.activeRepo}`;
  } else if (showSwitcher) {
    const rootLabel = state.rootName || statusRepoName || 'gitx';
    repoRootCrumb.hidden = true;
    repoCrumbSep.hidden = true;
    repoNameEl.hidden = true;
    repoSwitcherWrap.hidden = false;
    repoNameBtnLabel.textContent = rootLabel;
    document.title = `gitx — ${rootLabel}`;
  } else {
    closeRepoMenu();
    repoRootCrumb.hidden = true;
    repoCrumbSep.hidden = true;
    repoSwitcherWrap.hidden = true;
    repoNameEl.hidden = false;
    const label = statusRepoName || state.rootName || 'gitx';
    repoNameEl.textContent = label;
    document.title = `gitx — ${label}`;
  }
};

const createMenuOption = (label, value, isActive) => {
  const children = [
    el('span', { class: 'repo-menu-label', text: label }),
    isActive ? el('span', { class: 'repo-menu-check', text: '✓', 'aria-hidden': 'true' }) : null,
  ].filter(Boolean);
  return el('button', {
    type: 'button',
    class: `repo-menu-item${isActive ? ' active' : ''}`,
    role: 'option',
    'aria-selected': String(isActive),
    onClick: () => handleSwitchRepo(value),
  }, children);
};

const renderRepoSwitcher = () => {
  if (!repoMenu) return;
  const show = hasRepoSwitcher();
  if (!show) {
    closeRepoMenu();
    clear(repoMenu);
    return;
  }
  clear(repoMenu);
  repoMenu.appendChild(
    createMenuOption(`Root: ${state.rootName || 'folder'}`, null, !state.activeRepo),
  );
  for (const name of state.childRepos) {
    repoMenu.appendChild(
      createMenuOption(name, name, state.activeRepo === name),
    );
  }
};

async function refreshRepos() {
  try {
    const data = await getRepos();
    state.rootIsRepo = Boolean(data.root_is_repo);
    state.rootName = data.root_name || '';
    state.activeRepo = data.active_repo || null;
    state.childRepos = Array.isArray(data.repos) ? data.repos : [];
    state.childRepoStatuses = data.repo_statuses && typeof data.repo_statuses === 'object'
      ? data.repo_statuses
      : {};
    renderRepoSwitcher();
    updateHeaderBreadcrumb(repoNameEl.textContent);
  } catch {
    // Ignore transient repo-list refresh errors
  }
}

async function handleSwitchRepo(name) {
  closeRepoMenu();
  const target = name ? String(name) : null;
  try {
    await apiSwitchRepo(target);
  } catch (err) {
    clear(detailPane);
    detailPane.appendChild(emptyState('Switch failed', err.message || String(err)));
    return;
  }
  state.detail = null;
  showMobileDetail(false);
  if (views.explore && typeof views.explore.reset === 'function') {
    views.explore.reset();
  }
  await refreshRepos();
  await refreshStatus();
  await switchView('explore', { keepDetail: false, replace: true });
}

if (repoRootCrumb) {
  repoRootCrumb.addEventListener('click', () => handleSwitchRepo(null));
}
if (repoNameBtn) {
  repoNameBtn.addEventListener('click', () => toggleRepoMenu());
}
if (repoMenu) {
  repoMenu.addEventListener('keydown', (ev) => {
    const items = Array.from(repoMenu.querySelectorAll('.repo-menu-item'));
    if (items.length === 0) return;
    const idx = items.indexOf(document.activeElement);
    if (ev.key === 'ArrowDown') {
      ev.preventDefault();
      items[(idx + 1) % items.length].focus();
    } else if (ev.key === 'ArrowUp') {
      ev.preventDefault();
      items[(idx - 1 + items.length) % items.length].focus();
    } else if (ev.key === 'Home') {
      ev.preventDefault();
      items[0].focus();
    } else if (ev.key === 'End') {
      ev.preventDefault();
      items[items.length - 1].focus();
    }
  });
}
document.addEventListener('pointerdown', (ev) => {
  if (isRepoMenuOpen() && repoSwitcherWrap && !repoSwitcherWrap.contains(ev.target)) {
    closeRepoMenu();
  }
});

async function refreshStatus() {
  try {
    const status = await getStatus();
    updateHeaderBreadcrumb(status.repo_name || 'gitx');
    document.getElementById('branch-pill').textContent = branchDisplay(status);

    state.inRepo = Boolean(status.in_repo);
    document.querySelectorAll('[data-view="changes"], [data-view="commits"], [data-view="tree"], [data-view="branches"], [data-view="prs"]').forEach((btn) => {
      btn.hidden = !state.inRepo;
    });
    if (!state.inRepo && state.view !== 'explore') {
      switchView('explore', { keepDetail: true, replace: true });
    }
    const brandIcon = document.querySelector('.brand-icon');
    if (brandIcon) {
      brandIcon.classList.remove('status-conflicted', 'status-unstaged', 'status-staged', 'status-untracked');
      if (status.in_repo) {
        if (status.conflicted_count > 0) brandIcon.classList.add('status-conflicted');
        else if (status.unstaged_count > 0) brandIcon.classList.add('status-unstaged');
        else if (status.staged_count > 0) brandIcon.classList.add('status-staged');
        else if (status.untracked_count > 0) brandIcon.classList.add('status-untracked');
      }
    }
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
    const changesNavBtn = document.querySelector('.rail .nav-item[data-view="changes"]');
    if (changesNavBtn) changesNavBtn.classList.toggle('has-changes', total > 0);
  } catch {
    // Ignore transient status refresh errors
  }
}

const FONT_STACKS = {
  'system-mono': 'ui-monospace, "Cascadia Mono", "SFMono-Regular", Menlo, Consolas, monospace',
  cascadia: '"Cascadia Mono", "Cascadia Code", ui-monospace, Menlo, Consolas, monospace',
  jetbrains: '"JetBrains Mono", ui-monospace, Menlo, Consolas, monospace',
  'fira-code': '"Fira Code", ui-monospace, Menlo, Consolas, monospace',
  consolas: 'Consolas, ui-monospace, Menlo, monospace',
  'system-sans': 'system-ui, -apple-system, "Segoe UI", Roboto, Ubuntu, sans-serif',
};

const themeSelect = document.getElementById('theme-select');
const fontFamilySelect = document.getElementById('font-family-select');
const pullStrategySelect = document.getElementById('pull-strategy-select');
const fontSizeRange = document.getElementById('font-size-range');
const fontSizeValue = document.getElementById('font-size-value');
const listSpacingRange = document.getElementById('list-spacing-range');
const listSpacingValue = document.getElementById('list-spacing-value');
let currentFontSize = 14;
let currentListSpacing = 5;
let currentFontFamily = 'system-mono';
let currentTheme = state.theme === 'light' ? 'light' : 'dark';
let currentPullStrategy = 'ff-only';
let saveConfigTimer = null;

const persistConfig = () => {
  if (saveConfigTimer) clearTimeout(saveConfigTimer);
  saveConfigTimer = setTimeout(() => {
    saveConfig({
      font_size: currentFontSize,
      list_spacing: currentListSpacing,
      font_family: currentFontFamily,
      theme: currentTheme,
      pull_strategy: currentPullStrategy,
    }).catch(() => {});
  }, 150);
};

const applyFontFamily = (family, { persist = false } = {}) => {
  const key = Object.prototype.hasOwnProperty.call(FONT_STACKS, family) ? family : 'system-mono';
  currentFontFamily = key;
  document.documentElement.style.setProperty('--font-mono', FONT_STACKS[key]);
  if (fontFamilySelect) fontFamilySelect.value = key;
  if (persist) persistConfig();
};

const applyTheme = (theme, { persist = false } = {}) => {
  const next = theme === 'light' ? 'light' : 'dark';
  currentTheme = next;
  state.theme = next;
  document.documentElement.dataset.theme = next;
  localStorage.setItem('gitx.theme', next);
  if (themeSelect) themeSelect.value = next;
  if (persist) persistConfig();
  if (state.detail && state.detail.type === 'file' && state.detail.mode === 'render' && isMarkdownPath(state.detail.path)) {
    renderCurrentDetail();
  }
};

const toggleTheme = () => {
  const next = currentTheme === 'light' ? 'dark' : 'light';
  applyTheme(next, { persist: true });
};

const applyPullStrategy = (strategy, { persist = false } = {}) => {
  const allowed = ['ff-only', 'merge', 'rebase'];
  currentPullStrategy = allowed.includes(strategy) ? strategy : 'ff-only';
  if (pullStrategySelect) pullStrategySelect.value = currentPullStrategy;
  if (persist) persistConfig();
};

const openSettings = () => { settingsBackdrop.hidden = false; };
const closeSettings = () => { settingsBackdrop.hidden = true; };
const openHelp = () => { helpBackdrop.hidden = false; };
const closeHelp = () => { helpBackdrop.hidden = true; };

const applyFontSize = (size, { persist = false } = {}) => {
  const clamped = Math.min(28, Math.max(10, Math.round(Number(size) || 14)));
  currentFontSize = clamped;
  document.documentElement.style.setProperty('--font-size', `${clamped}px`);
  document.documentElement.style.setProperty('--code-font-size', `${clamped}px`);
  fontSizeRange.value = String(clamped);
  fontSizeValue.textContent = `${clamped}px`;
  if (persist) persistConfig();
};

const applyListSpacing = (spacing, { persist = false } = {}) => {
  const num = Number(spacing);
  const clamped = Math.min(16, Math.max(0, Number.isFinite(num) ? Math.round(num) : 5));
  currentListSpacing = clamped;
  document.documentElement.style.setProperty('--list-spacing', `${clamped}px`);
  if (listSpacingRange) listSpacingRange.value = String(clamped);
  if (listSpacingValue) listSpacingValue.textContent = `${clamped}px`;
  if (persist) persistConfig();
};

document.getElementById('btn-settings').addEventListener('click', openSettings);
document.getElementById('settings-close').addEventListener('click', closeSettings);
settingsBackdrop.addEventListener('click', (ev) => {
  if (ev.target === settingsBackdrop) closeSettings();
});
themeSelect.addEventListener('change', (ev) => applyTheme(ev.target.value, { persist: true }));
fontFamilySelect.addEventListener('change', (ev) => applyFontFamily(ev.target.value, { persist: true }));
pullStrategySelect.addEventListener('change', (ev) => applyPullStrategy(ev.target.value, { persist: true }));
document.getElementById('btn-font-dec').addEventListener('click', () => applyFontSize(currentFontSize - 1, { persist: true }));
document.getElementById('btn-font-inc').addEventListener('click', () => applyFontSize(currentFontSize + 1, { persist: true }));
document.getElementById('btn-font-reset').addEventListener('click', () => applyFontSize(14, { persist: true }));
fontSizeRange.addEventListener('input', (ev) => applyFontSize(ev.target.value, { persist: true }));
document.getElementById('btn-spacing-dec').addEventListener('click', () => applyListSpacing(currentListSpacing - 1, { persist: true }));
document.getElementById('btn-spacing-inc').addEventListener('click', () => applyListSpacing(currentListSpacing + 1, { persist: true }));
document.getElementById('btn-spacing-reset').addEventListener('click', () => applyListSpacing(5, { persist: true }));
listSpacingRange.addEventListener('input', (ev) => applyListSpacing(ev.target.value, { persist: true }));

const palette = initPalette([
  { name: '/explore', description: 'Browse repository files as a tree', action: () => switchView('explore') },
  { name: '/changes', description: 'View staged, unstaged, and untracked changes', isAvailable: () => state.inRepo, action: () => switchView('changes') },
  { name: '/commits', description: 'Browse commit history', isAvailable: () => state.inRepo, action: () => switchView('commits') },
  { name: '/tree', description: 'Visual Git commit graph', isAvailable: () => state.inRepo, action: () => switchView('tree') },
  { name: '/branches', description: 'Browse and switch branches, fetch & pull (when clean)', isAvailable: () => state.inRepo, action: () => switchView('branches') },
  { name: '/prs', description: 'Browse open pull requests via gh/az (read-only)', isAvailable: () => state.inRepo, action: () => switchView('prs') },
  { name: '/root', description: 'Switch back to root folder', isAvailable: () => !state.rootIsRepo && Boolean(state.activeRepo), action: () => handleSwitchRepo(null) },
  { name: '/settings', description: 'Theme, font size, and pull strategy (~/.gitx.conf)', action: openSettings },
  { name: '/theme', description: 'Toggle dark / light theme', action: toggleTheme },
  { name: '/help', description: 'Show keyboard and touch shortcuts', action: openHelp },
]);

document.querySelectorAll('[data-view]').forEach((btn) => {
  btn.addEventListener('click', () => switchView(btn.dataset.view));
});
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
    if (isRepoMenuOpen()) {
      closeRepoMenu();
      repoNameBtn.focus();
      return;
    }
    if (palette.isOpen()) { palette.close(); return; }
    if (!settingsBackdrop.hidden) { closeSettings(); return; }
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

  if (palette.isOpen() || !helpBackdrop.hidden || !settingsBackdrop.hidden) return;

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
    const chevron = selected && selected.querySelector('.tree-chevron.is-dir');
    if (selected && chevron) {
      if (!chevron.classList.contains('open')) {
        ev.preventDefault();
        selected.click();
      } else {
        ev.preventDefault();
        moveRowSelection(listPane, 1);
      }
    }
  } else if ((ev.key === 'ArrowLeft' || ev.key === 'h') && activePane === 'list' && state.view === 'explore') {
    const selected = listPane.querySelector('.tree-row.selected');
    const chevron = selected && selected.querySelector('.tree-chevron.is-dir');
    if (selected && chevron && chevron.classList.contains('open')) {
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
  } else if (ev.key === '2' && state.inRepo) {
    ev.preventDefault();
    setActivePane('list');
    switchView('changes');
  } else if (ev.key === '3' && state.inRepo) {
    ev.preventDefault();
    setActivePane('list');
    switchView('commits');
  } else if (ev.key === '4' && state.inRepo) {
    ev.preventDefault();
    setActivePane('list');
    switchView('tree');
  } else if (ev.key === '5' && state.inRepo) {
    ev.preventDefault();
    setActivePane('list');
    switchView('branches');
  } else if (ev.key === '6' && state.inRepo) {
    ev.preventDefault();
    setActivePane('list');
    switchView('prs');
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
  } else if (ev.key === 'v' && state.detail && state.detail.type === 'file') {
    const modes = availableModesForFile(state.detail.source, state.detail.path);
    if (modes.length > 1) {
      ev.preventDefault();
      const idx = modes.indexOf(state.detail.mode);
      state.detail.mode = modes[(idx + 1) % modes.length];
      writeHash();
      renderCurrentDetail();
    }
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
  if (state.view === 'explore' || state.view === 'changes' || state.view === 'tree' || state.view === 'branches') {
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

async function applyHashRoute(hash, { isInitial = false } = {}) {
  const effective = hash || '#/explore';
  const navOpts = isInitial ? { replace: true } : { skipHistory: true };

  if (effective.startsWith('#/diff?')) {
    const p = new URLSearchParams(effective.slice('#/diff?'.length));
    const source = p.get('source') || 'working';
    const path = p.get('path') || '';
    const oid = p.get('oid') || '';
    const mode = p.get('mode') || 'diff';
    const requestedView = p.get('view');
    const targetView = views[requestedView]
      ? requestedView
      : (source === 'commit' ? 'commits' : source === 'local' ? 'explore' : 'changes');
    const shouldLoadList = isInitial || state.view !== targetView || !listPane.children.length;
    if (shouldLoadList) {
      await switchView(targetView, { keepDetail: Boolean(path), ...navOpts });
    } else {
      state.view = targetView;
      updateNavActive();
    }
    if (path) viewCtx.openFile({ source, path, oid, mode }, navOpts);
    else {
      state.detail = null;
      showMobileDetail(false);
      renderWelcomeDetail();
    }
  } else if (effective.startsWith('#/commits/')) {
    const oid = decodeURIComponent(effective.slice('#/commits/'.length));
    const shouldLoadList = isInitial || state.view !== 'commits' || !listPane.children.length;
    if (shouldLoadList) {
      await switchView('commits', { keepDetail: true, ...navOpts });
    }
    viewCtx.openCommit({ oid, short_oid: oid.slice(0, 7), subject: '' }, navOpts);
  } else {
    const name = effective.replace(/^#\//, '').split('/')[0];
    const targetView = views[name] ? name : 'explore';
    await switchView(targetView, { keepDetail: false, ...navOpts });
  }
}

window.addEventListener('popstate', () => {
  applyHashRoute(location.hash, { isInitial: false });
});

// Restore initial route from hash
async function boot() {
  getConfig()
    .then((cfg) => {
      if (!cfg) return;
      if (typeof cfg.font_size === 'number') {
        applyFontSize(cfg.font_size, { persist: false });
      }
      if (typeof cfg.list_spacing === 'number') {
        applyListSpacing(cfg.list_spacing, { persist: false });
      }
      if (cfg.font_family) {
        applyFontFamily(cfg.font_family, { persist: false });
      }
      if (cfg.theme) {
        applyTheme(cfg.theme, { persist: false });
      }
      if (cfg.pull_strategy) {
        applyPullStrategy(cfg.pull_strategy, { persist: false });
      }
    })
    .catch(() => {});
  await refreshRepos();
  await refreshStatus();
  await applyHashRoute(location.hash, { isInitial: true });
}

boot();
