export function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [key, val] of Object.entries(attrs)) {
    if (val === null || val === undefined || val === false) continue;
    if (key === 'class') {
      node.className = val;
    } else if (key === 'text') {
      node.textContent = String(val);
    } else if (key === 'dataset') {
      for (const [dk, dv] of Object.entries(val)) {
        node.dataset[dk] = String(dv);
      }
    } else if (key.startsWith('on') && typeof val === 'function') {
      node.addEventListener(key.slice(2).toLowerCase(), val);
    } else if (val === true) {
      node.setAttribute(key, '');
    } else {
      node.setAttribute(key, String(val));
    }
  }
  for (const child of Array.isArray(children) ? children : [children]) {
    if (child === null || child === undefined || child === false) continue;
    node.appendChild(typeof child === 'string' ? document.createTextNode(child) : child);
  }
  return node;
}

export function clear(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
}

export function emptyState(title, subtitle) {
  return el('div', { class: 'empty-state' }, [
    el('strong', { text: title }),
    subtitle ? el('span', { text: subtitle }) : null,
  ]);
}

const LANE_COLORS = [
  '#58a6ff',
  '#3fb950',
  '#d29922',
  '#bc8cff',
  '#39c5cf',
  '#f85149',
];

export function laneColor(lane) {
  return LANE_COLORS[lane % LANE_COLORS.length];
}

export function statusCode(kind) {
  if (!kind) return '';
  if (typeof kind === 'object' && 'Unknown' in kind) return kind.Unknown;
  const map = {
    Added: 'A',
    Modified: 'M',
    Deleted: 'D',
    Renamed: 'R',
    Copied: 'C',
    TypeChanged: 'T',
    Untracked: '?',
    Conflicted: 'U',
  };
  return map[kind] || '';
}

export function statusKey(kind) {
  if (!kind) return 'Clean';
  if (typeof kind === 'object') return 'Modified';
  return kind;
}

export function exploreBadge(status) {
  return {
    Clean: '',
    Untracked: '?',
    Added: 'A',
    Modified: 'M',
    Deleted: 'D',
    Conflicted: 'U',
  }[status] || '';
}

export function branchDisplay(status) {
  if (!status || !status.in_repo) return 'no git repo';
  if (status.detached_head) return `HEAD@${status.detached_head}`;
  let text = status.branch || 'HEAD';
  if (status.ahead > 0) text += ` ↑${status.ahead}`;
  if (status.behind > 0) text += ` ↓${status.behind}`;
  return text;
}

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
