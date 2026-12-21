const STORAGE_KEY = 'gitx.listWidth';
const DEFAULT_WIDTH = 360;
const MIN_WIDTH = 220;
const MAX_RATIO = 0.65;

export function initSplitter(splitterEl) {
  const root = document.documentElement;
  const clamp = (w) => {
    const max = Math.max(MIN_WIDTH, Math.floor(window.innerWidth * MAX_RATIO));
    return Math.min(max, Math.max(MIN_WIDTH, Math.round(w)));
  };

  const saved = Number(localStorage.getItem(STORAGE_KEY));
  if (Number.isFinite(saved) && saved >= MIN_WIDTH) {
    root.style.setProperty('--list-width', `${clamp(saved)}px`);
  }

  let startX = 0;
  let startWidth = DEFAULT_WIDTH;

  const setWidth = (w) => {
    const clamped = clamp(w);
    root.style.setProperty('--list-width', `${clamped}px`);
    localStorage.setItem(STORAGE_KEY, String(clamped));
  };

  const onMove = (ev) => {
    setWidth(startWidth + (ev.clientX - startX));
  };

  const onUp = () => {
    splitterEl.classList.remove('dragging');
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', onUp);
  };

  splitterEl.addEventListener('pointerdown', (ev) => {
    startX = ev.clientX;
    startWidth = document.getElementById('list-pane').getBoundingClientRect().width;
    splitterEl.classList.add('dragging');
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  });

  splitterEl.addEventListener('dblclick', () => setWidth(DEFAULT_WIDTH));

  splitterEl.addEventListener('keydown', (ev) => {
    const current = document.getElementById('list-pane').getBoundingClientRect().width;
    if (ev.key === 'ArrowLeft') {
      ev.preventDefault();
      setWidth(current - 20);
    } else if (ev.key === 'ArrowRight') {
      ev.preventDefault();
      setWidth(current + 20);
    } else if (ev.key === 'Home') {
      ev.preventDefault();
      setWidth(DEFAULT_WIDTH);
    }
  });
}
