import { getPrs } from '../api.js';
import { renderMarkdownToElement } from '../markdown.js';
import { clear, el, emptyState } from '../util.js';

function isSafeHttpUrl(url) {
  return typeof url === 'string' && (url.startsWith('https://') || url.startsWith('http://'));
}

function formatPrDate(iso) {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return String(iso);
  const diffSec = Math.floor((Date.now() - date.getTime()) / 1000);
  if (diffSec < 60 && diffSec >= 0) return 'just now';
  if (diffSec < 3600 && diffSec >= 0) return `${Math.floor(diffSec / 60)}m ago`;
  if (diffSec < 86400 && diffSec >= 0) return `${Math.floor(diffSec / 3600)}h ago`;
  if (diffSec < 86400 * 30 && diffSec >= 0) return `${Math.floor(diffSec / 86400)}d ago`;
  return date.toISOString().slice(0, 10);
}

function prBadgeInfo(pr, isClosed) {
  if (isClosed) {
    const st = (pr.state || 'closed').toLowerCase();
    if (st === 'merged' || st === 'completed') {
      return { text: st, cls: 'pr-badge pr-badge--merged' };
    }
    if (st === 'abandoned') {
      return { text: st, cls: 'pr-badge pr-badge--closed' };
    }
    return { text: st, cls: 'pr-badge pr-badge--closed' };
  }
  if (pr.is_draft) {
    return { text: 'draft', cls: 'pr-badge pr-badge--draft' };
  }
  return { text: 'open', cls: 'pr-badge pr-badge--open' };
}

export function createPrsView(ctx) {
  let selectedNumber = null;

  async function load(container) {
    clear(container);
    const header = el('div', { class: 'pane-header' }, [
      el('span', { class: 'pane-title', text: 'Pull Requests' }),
      el('button', {
        class: 'pill-btn',
        type: 'button',
        title: 'Reload open pull requests',
        text: '↻ Refresh',
        onClick: () => load(container),
      }),
    ]);
    container.appendChild(header);

    const scroller = el('div', { class: 'pane-scroll' });
    scroller.appendChild(emptyState('Loading open pull requests…'));
    container.appendChild(scroller);

    const data = await getPrs();
    clear(scroller);

    const openPrs = data.prs || [];
    const closedPrs = data.closed_prs || [];
    const totalCount = openPrs.length + closedPrs.length;

    const titleEl = header.querySelector('.pane-title');
    if (titleEl) {
      const provLabel = data.provider === 'github'
        ? 'GitHub'
        : data.provider === 'azure-devops'
          ? 'Azure DevOps'
          : '';
      const suffix = provLabel ? ` — ${provLabel}` : '';
      titleEl.textContent = `Pull Requests${suffix} (${openPrs.length} open)`;
    }

    if (data.error_kind || data.message) {
      const box = el('div', { class: 'inline-banner error' }, [
        el('div', { text: data.message || 'Failed to load pull requests.' }),
      ]);
      scroller.appendChild(box);
      scroller.appendChild(
        emptyState(
          'Pull requests unavailable',
          'Fix the CLI setup or sign in, then click Refresh above.',
        ),
      );
      return;
    }

    if (totalCount === 0) {
      scroller.appendChild(emptyState('No pull requests', 'Click Refresh to check again.'));
      return;
    }

    const renderGroup = (title, items, isClosed) => {
      if (items.length === 0) return;
      scroller.appendChild(el('div', { class: 'section-header' }, [
        el('span', { text: title }),
        el('span', { text: String(items.length) }),
      ]));
      items.forEach((pr) => {
        const isSelected = pr.number === selectedNumber;
        const badge = prBadgeInfo(pr, isClosed);
        const relDate = formatPrDate(pr.updated_at);
        const row = el('div', {
          class: `list-row pr-row${isSelected ? ' selected' : ''}${isClosed ? ' pr-row--closed' : ''}`,
          onClick: () => {
            selectedNumber = pr.number;
            scroller.querySelectorAll('.pr-row').forEach((r) => r.classList.remove('selected'));
            row.classList.add('selected');
            ctx.openPr(pr);
          },
        }, [
          el('div', { class: 'pr-row__top' }, [
            el('span', { class: 'pr-row__title', text: pr.title || '(no title)' }),
            el('span', { class: badge.cls, text: badge.text }),
          ]),
          el('div', { class: 'pr-row__meta' }, [
            el('span', { class: 'oid', text: `#${pr.number}` }),
            pr.source_branch || pr.target_branch
              ? el('span', { class: 'pr-row__branches', text: `${pr.source_branch} → ${pr.target_branch}` })
              : null,
            pr.author ? el('span', { class: 'pr-row__author', text: pr.author }) : null,
            relDate ? el('span', { class: 'pr-row__date', text: relDate }) : null,
          ]),
        ]);
        scroller.appendChild(row);
      });
    };

    renderGroup('Open', openPrs, false);
    renderGroup('Closed (last 10)', closedPrs, true);
  }

  return { load };
}

export function renderPrDetail(container, pr) {
  clear(container);

  const headerActions = el('div', { class: 'pane-header-actions' });
  if (isSafeHttpUrl(pr.url)) {
    headerActions.appendChild(
      el('a', {
        class: 'pill-btn',
        href: pr.url,
        target: '_blank',
        rel: 'noopener noreferrer',
        text: 'Open on web ↗',
      }),
    );
  }

  container.appendChild(
    el('div', { class: 'pane-header' }, [
      el('span', { class: 'pane-title', text: `PR #${pr.number}` }),
      headerActions,
    ]),
  );

  const body = el('div', { class: 'viewer-body pr-detail-body' });
  body.appendChild(el('h2', { class: 'pr-detail-title', text: pr.title }));

  const meta = el('div', { class: 'pr-detail-meta' });
  const badge = prBadgeInfo(pr, !['open', 'active'].includes((pr.state || 'open').toLowerCase()));
  meta.appendChild(el('span', { class: badge.cls, text: badge.text }));
  if (pr.author) meta.appendChild(el('span', { class: 'chip', text: `Author: ${pr.author}` }));
  if (pr.review_decision) meta.appendChild(el('span', { class: 'chip staged', text: pr.review_decision }));
  if (pr.updated_at) meta.appendChild(el('span', { class: 'muted', text: `Updated: ${formatPrDate(pr.updated_at)}` }));
  body.appendChild(meta);

  body.appendChild(
    el('div', { class: 'pr-branch-flow' }, [
      el('code', { text: pr.source_branch }),
      el('span', { class: 'muted', text: ' → ' }),
      el('code', { text: pr.target_branch }),
    ]),
  );

  if (isSafeHttpUrl(pr.url)) {
    body.appendChild(
      el('div', { class: 'pr-web-link-row' }, [
        el('a', {
          href: pr.url,
          target: '_blank',
          rel: 'noopener noreferrer',
          text: pr.url,
        }),
      ]),
    );
  }

  const descText = (pr.body || '').trim();
  if (!descText) {
    body.appendChild(
      el('p', {
        class: 'pr-description muted',
        text: 'No description provided.',
      }),
    );
  } else {
    const mdHost = el('article', { class: 'md-viewer pr-description' });
    body.appendChild(mdHost);
    renderMarkdownToElement(descText, mdHost, {
      source: 'local',
      path: `PR-${pr.number}.md`,
      oid: '',
      view: 'prs',
    }).catch(() => {
      clear(mdHost);
      mdHost.textContent = descText;
    });
  }

  container.appendChild(body);
}
