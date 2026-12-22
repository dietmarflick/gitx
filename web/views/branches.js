import { getBranches, getCommits, gitFetch, gitPull, switchBranch } from '../api.js';
import { clear, el, emptyState } from '../util.js';

export function createBranchesView(ctx) {
  let lastNotice = null;
  let working = false;
  let selectedRef = null;

  const setNotice = (text, isError = false) => {
    lastNotice = text ? { text, isError } : null;
  };

  async function load(container, { background = false } = {}) {
    if (!background) {
      clear(container);
      container.appendChild(emptyState('Loading branches…'));
    }

    const data = await getBranches();
    clear(container);

    const headerActions = el('div', { class: 'pane-header-actions' });
    const fetchBtn = el('button', {
      class: 'pill-btn',
      type: 'button',
      disabled: !data.can_mutate || working,
      title: data.can_mutate ? 'Fetch updates (git fetch --prune)' : (data.blocked_reason || 'Working tree must be clean'),
      text: '↓ Fetch',
      onClick: async () => {
        if (working || !data.can_mutate) return;
        working = true;
        setNotice('Fetching updates…', false);
        try {
          const res = await gitFetch();
          setNotice(res.message || 'Fetched updates.', false);
          if (ctx.refreshStatus) await ctx.refreshStatus();
        } catch (err) {
          setNotice(err.message || String(err), true);
        } finally {
          working = false;
          await load(container, { background: true });
        }
      },
    });

    const strategy = data.pull_strategy || 'ff-only';
    const pullBtn = el('button', {
      class: 'pill-btn',
      type: 'button',
      disabled: !data.can_mutate || working,
      title: data.can_mutate ? `Pull current branch (${strategy})` : (data.blocked_reason || 'Working tree must be clean'),
      text: `⤓ Pull (${strategy})`,
      onClick: async () => {
        if (working || !data.can_mutate) return;
        working = true;
        setNotice(`Pulling (${strategy})…`, false);
        try {
          const res = await gitPull();
          setNotice(res.message || 'Pull completed.', false);
          if (ctx.refreshStatus) await ctx.refreshStatus();
        } catch (err) {
          setNotice(err.message || String(err), true);
        } finally {
          working = false;
          await load(container, { background: true });
        }
      },
    });

    headerActions.appendChild(fetchBtn);
    headerActions.appendChild(pullBtn);

    const header = el('div', { class: 'pane-header' }, [
      el('span', { class: 'pane-title', text: `Branches (${data.branches.length})` }),
      headerActions,
    ]);
    container.appendChild(header);

    const scroller = el('div', { class: 'pane-scroll' });
    container.appendChild(scroller);

    if (!data.in_repo) {
      scroller.appendChild(emptyState('Not a Git repository', 'Open a repository to view and switch branches.'));
      return;
    }

    if (!data.can_mutate && data.blocked_reason) {
      scroller.appendChild(
        el('div', { class: 'inline-banner warning', text: data.blocked_reason }),
      );
    }

    if (lastNotice) {
      scroller.appendChild(
        el('div', {
          class: `inline-banner${lastNotice.isError ? ' error' : ' info'}`,
          text: lastNotice.text,
        }),
      );
    }

    if (data.branches.length === 0) {
      scroller.appendChild(emptyState('No branches found'));
      return;
    }

    const local = data.branches.filter((b) => !b.is_remote && !b.is_tag);
    const remote = data.branches.filter((b) => b.is_remote);
    const tags = data.branches.filter((b) => b.is_tag);
    const baseCandidates = ['main', 'origin/main', 'master', 'origin/master'];
    const defaultBase = baseCandidates.find((c) => data.branches.some((b) => !b.is_tag && b.name === c)) || null;

    const renderGroup = (title, items, { isTag = false } = {}) => {
      if (items.length === 0) return;
      scroller.appendChild(el('div', { class: 'group-header', text: `${title} (${items.length})` }));
      items.forEach((br) => {
        const meta = [];
        if (br.is_current) meta.push(el('span', { class: 'chip clean', text: 'current' }));
        if (isTag) meta.push(el('span', { class: 'chip', text: 'tag' }));
        if (br.ahead > 0) meta.push(el('span', { class: 'chip staged', text: `↑${br.ahead}` }));
        if (br.behind > 0) meta.push(el('span', { class: 'chip unstaged', text: `↓${br.behind}` }));

        const rowChildren = [
          el('div', { class: 'row-main' }, [
            el('div', { class: 'row-title' }, [
              el('span', { class: `branch-name${br.is_current ? ' is-current' : ''}`, text: br.name }),
              ...meta,
            ]),
            el('div', {
              class: 'row-sub',
              text: [br.short_oid, br.relative_date, br.subject].filter(Boolean).join(' · '),
            }),
          ]),
        ];

        if (!br.is_current && !isTag) {
          const switchBtn = el('button', {
            class: 'pill-btn',
            type: 'button',
            disabled: !data.can_mutate || working,
            title: data.can_mutate ? `Switch to ${br.name}` : (data.blocked_reason || 'Working tree must be clean'),
            text: 'Switch',
            onClick: async (ev) => {
              ev.stopPropagation();
              if (working || !data.can_mutate) return;
              working = true;
              setNotice(`Switching to ${br.name}…`, false);
              try {
                const res = await switchBranch(br.name, br.is_remote);
                setNotice(res.message || `Switched to ${br.name}`, false);
                if (ctx.refreshStatus) await ctx.refreshStatus();
              } catch (err) {
                setNotice(err.message || String(err), true);
              } finally {
                working = false;
                await load(container, { background: true });
              }
            },
          });
          rowChildren.push(switchBtn);
        }

        const key = `${isTag ? 'tag' : 'branch'}:${br.name}`;
        const row = el('div', {
          class: `list-row branch-row${selectedRef === key ? ' selected' : ''}`,
          onClick: () => {
            selectedRef = key;
            scroller.querySelectorAll('.branch-row').forEach((r) => r.classList.remove('selected'));
            row.classList.add('selected');
            if (ctx.openRef) ctx.openRef(br, { baseBranch: defaultBase });
          },
        }, rowChildren);
        scroller.appendChild(row);
      });
    };

    renderGroup('Local Branches', local);
    renderGroup('Remote Branches', remote);
    renderGroup('Tags', tags, { isTag: true });
  }

  return { load };
}

export async function renderRefCommitsDetail(container, refEntry, ctx, { baseBranch = null, showAll = false } = {}) {
  clear(container);
  const kindLabel = refEntry.is_tag ? 'Tag' : refEntry.is_remote ? 'Remote branch' : 'Branch';
  const defaultNames = new Set(['main', 'origin/main', 'master', 'origin/master']);
  const canFilterByBase = Boolean(
    baseBranch && !refEntry.is_tag && refEntry.name !== baseBranch && !defaultNames.has(refEntry.name),
  );
  const useBase = canFilterByBase && !showAll ? baseBranch : '';

  const headerActions = el('div', { class: 'pane-header-actions' });
  if (canFilterByBase) {
    headerActions.appendChild(
      el('div', { class: 'segmented' }, [
        el('button', {
          type: 'button',
          class: !showAll ? 'active' : '',
          title: `Commits ahead of ${baseBranch}`,
          text: `vs ${baseBranch}`,
          onClick: () => renderRefCommitsDetail(container, refEntry, ctx, { baseBranch, showAll: false }),
        }),
        el('button', {
          type: 'button',
          class: showAll ? 'active' : '',
          title: 'Show full history reachable from this branch',
          text: 'All',
          onClick: () => renderRefCommitsDetail(container, refEntry, ctx, { baseBranch, showAll: true }),
        }),
      ]),
    );
  }
  headerActions.appendChild(el('span', { class: 'chip', text: kindLabel }));

  container.appendChild(
    el('div', { class: 'pane-header' }, [
      el('span', { class: 'pane-title mono', text: refEntry.name }),
      el('span', { class: 'pane-spacer' }),
      headerActions,
    ]),
  );

  const scroller = el('div', { class: 'pane-scroll' });
  scroller.appendChild(emptyState('Loading commits…', refEntry.name));
  container.appendChild(scroller);

  try {
    const data = await getCommits({ limit: 50, ref: refEntry.name, base: useBase });
    clear(scroller);
    const commits = data.commits || [];
    if (commits.length === 0) {
      const msg = useBase
        ? `No commits ahead of ${useBase}.`
        : refEntry.name;
      scroller.appendChild(emptyState('No commits found', msg));
      return;
    }

    const sectionTitle = useBase ? `Commits ahead of ${useBase}` : 'Commits';
    scroller.appendChild(el('div', { class: 'section-header' }, [
      el('span', { text: sectionTitle }),
      el('span', { text: String(commits.length) }),
    ]));

    commits.forEach((c) => {
      const row = el('div', {
        class: 'list-row commit-row',
        onClick: () => ctx.openCommit(c),
      }, [
        el('div', { class: 'commit-subject', text: c.subject || '(no subject)' }),
        el('div', { class: 'commit-meta' }, [
          el('span', { class: 'oid', text: c.short_oid }),
          el('span', { text: [c.author, c.relative_date].filter(Boolean).join(' · ') }),
        ]),
      ]);
      scroller.appendChild(row);
    });
  } catch (err) {
    clear(scroller);
    scroller.appendChild(emptyState('Failed to load commits', err.message || String(err)));
  }
}
