// 影片详情页
let detailItem = null;

function sourceAvailable(v) {
  const source = STATE.sources.find(s => s.name === v.source);
  if (source?.enabled) return true;
  toast(source ? '视频源已停用，请先在设置中启用' : '原视频源已删除，无法打开这条记录');
  return false;
}

async function openDetail(v) {
  if (!sourceAvailable(v)) return;
  const view = $('#view');
  const previous = currentView;
  const focus = document.activeElement;
  const y = $('#content-scroll').scrollTop;
  const fragment = document.createDocumentFragment();
  fragment.append(...view.childNodes);
  const seq = ++viewSeq;
  currentView = 'detail';
  detailItem = v;
  view.innerHTML = `<div class="page-title"><button class="chip" id="detail-back">← 返回</button> ${esc(v.name)}</div>
    <div id="detail"><div class="empty"><span class="spin"></span> 获取详情…</div></div>`;
  $('#content-scroll').scrollTo(0,0);
  $('#detail-back').onclick = () => {
    ++viewSeq;
    currentView = previous;
    detailItem = null;
    if (previous === 'fav') renderFav();
    else {
      view.replaceChildren(fragment);
      renderContinue();
    }
    if (focus?.isConnected) focus.focus({preventScroll:true});
    $('#content-scroll').scrollTo(0,y);
  };
  $('#detail-back').focus();
  let d, dErr = '';
  try { d = await invoke('detail', { sourceName: v.source, id: v.id }); }
  catch (err) { d = null; dErr = errText(err); }
  if (viewSeq !== seq) return;
  if (!d) {
    const detail = $('#detail');
    detail.innerHTML = emptyHTML(dErr
      ? '无法打开这部影片：' + dErr
      : '暂时无法打开这部影片，请返回重试或换源');
    if (library.favorite(v)) {
      detail.insertAdjacentHTML('beforeend','<button class="chip" id="fav-btn"></button>');
      bindFavorite($('#fav-btn'), v);
    }
    return;
  }
  const lines = d.vod_play_from?.split('$$$').filter(Boolean) || [];
  $('#detail').innerHTML = `
    <div style="display:flex;gap:24px;flex-wrap:wrap">
      <div class="detail-cover"><img data-cover="${esc(d.vod_pic)}" data-name="${esc(d.vod_name)}" style="width:220px;border-radius:12px;aspect-ratio:2/3;object-fit:cover"></div>
      <div style="flex:1;min-width:280px">
        <h2 style="margin-bottom:12px">${esc(d.vod_name)}</h2>
        <p style="line-height:2;color:var(--sub);font-size:14px">
          分类：${esc(d.type_name)}　年份：${esc(d.vod_year)}　地区：${esc(d.vod_area)}<br>
          导演：${esc(d.vod_director)}　主演：${esc(d.vod_actor)}<br>
          豆瓣：${esc(d.vod_douban_score) || '—'}<br>
          线路：${lines.length} 条　${esc(d.vod_remarks)}
        </p>

        <div style="margin-top:20px;display:flex;gap:12px">
          <button id="play-btn" style="padding:12px 32px;border:0;border-radius:10px;background:var(--accent);color:#fff;font-weight:700;font-size:16px">▶ 立即播放</button>
          <button id="fav-btn" style="padding:12px 24px;border:1px solid var(--line);border-radius:10px;background:var(--card)">☆ 收藏</button>
        </div>
        <p class="synopsis">${esc(d.vod_content)}</p>
      </div>
    </div>`;
  hydrateCovers($('#detail'));
  refreshResume();
  $('#play-btn').onclick = () => openPlayer(v, d.vod_name);
  bindFavorite($('#fav-btn'), v);
}
