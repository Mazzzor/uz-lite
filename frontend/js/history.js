// 观看历史与收藏页
function refreshResume() {
  const button = $('#play-btn');
  if (!button || !detailItem) return;
  const recent = library.recent(detailItem);
  button.textContent = recent && recent.progress < 1
    ? '▶ 继续播放 ' + library.episode(recent) : '▶ 立即播放';
}

function emptyLibrary(tab, title, hint) {
  const icon = $('nav [data-nav="' + tab + '"] svg').outerHTML;
  return `<section class="empty library-empty">${icon}<h2>${title}</h2><p>${hint}</p></section>`;
}

function renderHistory() {
  const list = STATE.history;
  $('#view').innerHTML = `<div class="page-title">观看历史 <small>${list.length} 部</small></div>
    ${!STATE.settings.history ? '<p class="hint-line">已暂停记录观看历史</p>' : ''}
    ${list.length ? `<div id="recs">${list.map(r=>`<div class="list-row">
      <img data-cover="${esc(r.pic)}" data-name="${esc(r.name)}">
      <button class="info"><b>${esc(r.name)}</b><p>${esc(library.episode(r))} · ${esc(r.source)} · ${r.progress >= 1 ? '已看完' : '已看 ' + Math.round(r.progress*100) + '%'}</p><progress aria-label="观看进度" value="${Math.max(0,Math.min(1,Number(r.progress)||0))}" max="1"></progress></button>
      <button class="del">删除</button></div>`).join('')}</div><button id="clr" class="chip">清空历史</button>` : emptyLibrary('history','还没有观看记录',STATE.settings.history ? '播放影片后，可以在这里继续上次的进度。' : '在设置中开启历史记录后，即可保存观看进度。')}`;
  hydrateCovers($('#view'));
  const remove = async key => {
    try {
      await library.remove(key);
      if (currentView === 'history') renderHistory();
      toast(key == null ? '已清空历史' : '已删除观看记录');
    } catch { /* library reports the write error */ }
  };
  $$('#recs .list-row').forEach((row, i) => {
    const r = list[i];
    row.onclick = e => {
      if (e.target.closest('.del')) remove(r.key);
      else openPlayer(r, r.name, r);
    };
  });
  if ($('#clr')) $('#clr').onclick = () => {
    if (confirm('清空全部观看历史？此操作无法撤销。')) remove(null);
  };
}

function renderFav() {
  const list = STATE.favorites;
  $('#view').innerHTML = `<div class="page-title">我的收藏 <small>${list.length} 部</small></div>
    ${list.length ? `<div class="grid">${list.map(cardHTML).join('')}</div>` : emptyLibrary('fav','还没有收藏','在影片详情页点击「收藏」，就能在这里找到它。')}`;
  bindCards($('#view'), openDetail);
  hydrateCovers($('#view'));
}
