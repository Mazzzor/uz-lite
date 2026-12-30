// Tauri handles native dragging and double-click on the marked regions only.
(() => {
  const command = name => window.__TAURI_INTERNALS__.invoke('plugin:window|' + name);
  const icons = {
    minimize: ['最小化','M3 9h12'],
    toggle_maximize: ['最大化','M4 4h10v10H4Z'],
    close: ['关闭','M4 4l10 10M14 4 4 14']
  };
  const toggles = [];
  for (const bar of document.querySelectorAll('#topbar,.player-bar')) {
    const controls = document.createElement('div');
    controls.className = 'window-controls';
    controls.setAttribute('data-tauri-drag-region','');
    for (const [action,[label,path]] of Object.entries(icons)) {
      const b = document.createElement('button');
      b.dataset.window = action;
      b.title = label;
      b.setAttribute('aria-label',label);
      b.innerHTML = `<svg viewBox="0 0 18 18" aria-hidden="true"><path d="${path}"/></svg>`;
      if (action === 'toggle_maximize') toggles.push(b);
      b.onclick = () => command(action).catch(err => console.error(action,err));
      controls.append(b);
    }
    bar.append(controls);
  }
  let timer;
  function update() {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const max = await command('is_maximized').catch(()=>false);
      for (const b of toggles) {
        b.title = max ? '还原' : '最大化';
        b.setAttribute('aria-label',b.title);
        b.querySelector('path').setAttribute('d',max?'M3 6h9v9H3ZM6 6V3h9v9h-3':icons.toggle_maximize[1]);
      }
    },80);
  }
  window.addEventListener('resize',update);
  update();
})();
