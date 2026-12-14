// 连播只负责决定何时选哪一集，实际切集统一复用当前线路的 select。
function createEpisodeControls(video, state, persist, report) {
  const get = id => document.getElementById(id);
  const prev = get('pl-prev'), next = get('pl-next'), auto = get('pl-auto');
  const panel = get('up-next'), now = get('up-now'), cancelButton = get('up-cancel');
  let episodes = [], index = -1, direction = 1, select = null, pending = null;

  function cancel() {
    if (!pending) return false;
    clearTimeout(pending.timer);
    pending = null;
    panel.hidden = true;
    return true;
  }

  function refresh() {
    const solo = episodes.length < 2;
    prev.hidden = next.hidden = auto.hidden = solo;
    const enabled = state.settings.auto_next !== false && !video.loop;
    auto.setAttribute('aria-pressed', String(enabled));
    auto.textContent = video.loop ? '单集循环' : '连续播放';
    auto.title = video.loop ? '切换为连续播放' : (enabled ? '关闭' : '开启') + '自动播放下一集';
    if (!enabled) cancel();
    for (const [button,step,label,key] of [[prev,-1,'上一集','['],[next,1,'下一集',']']]) {
      const target = index >= 0 ? episodes[index + step*direction] : null;
      button.disabled = !target;
      button.title = target ? label + '：' + target.title + ' (' + key + ')' : '没有' + label;
    }
  }

  function bind(list, onSelect) {
    cancel();
    episodes = list;
    select = onSelect;
    index = -1;
    // 仅在整条线路都是严格递减的数字集号时反向走；特别篇等沿用源站顺序。
    const ids = list.map(ep => Number(episodeNumber(ep.title)));
    direction = ids.length > 1 && ids.every((n,i) => Number.isFinite(n) && (!i || n < ids[i-1])) ? -1 : 1;
    refresh();
    return direction < 0 ? list.length - 1 : 0;
  }

  function selected(i) {
    cancel();
    index = i;
    refresh();
  }

  function step(delta) {
    const target = index + delta*direction;
    if (index < 0 || !episodes[target] || !select) return;
    cancel();
    select(target);
  }

  function ended() {
    if (pending || video.loop || state.settings.auto_next === false || next.disabled || next.hidden) return;
    const target = episodes[index + direction];
    if (!target) return;
    const seconds = state.settings.auto_next_delay ?? 5;
    if (seconds === 0) { step(1); return; }
    const duration = seconds * 1000;
    const job = pending = { deadline: performance.now() + duration };
    get('up-label').textContent = target.title;
    panel.hidden = false;
    function tick() {
      if (pending !== job) return;
      if (video.loop || state.settings.auto_next === false) { cancel(); return; }
      const ms = job.deadline - performance.now();
      if (ms <= 0) { step(1); return; }
      get('up-time').textContent = Math.ceil(ms / 1000) + ' 秒后播放下一集';
      get('up-fill').style.transform = 'scaleX(' + ms/duration + ')';
      job.timer = setTimeout(tick, Math.min(100,ms));
    }
    tick();
  }

  prev.onclick = () => step(-1);
  next.onclick = now.onclick = () => step(1);
  cancelButton.onclick = cancel;
  video.addEventListener('play',cancel);
  video.addEventListener('seeking',cancel);
  auto.onclick = async () => {
    const enabled = video.loop || state.settings.auto_next === false;
    const oldLoop = video.loop, old = state.settings.auto_next;
    video.loop = false;
    state.settings.auto_next = enabled;
    auto.disabled = true;
    refresh();
    try {
      await persist(enabled);
    } catch (err) {
      state.settings.auto_next = old;
      video.loop = oldLoop;
      report('连播设置未保存：' + err);
    } finally {
      auto.disabled = false;
      refresh();
    }
  };
  return {bind, selected, step, ended, cancel, refresh, clear: () => bind([],null)};
}
