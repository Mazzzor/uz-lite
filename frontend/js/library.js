// One ordered writer for the viewer's library. Never commit failed writes to the UI.
function createLibrary(state, invoke, report) {
  let tail = Promise.resolve();
  const keyOf = v => v.source + '|' + v.id;
  const episode = r => r.key.slice(keyOf(r).length + 1);
  const favorite = v => state.favorites.some(r => r.key === keyOf(v));
  const sameMovie = (a,b) => a.source === b.source && a.id === b.id;
  const recent = v => state.settings.history && state.history.find(r => sameMovie(r,v));
  const progress = (v, title) => state.settings.history ?
    state.history.find(r => r.key === keyOf(v) + '|' + title)?.progress || 0 : 0;

  function write(job) {
    const result = tail.then(job);
    tail = result.catch(err => report('保存失败：' + err));
    return result;
  }

  function record(v, key, value, line = '') {
    return { key, id: v.id, source: v.source, name: v.name, pic: v.pic || '',
      remarks: v.remarks || '', progress: value, ts: Date.now(), line };
  }

  function toggle(v) {
    return write(async () => {
      const key = keyOf(v);
      if (favorite(v)) {
        await invoke('del_favorite', {key});
        state.favorites = state.favorites.filter(r => r.key !== key);
        return false;
      }
      const r = record(v, key, 0);
      await invoke('add_favorite', {r});
      state.favorites.unshift(r);
      return true;
    });
  }

  function remove(key) {
    return write(async () => {
      if (key == null) {
        await invoke('clear_history');
        state.history = [];
      } else {
        await invoke('del_history', {key});
        state.history = state.history.filter(r => r.key !== key);
      }
    });
  }

  function save(v, title, line, value) {
    if (!state.settings.history || !Number.isFinite(value)) return;
    const key = keyOf(v) + '|' + title;
    const r = record(v, key, Math.max(0, Math.min(value, 1)), line);
    write(async () => {
      if (!state.settings.history) return;
      if (!r.progress) r.progress = progress(v, title);
      await invoke('add_history', {r});
      state.history = [r, ...state.history.filter(x => !sameMovie(x,r))].slice(0, 200);
    });
  }

  function continuing() {
    if (!state.settings.history) return [];
    return state.history.filter(r => r.progress < 1).slice(0, 4);
  }

  return { favorite, recent, episode, progress, toggle, remove, save, continuing, ready: () => tail };
}

function episodeNumber(title) {
  return title.trim().match(/^(?:第\s*)?0*(\d+)\s*(?:集|话|期)?$/)?.[1];
}

// Never guess by array position: lines may omit episodes or list them in reverse.
function episodeIndex(episodes, title) {
  if (!title) return episodes.length ? 0 : -1;
  const exact = episodes.findIndex(e => e.title.trim() === title.trim());
  if (exact !== -1) return exact;
  const id = episodeNumber(title);
  if (!id) return -1;
  const matches = episodes.map((e,i) => episodeNumber(e.title) === id ? i : -1).filter(i => i >= 0);
  return matches.length === 1 ? matches[0] : -1;
}
