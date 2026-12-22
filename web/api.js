async function fetchJson(url) {
  const res = await fetch(url, { credentials: 'same-origin' });
  if (res.status === 401) {
    throw new Error('Session unauthorized. Reopen the full URL printed by gitx.');
  }
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(text || `Request failed (${res.status})`);
  }
  return res.json();
}

export function getStatus() {
  return fetchJson('/api/status');
}

export function getChanges() {
  return fetchJson('/api/changes');
}

export function getExplore() {
  return fetchJson('/api/explore');
}

export function getCommits({ skip = 0, limit = 50, file = '' } = {}) {
  const params = new URLSearchParams({ skip: String(skip), limit: String(limit) });
  if (file) params.set('file', file);
  return fetchJson(`/api/commits?${params}`);
}

export function getCommitFiles(oid) {
  return fetchJson(`/api/commits/${encodeURIComponent(oid)}/files`);
}

export function getTree(limit = 150) {
  return fetchJson(`/api/tree?limit=${encodeURIComponent(String(limit))}`);
}

export function getDiff({ source, path, oid = '' }) {
  const params = new URLSearchParams({ source, path });
  if (oid) params.set('oid', oid);
  return fetchJson(`/api/diff?${params}`);
}

export function getFile({ source, path, oid = '' }) {
  const params = new URLSearchParams({ source, path });
  if (oid) params.set('oid', oid);
  return fetchJson(`/api/file?${params}`);
}

export function rawUrl({ source, path, oid = '' }) {
  const params = new URLSearchParams({ source, path });
  if (oid) params.set('oid', oid);
  return `/api/raw?${params}`;
}

export async function getRawText({ source, path, oid = '' }) {
  const res = await fetch(rawUrl({ source, path, oid }), { credentials: 'same-origin' });
  if (res.status === 401) {
    throw new Error('Session unauthorized. Reopen the full URL printed by gitx.');
  }
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(text || `Request failed (${res.status})`);
  }
  return res.text();
}

export function getConfig() {
  return fetchJson('/api/config');
}

export async function saveConfig(cfg) {
  const res = await fetch('/api/config', {
    method: 'POST',
    credentials: 'same-origin',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(cfg),
  });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(text || `Failed to save config (${res.status})`);
  }
  return res.json();
}

export function subscribeEvents(onChange, onStatus) {
  const es = new EventSource('/api/events', { withCredentials: true });
  es.addEventListener('open', () => onStatus(true));
  es.addEventListener('error', () => onStatus(false));
  es.addEventListener('repo_changed', () => onChange());
  return es;
}
