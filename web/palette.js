import { clear, el } from './util.js';

export function initPalette(commands) {
  const backdrop = document.getElementById('palette-backdrop');
  const input = document.getElementById('palette-input');
  const list = document.getElementById('palette-list');
  const closeBtn = document.getElementById('palette-close');

  const availableCommands = () =>
    commands.filter((c) => !c.isAvailable || c.isAvailable());

  let activeIdx = 0;
  let filtered = availableCommands();

  const render = () => {
    clear(list);
    if (filtered.length === 0) {
      list.appendChild(el('div', { class: 'palette-desc', style: 'padding:12px', text: 'No matching commands' }));
      return;
    }
    filtered.forEach((cmd, idx) => {
      const btn = el('button', {
        class: `palette-item${idx === activeIdx ? ' active' : ''}`,
        type: 'button',
        role: 'option',
        onClick: () => run(cmd),
      }, [
        el('span', { class: 'palette-cmd', text: cmd.name }),
        el('span', { class: 'palette-desc', text: cmd.description }),
      ]);
      list.appendChild(btn);
    });
  };

  const updateFilter = () => {
    const avail = availableCommands();
    const q = input.value.trim().toLowerCase().replace(/^\/+/, '');
    if (!q) {
      filtered = avail;
    } else {
      filtered = avail.filter(
        (c) => c.name.slice(1).includes(q) || c.description.toLowerCase().includes(q),
      );
    }
    activeIdx = 0;
    render();
  };

  const open = () => {
    backdrop.hidden = false;
    input.value = '';
    updateFilter();
    requestAnimationFrame(() => input.focus());
  };

  const close = () => {
    backdrop.hidden = true;
  };

  const run = (cmd) => {
    close();
    cmd.action();
  };

  const isOpen = () => !backdrop.hidden;

  input.addEventListener('input', updateFilter);
  input.addEventListener('keydown', (ev) => {
    if (ev.key === 'ArrowDown') {
      ev.preventDefault();
      if (filtered.length > 0) {
        activeIdx = (activeIdx + 1) % filtered.length;
        render();
      }
    } else if (ev.key === 'ArrowUp') {
      ev.preventDefault();
      if (filtered.length > 0) {
        activeIdx = (activeIdx - 1 + filtered.length) % filtered.length;
        render();
      }
    } else if (ev.key === 'Enter') {
      ev.preventDefault();
      if (filtered[activeIdx]) run(filtered[activeIdx]);
    } else if (ev.key === 'Escape') {
      ev.preventDefault();
      close();
    }
  });

  backdrop.addEventListener('click', (ev) => {
    if (ev.target === backdrop) close();
  });
  closeBtn.addEventListener('click', close);

  return { open, close, isOpen };
}
