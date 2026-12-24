// UZ Lite 前端 —— 零框架、零构建，直接调用 Rust 命令
const invoke = (cmd,args) => HG.dispatch(cmd,args,STATE?.sources || []);
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];

let STATE = null;
let currentView = 'home';
let playerCtx = null;
let playerTitle = '';
let library;
let viewSeq = 0;
let catalogSeq = 0;
let playerSeq = 0;
let playback = null;
// 当前集原始播放地址。与 playback 分开保存：线路加载中/解析中/失败回退时 playback 会被重建或清空，
// 但「复制链接」仍应拿到用户刚点的那一集的地址。
let playerSrc = '';
let episodeControls;
let detailItem = null;
let returnFocus = null;

// 设置页重新打开前先等上次写入；局部音量/连播更新与整份偏好按操作顺序提交。
let settingsTail = Promise.resolve();
function writeSettings(job) {
  const result = settingsTail.then(job);
  settingsTail = result.catch(() => {});
  return result;
}

function sourceCount() {
  const count = STATE.sources.filter(s => s.enabled).length;
  $('#src-count').textContent = `已启用 ${count} 个源`;
  $('#src-count').classList.toggle('connected', count > 0);
}

// 「复制链接」按钮只在知道当前集地址后可用：加载中保持禁用，避免点了收到「没有可复制链接」的误导提示。
function setCopySource(url) {
  playerSrc = url || '';
  const btn = $('#p-copy');
  if (!btn) return;
  btn.disabled = !playerSrc;
  btn.title = playerSrc ? '复制当前集播放线路的 m3u8 链接' : '播放线路还在加载…';
}

function bindFavorite(button, item) {
  const refresh = () => {
    const on = library.favorite(item);
    button.textContent = on ? '★ 已收藏' : '☆ 收藏';
    button.setAttribute('aria-pressed', String(on));
    button.title = on ? '取消收藏' : '加入收藏';
  };
  refresh();
  button.onclick = async () => {
    button.disabled = true;
    try {
      const added = await library.toggle(item);
      refresh();
      if (detailItem && $('#fav-btn')) bindFavorite($('#fav-btn'), detailItem);
      if (currentView === 'fav') renderFav();
      toast(added ? '已收藏' : '已取消收藏');
    } catch { /* library reports the write error */ }
    finally { button.disabled = false; }
  };
}

function renderContinue() {
  const root = $('#continue');
  if (!root) return;
  const items = library.continuing();
  root.hidden = !items.length;
  root.innerHTML = `<h2>继续观看</h2><div class="resume-grid">${items.map(r =>
    `<button class="resume"><b>${esc(r.name)}</b><span>${esc(library.episode(r) || r.source)} · 已看 ${Math.round(r.progress*100)}%</span><progress max="1" value="${r.progress}"></progress></button>`
  ).join('')}</div>`;
  $$('button', root).forEach((b,i) => b.onclick = () => openPlayer(items[i], items[i].name, items[i]));
}

function toast(msg) {
  const t = $('#toast');
  t.textContent = msg; t.classList.add('show');
  clearTimeout(t._t); t._t = setTimeout(() => t.classList.remove('show'), 2200);
}

function esc(s) { return String(s ?? '').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c])); }

// Tauri 的 invoke 失败时抛的可能是字符串，也可能是 Error；统一成一句可读的原因，
// 让用户看到的提示能指向真正原因（HTTP 403 / 超时 / 格式不符…）而不是笼统一句话。
function errText(e) {
  const raw = typeof e === 'string' ? e : (e && (e.message || e.error)) || '';
  const text = String(raw).trim();
  return text || '未知原因';
}

// 合并同一封面的并发加载。失败不缓存，避免某次断网导致整次会话都没有海报。
const coverCache = new Map();
const COVER_LIMIT = 160;
function coverSrc(url) {
  if (!url) return Promise.resolve('');
  const cached = coverCache.get(url);
  if (cached) return cached;
  const task = invoke('cover', {url}).catch(() => '').then(data => {
    if (!data && coverCache.get(url) === task) coverCache.delete(url);
    return data || '';
  });
  if (coverCache.size >= COVER_LIMIT) coverCache.delete(coverCache.keys().next().value);
  coverCache.set(url, task);
  return task;
}

// 渐进式填充封面：先渲染卡片（占位色），封面到位后逐个替换
// 失败时不留黑块，改为显示片名首字，视觉上不破损
function hydrateCovers(root) {
  root.querySelectorAll('img[data-cover]').forEach(async img => {
    const url = img.dataset.cover;
    const name = img.dataset.name || '';
    const task = coverSrc(url);
    const src = await task;
    const fallback = () => {
      if (coverCache.get(url) === task) coverCache.delete(url);
      const fb = document.createElement('div');
      fb.className = 'cover-fb';
      fb.textContent = Array.from(name.trim())[0] || '影';
      img.replaceWith(fb);
    };
    if (!src) { fallback(); return; }
    img.onerror = fallback;
    img.src = src;
    img.classList.add('loaded');
  });
}

function cardHTML(v) {
  return `<div class="card" tabindex="0" role="button" data-vid="${esc(v.id)}" data-src="${esc(v.source)}" data-name="${esc(v.name)}" data-pic="${esc(v.pic)}" data-remarks="${esc(v.remarks)}">
    <img data-cover="${esc(v.pic)}" data-name="${esc(v.name)}" loading="lazy" alt="">
    <span class="tag">${esc(v.remarks)}</span><span class="src">${esc(v.source)}</span>
    <div class="meta"><div class="name">${esc(v.name)}</div><div class="remarks">${esc(v.type_name)} ${esc(v.year)}</div></div>
  </div>`;
}
function bindCards(root, onClick) {
  $$('.card', root).forEach(c => c.onclick = () => onClick({
    id: c.dataset.vid, source: c.dataset.src, name: c.dataset.name,
    pic: c.dataset.pic, remarks: c.dataset.remarks
  }));
}

// ---------- 视图 ----------
// 增量渲染：骨架屏 → 快速命中（缓存）→ 完整结果
// 用户感知：不等所有源返回，先看到能看的内容
function appendCatalog(grid, hint) {
  return (items, done, count, total) => {
    if (items.length) {
      if (total === items.length) grid.replaceChildren();
      const batch = document.createElement('template');
      batch.innerHTML = items.map(cardHTML).join('');
      bindCards(batch.content, openDetail);
      hydrateCovers(batch.content);
      grid.append(batch.content);
    }
    hint.textContent = total + ' 部影片' + (done < count ? ` · 已加载 ${done}/${count} 个源` : '');
  };
}

function noSourcePage(title) {
  const disabled = STATE.sources.length > 0;
  $('#view').innerHTML = `<section class="welcome" aria-label="${title}">
    ${$('#welcome-art').innerHTML}
    <h1>${disabled ? '所有视频源均已停用' : '尚未添加视频源'}</h1>
    <p>${disabled ? '启用一个视频源，即可继续浏览和搜索影片。' : '添加自己的视频源，开始浏览和搜索影片。本软件不提供影视资源。'}</p>
    <div class="welcome-actions">
      ${disabled ? '' : '<button id="quick-add"><svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v16M4 12h16"/></svg>添加视频源</button>'}
      <button id="diag-set"><svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7h4m6 0h8M3 17h9m6 0h3M13 7a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm5 10a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z"/></svg>管理视频源</button>
    </div>
  </section>`;
  bindDiagnosis();
  if (!disabled) $('#quick-add').onclick = async () => {
    await openSources();
    if (currentView === 'settings') $('#add-src')?.click();
  };
}

async function renderHome() {
  const view = $('#view');
  const seq = ++catalogSeq;
  const n = STATE.sources.filter(s=>s.enabled).length;
  if (!n) return noSourcePage('首页');
  view.innerHTML = `<section class="section" id="continue" hidden></section><div class="page-title">最近更新 <small><span class="spin"></span> 正在并发采集 ${n} 个源…</small></div>
    <div id="grid" class="grid">${skeletonCards(8)}</div>`;
  renderContinue();
  const grid = $('#grid');
  const hint = $('.page-title small');
  const current = () => seq === catalogSeq;
  const {total} = await streamCatalog(STATE.sources, sourceName => invoke('home', {sourceName}),
    current, appendCatalog(grid, hint));
  if (total || !current()) return;
  const message = await emptyDiagnosisHTML();
  if (!current()) return;
  grid.replaceChildren();
  grid.insertAdjacentHTML('afterend', message);
  hint.textContent = '暂时没有影片';
  bindDiagnosis();
}

// 采集全失败时，给出可操作的原因，而不是一句"暂无数据"
async function emptyDiagnosisHTML() {
  let health = [];
  try { health = await invoke('source_health'); } catch {}
  const rows = health.length
    ? health.map(h => `<div class="diag-row">
        <span class="dot ${h.last_ms >= 0 ? 'ok' : 'bad'}"></span>
        <b>${esc(h.name)}</b>
        <span class="diag-msg">${h.last_ms >= 0 ? h.last_ms + 'ms' : esc(h.last_error || '连接失败')}</span>
        ${h.tripped ? '<span class="diag-tag">已熔断</span>' : ''}
      </div>`).join('')
    : '<div class="diag-row">尚无请求记录</div>';
  return `<div class="empty">
    <div class="ico">📡</div>
    <div style="font-size:16px;color:var(--txt);margin-bottom:8px">暂未获取到影片</div>
    <div style="margin-bottom:16px">请检查视频源，或稍后重试。</div>
    <div class="diag">${rows}</div>
    <div style="margin-top:18px;display:flex;gap:10px;justify-content:center">
      <button id="diag-retry" class="chip">重新采集</button>
      <button id="diag-set" class="chip">去设置检查源</button>
    </div>
    <div style="margin-top:14px;font-size:12px;opacity:.7">
      已熔断的源 5 分钟内不再请求，避免每次白等超时
    </div>
  </div>`;
}

function bindDiagnosis() {
  if ($('#diag-retry')) $('#diag-retry').onclick = async () => {
    const seq = catalogSeq;
    try {
      await invoke('clear_caches');
      if (seq === catalogSeq) renderHome();
    } catch (err) { if (seq === catalogSeq) toast('刷新失败：' + err); }
  };
  if ($('#diag-set')) $('#diag-set').onclick = openSources;
}

async function openSources() {
  await nav('settings');
  $('#add-src')?.closest('.setting-group')?.scrollIntoView({block:'start'});
}

// 骨架卡片：立即给出视觉反馈，避免白屏等待
function skeletonCards(n) {
  return Array.from({length:n}, () => `<div class="card skeleton"><div class="sk-img"></div>
    <div class="sk-line" style="width:70%"></div><div class="sk-line" style="width:45%"></div></div>`).join('');
}

function emptyHTML(msg) { return `<div class="empty"><div class="ico">🎬</div>${esc(msg)}</div>`; }

// ============================================================
// 专属播放器控制层
// ============================================================
// 为什么不直接用 <video controls>：
// 原生控件的进度条在 m3u8 流上不可靠（duration 可能是 Infinity/NaN），
// 而且无法做悬停缩略图、音量滚轮、右键菜单、倍速弹层这些必要功能。
// 这里自绘一套，视频元素保持 controls 关闭。
const PL = {
  el: null,        // #stage
  video: null,
  ctrl: null,
  srcURL: '',      // 当前播放地址（缩略图抓帧用）
  hideTimer: null,
  drag: null,
  // 缩略图缓存：key 是取整后的秒数，value 是离屏 canvas
  thumbCache: new Map(),
};

// 滑条只捕获发起拖动的指针，不干扰列表滚动、输入框选字或视频源排序。
function plEndDrag(e) {
  const drag = PL.drag;
  if (!drag || (e?.pointerId != null && e.pointerId !== drag.id)) return;
  PL.drag = null;
  drag.track.classList.remove('drag');
  if (drag.track.hasPointerCapture(drag.id)) drag.track.releasePointerCapture(drag.id);
  plScheduleHide();
}

function plBindSlider(track, update, enabled = () => true) {
  // 拖动开始那一刻的几何基准，整个拖动期间不再重算。
  //
  // 为什么必须锁死：控制条 `.pl-ctrl` 有 `transition: opacity .2s,
  // transform .2s`。鼠标一移进控制区，它就开始从 `translateY(10px)`
  // 过渡到 0，期间 `getBoundingClientRect()` 每帧都在变。
  // 如果每次 pointermove 都重新取 rect，同一个鼠标位置算出来的比例
  // 就不一样：实测拖到一半时 #pl-vol 的 left 从 256 跳到 272，
  // 音量从 0.4 变成 0.15，用户的手没动、音量却自己跑。
  function apply(e) {
    const r = PL.drag?.rect || track.getBoundingClientRect();
    if (r.width && enabled()) update(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)));
  }
  track.addEventListener('pointerdown', e => {
    if (!e.isPrimary || e.button !== 0 || PL.drag || !enabled()) return;
    e.preventDefault();
    track.setPointerCapture(e.pointerId);
    PL.drag = {track, id: e.pointerId, rect: track.getBoundingClientRect()};
    track.classList.add('drag');
    $('#pl-tip').classList.remove('show');
    apply(e);
  });
  track.addEventListener('pointermove', e => {
    if (PL.drag?.track === track && PL.drag.id === e.pointerId) apply(e);
  });
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    track.addEventListener(type, plEndDrag);
  }
}

function plInit() {
  PL.el = $('#stage');
  PL.video = $('#video');
  PL.ctrl = $('#pl-ctrl');
  const v = PL.video;

  // ---- 进度条 ----
  const bar = $('#pl-progress');
  const canSeek = () => Number.isFinite(v.duration) && v.duration > 0;
  plBindSlider(bar, p => {
    v.currentTime = p * v.duration;
    plUpdateProgress();
  }, canSeek);
  window.addEventListener('blur', plEndDrag);
  // 悬停显示缩略图 + 时间
  bar.addEventListener('mousemove', e => {
    if (PL.drag || !canSeek()) return;
    const tip = $('#pl-tip');
    const r = bar.getBoundingClientRect();
    const p = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    tip.style.left = Math.max(40, Math.min(r.width - 40, e.clientX - r.left)) + 'px';
    tip.classList.add('show');
    $('#pl-tip-t').textContent = fmtTime(p * v.duration);
    plDrawThumb(p * v.duration);
  });
  bar.addEventListener('mouseleave', () => $('#pl-tip').classList.remove('show'));

  // ---- 播放/暂停 ----
  episodeControls = createEpisodeControls(v, STATE, enabled => writeSettings(async () => {
    await invoke('set_auto_next', {enabled});
    STATE.settings.auto_next = enabled;
  }), toast);
  $('#pl-play').onclick = () => (v.paused ? v.play().catch(() => {}) : v.pause());
  v.addEventListener('play', () => {
    $('#pl-play').textContent = '❚❚';
    plFlash('▶');
    plScheduleHide();
  });
  v.addEventListener('pause', () => {
    $('#pl-play').textContent = '▶';
    plShowCtrl(true);
  });

  // 点画面切换播放（双击全屏，所以单击要延迟判定）
  let clickTimer = null;
  PL.el.addEventListener('click', e => {
    // 控制条/遮罩上的点击不触发播放切换
    if (e.target.closest('.pl-ctrl') || e.target.closest('.pl-ctx') ||
        e.target.closest('#stage-msg, #up-next')) return;
    if (clickTimer) {
      clearTimeout(clickTimer);
      clickTimer = null;
      plToggleFullscreen();
      return;
    }
    const seq = playSeq;
    clickTimer = setTimeout(() => {
      clickTimer = null;
      if (seq !== playSeq) return;
      v.paused ? v.play().catch(() => {}) : v.pause();
    }, 220);
  });
  PL.el.addEventListener('dblclick', e => e.preventDefault());

  // ---- 音量 ----
  plBindSlider($('#pl-vol'), val => {
    v.volume = val;
    v.muted = val === 0;
    plUpdateVol();
  });
  // 滚轮调音量：在画面上滚动即可，不必对准音量条
  PL.el.addEventListener('wheel', e => {
    if (e.target.closest('.pl-ctx')) return;
    e.preventDefault();
    const step = e.deltaY < 0 ? 0.05 : -0.05;
    v.volume = Math.max(0, Math.min(1, v.volume + step));
    if (v.volume > 0) v.muted = false;
    plUpdateVol();
    plShowCtrl(true);
    toast(`音量 ${Math.round(v.volume * 100)}%`);
  }, { passive: false });
  $('#pl-mute').onclick = toggleMute;
  v.addEventListener('volumechange', plUpdateVol);

  // ---- 倍速 ----
  const speeds = [0.5, 0.75, 1, 1.25, 1.5, 2, 3];
  $('#pl-speed-pop').innerHTML = speeds.map(s =>
    `<button data-s="${s}"${s === 1 ? ' class="active"' : ''}>${s === 1 ? '正常' : s + 'x'}</button>`).join('');
  $$('#pl-speed-pop button').forEach(b => b.onclick = () => {
    v.defaultPlaybackRate = v.playbackRate = +b.dataset.s;
    $$('#pl-speed-pop button').forEach(x => x.classList.toggle('active', x === b));
    $('#pl-speed-btn').textContent = b.dataset.s === '1' ? '1.0x' : b.dataset.s + 'x';
    plHidePop();
    toast(`倍速 ${b.dataset.s}x`);
  });
  $('#pl-speed-btn').onclick = e => {
    e.stopPropagation();
    const pop = $('#pl-speed-pop');
    pop.classList.toggle('show');
    $('#pl-q-pop').classList.remove('show');
  };

  // ---- 画中画 ----
  $('#pl-pip').onclick = async () => {
    try {
      if (document.pictureInPictureElement) await document.exitPictureInPicture();
      else await v.requestPictureInPicture();
    } catch (e) { toast('当前环境不支持画中画'); }
  };

  // ---- 全屏 / 网页全屏 ----
  $('#pl-fs').onclick = plToggleFullscreen;
  $('#pl-webfs').onclick = () => {
    const on = PL.el.classList.toggle('webfs');
    $('#pl-webfs').textContent = on ? '⛶' : '⛶';
    toast(on ? '网页全屏' : '退出网页全屏');
  };
  document.addEventListener('fullscreenchange', () => {
    $('#pl-fs').textContent = document.fullscreenElement ? '⤡' : '⤢';
  });

  // ---- 右键菜单 ----
  PL.el.addEventListener('contextmenu', e => {
    if (e.target.closest('.pl-ctrl')) return;
    e.preventDefault();
    plShowCtx(e.clientX, e.clientY);
  });

  // ---- 控制条自动隐藏 ----
  PL.el.addEventListener('mousemove', plScheduleHide);
  PL.el.addEventListener('mouseleave', () => { if (!PL.drag) plShowCtrl(false); });

  // ---- 进度更新 ----
  v.addEventListener('timeupdate', plUpdateProgress);
  v.addEventListener('progress', plUpdateProgress);
  v.addEventListener('durationchange', () => {
    $('#pl-dur').textContent = fmtTime(v.duration);
    plUpdateProgress();
  });
  v.addEventListener('loadedmetadata', () => {
    $('#pl-dur').textContent = fmtTime(v.duration);
    plUpdateProgress();
  });

  plUpdateVol();
  $('#pl-dur').textContent = '0:00';
}

function plUpdateProgress() {
  const v = PL.video;
  if (!v) return;
  const dur = v.duration;
  const cur = v.currentTime || 0;
  const pct = (isFinite(dur) && dur > 0) ? (cur / dur) * 100 : 0;
  $('#pl-played').style.width = pct + '%';
  $('#pl-dot').style.left = pct + '%';
  $('#pl-cur').textContent = fmtTime(cur);
  // 缓冲进度：取当前时间之后的最后一个 buffered 区间末尾
  let bufPct = pct;
  try {
    const b = v.buffered;
    for (let i = 0; i < b.length; i++) {
      if (b.start(i) <= cur && cur <= b.end(i)) {
        bufPct = isFinite(dur) && dur > 0 ? (b.end(i) / dur) * 100 : pct;
        break;
      }
    }
  } catch {}
  $('#pl-buf').style.width = bufPct + '%';
}

function toggleMute() {
  const v = PL.video;
  if (!v.volume) {
    v.volume = PL.lastVolume || STATE.settings.volume || 0.5;
    v.muted = false;
  } else v.muted = !v.muted;
  plUpdateVol();
}

function plUpdateVol() {
  const v = PL.video;
  if (!v) return;
  if (v.volume > 0) PL.lastVolume = v.volume;
  const val = v.muted ? 0 : v.volume;
  $('#pl-vol-fill').style.width = (val * 100) + '%';
  $('#pl-vol-dot').style.left = (val * 100) + '%';
  $('#pl-mute').textContent = val === 0 ? '🔇' : (val < 0.5 ? '🔉' : '🔊');
}

function plShowCtrl(show) {
  PL.ctrl.classList.toggle('show', show);
  PL.el.classList.toggle('ctrl-on', show);
  if (show) plScheduleHide();
}
function plScheduleHide() {
  PL.ctrl.classList.add('show');
  PL.el.classList.add('ctrl-on');
  clearTimeout(PL.hideTimer);
  // 暂停时不自动隐藏（用户可能正在找按钮）
  PL.hideTimer = setTimeout(() => {
    if (PL.video && PL.video.paused) return;
    if (PL.drag) return;
    if ($('#pl-ctx') && $('#pl-ctx').classList.contains('show')) return;
    PL.ctrl.classList.remove('show');
    PL.el.classList.remove('ctrl-on');
  }, 2600);
}
function plHidePop() {
  $('#pl-speed-pop').classList.remove('show');
  $('#pl-q-pop').classList.remove('show');
}

/// 中央闪一下播放/暂停图标，给操作一个明确反馈
function plFlash(sym) {
  const f = $('#pl-flash');
  if (!f) return;
  f.textContent = sym;
  f.classList.remove('go');
  void f.offsetWidth;   // 强制重排，让动画能重播
  f.classList.add('go');
}

/// 后台预热缩略图：起播后自动抓几个时间点，用户真正悬停时多半直接命中缓存。
/// 只在视频稳定播放 4 秒后开始，避免和首帧解码抢带宽。
/// 注意：按时间递增顺序抓（hls 顺序拉分片最快），不要跳跃。
function thumbWarmup() {
  const seq = playSeq;
  const v = PL.video;
  if (!v || !PL.srcURL || !isFinite(v.duration) || v.duration <= 0) return;
  PL.thumbWarm = true;
  const dur = v.duration;
  const targets = [0.1, 0.25, 0.4, 0.55, 0.7, 0.85].map(p => Math.round(dur * p));
  let i = 0;
  const next = async () => {
    if (seq !== playSeq) return;
    if (i >= targets.length || !PL.srcURL) { PL.thumbWarm = false; return; }
    // 正在被用户主动抓帧时让路
    if (THUMB.busy) { setTimeout(next, 300); return; }
    THUMB.pending = targets[i++];
    await thumbGrab();
    setTimeout(next, 150);
  };
  setTimeout(next, 4000);
}

function plToggleFullscreen() {
  if (document.fullscreenElement) {
    document.exitFullscreen().catch(() => {});
  } else {
    PL.el.requestFullscreen().catch(() => toast('当前环境不允许全屏'));
  }
}

/// 悬停缩略图。
///
/// 直接在正在播放的 video 上 seek 抓帧会打断播放，不可接受；
/// 只用「已缓冲区间」又几乎全是未缓冲（26 分钟的片子只缓冲了前后 30 秒）。
/// 所以用一个独立的隐藏 <video> + 独立 hls 实例，按需 seek 抓帧。
/// m3u8 的 seek 只需下载目标那一个分片，代价可接受；结果缓存避免重复拉流。
const THUMB = {
  video: null,      // 隐藏的抓帧用 video
  hls: null,
  url: '',
  ready: false,
  busy: false,
  pending: null,    // 等待中的目标时间
  timer: null,
};

function thumbReset(url) {
  if (THUMB.url === url) return;
  clearTimeout(THUMB.timer);
  THUMB.url = url;
  THUMB.ready = false;
  THUMB.busy = false;
  THUMB.pending = null;
  PL.thumbCache.clear();
  if (THUMB.hls) { THUMB.hls.destroy(); THUMB.hls = null; }
  if (THUMB.video) {
    THUMB.video.removeAttribute('src');
    THUMB.video.load();
  }
}

function thumbEnsure() {
  if (THUMB.video) return THUMB.video;
  const v = document.createElement('video');
  v.muted = true;
  v.preload = 'auto';
  v.playsInline = true;
  // 不要设 crossOrigin='anonymous'：分片服务器多数不返回 CORS 头，
  // 设了会直接拉流失败。代价是画布被"污染"，getImageData 读不到像素——
  // 但 drawImage 到可见 canvas 仍然有效，缩略图照常显示。
  v.style.cssText = 'position:fixed;left:-9999px;top:-9999px;width:160px;height:90px;pointer-events:none';
  document.body.appendChild(v);
  THUMB.video = v;
  return v;
}

function plDrawThumb(t) {
  const cv = $('#pl-tip-cv');
  const ctx = cv.getContext('2d');
  const key = Math.round(t / 2) * 2;   // 2 秒粒度，减少重复抓帧

  // 精确命中
  if (PL.thumbCache.has(key)) {
    ctx.drawImage(PL.thumbCache.get(key), 0, 0, cv.width, cv.height);
    return;
  }
  // 就近命中：预热只抓了 6 个点，用户悬停任意位置时先用最近的已缓存帧顶上，
  // 同时后台抓真正目标帧，抓好后替换。这样悬停永远不会看到空白占位。
  // 阈值给到 120 秒：26 分钟的片子，相邻缓存点间隔约 160 秒，
  // 120 秒内的画面差异用户基本感知不到，比看"取帧中"好得多。
  let best = null, bestDist = Infinity;
  PL.thumbCache.forEach((canvas, k) => {
    const d = Math.abs(k - t);
    if (d < bestDist) { bestDist = d; best = canvas; }
  });
  if (best && bestDist < 120) {
    ctx.drawImage(best, 0, 0, cv.width, cv.height);
  } else {
    ctx.fillStyle = '#0d1117';
    ctx.fillRect(0, 0, cv.width, cv.height);
    ctx.fillStyle = '#5a6a7e';
    ctx.font = '12px sans-serif';
    ctx.textAlign = 'center';
    ctx.fillText('取帧中…', cv.width / 2, cv.height / 2 + 4);
  }

  if (!PL.srcURL) return;
  thumbReset(PL.srcURL);

  // 防抖：鼠标快速划过时不抓，只在停留 220ms 后才真正 seek
  THUMB.pending = key;
  clearTimeout(THUMB.timer);
  THUMB.timer = setTimeout(() => thumbGrab(), 220);
}

async function thumbGrab() {
  const seq = playSeq;
  const target = THUMB.pending;
  if (target == null || THUMB.busy) return;
  const v = thumbEnsure();
  THUMB.busy = true;
  try {
    // 首次：为隐藏 video 挂一个独立 hls 实例。
    // 关键优化：不在挂载后等 MANIFEST_PARSED 才 seek——那会白等 2~3 秒
    // （hls 会先预加载开头几个分片）。直接把 currentTime 设进去，
    // hls 解析完清单后会自己 seek 到目标位置，只拉那一个分片。
    if (!THUMB.ready) {
      if (!THUMB.hls && hls) {
        THUMB.hls = new window.Hls({
          ...playlistOptions(playback.manifest),
          ...(playback.track ? { fLoader:segLoader(playback.track,true) } : {}),
          // 缓冲给足：seek 到远端点时 hls 需要从目标分片开始重建缓冲，
          // 太小（如 6s）会导致每抓一帧都要重新握手，单帧耗时 6~9 秒。
          maxBufferLength: 30,
          maxMaxBufferLength: 60,
          enableWorker: true,
          backBufferLength: 60,   // 保留已抓过的位置，来回悬停不用重拉
        });
        THUMB.hls.loadSource(PL.srcURL);
        THUMB.hls.attachMedia(v);
      } else if (!THUMB.hls) {
        v.src = PL.srcURL;
      }
      THUMB.ready = true;
    }

    try { v.currentTime = target; } catch { /* 元数据未到时忽略，下面会重试 */ }

    // hls 的 seek 是异步的：设置 currentTime 后它才开始拉目标分片。
    // 坑：hls 会**立刻**把 currentTime 设成目标值，此时 readyState 掉到 1（HAVE_METADATA），
    // 画面还是旧帧。所以不能只看 currentTime，必须等 readyState 回到 >=2 且目标分片到齐。
    const deadline = Date.now() + 8000;
    let triedSeek = false;
    while (Date.now() < deadline) {
      if (seq !== playSeq) return;
      // 元数据到位后如果 currentTime 还没到目标（首次设值时被忽略），补一次
      if (!triedSeek && v.readyState >= 1 && Math.abs(v.currentTime - target) > 2) {
        try { v.currentTime = target; } catch {}
        triedSeek = true;
      }
      if (v.readyState >= 2 && v.videoWidth > 0) {
        let ok = false;
        try {
          const b = v.buffered;
          for (let i = 0; i < b.length; i++) {
            if (target >= b.start(i) - 1 && target <= b.end(i) + 1) { ok = true; break; }
          }
        } catch {}
        if (ok) break;
      }
      await new Promise(r => setTimeout(r, 100));
    }

    if (v.videoWidth && v.readyState >= 2) {
      const off = document.createElement('canvas');
      off.width = 160; off.height = 90;
      off.getContext('2d').drawImage(v, 0, 0, 160, 90);
      if (PL.thumbCache.size > 80) PL.thumbCache.clear();
      PL.thumbCache.set(target, off);
      // 立刻画上去（用户可能还停在这个位置）
      if (THUMB.pending === target) {
        const cv = $('#pl-tip-cv');
        cv.getContext('2d').drawImage(off, 0, 0, cv.width, cv.height);
      }
    }
  } catch {
    /* 抓不到就保持占位，不影响播放 */
  } finally {
    if (seq === playSeq) THUMB.busy = false;
  }
}

/// 右键菜单：画面比例、画质、循环、播放信息
function plShowCtx(x, y) {
  const v = PL.video;
  const box = $('#pl-ctx');
  const ratios = [['contain', '适应画面'], ['cover', '铺满裁切'], ['fill', '拉伸填满']];
  const cur = v.style.objectFit || 'contain';
  box.innerHTML = `
    <div class="ctx-group">
      <div class="ctx-title">画面比例</div>
      ${ratios.map(([k, n]) => `<button data-fit="${k}" class="${cur === k ? 'on' : ''}">${n}</button>`).join('')}
    </div>
    <div class="ctx-group">
      <div class="ctx-title">播放</div>
      <button data-act="loop" class="${v.loop ? 'on' : ''}">${v.loop ? '✓ ' : ''}循环播放</button>
      <button data-act="mute">${v.muted || !v.volume ? '取消静音' : '静音'}</button>
    </div>
    <div class="ctx-group">
      <div class="ctx-title">信息</div>
      <button data-act="info">${v.videoWidth}×${v.videoHeight} · ${(v.playbackRate)}x</button>
    </div>`;
  box.classList.add('show');
  // 贴边时翻转，避免菜单被裁掉
  const bw = box.offsetWidth, bh = box.offsetHeight;
  const left = x + bw > window.innerWidth ? x - bw : x;
  const top = y + bh > window.innerHeight ? y - bh : y;
  box.style.left = Math.max(4, left) + 'px';
  box.style.top = Math.max(4, top) + 'px';

  $$('#pl-ctx button').forEach(b => b.onclick = () => {
    if (b.dataset.fit) {
      v.style.objectFit = b.dataset.fit;
      // 铺满/拉伸时模糊背景就没意义了，去掉避免双层
      PL.el.classList.toggle('pillarbox', b.dataset.fit === 'contain' && PL.el.dataset.needPillar === '1');
    } else if (b.dataset.act === 'loop') {
      v.loop = !v.loop;
      episodeControls.refresh();
    } else if (b.dataset.act === 'mute') {
      toggleMute();
    }
    plCloseCtx();
  });
}
function plCloseCtx() { $('#pl-ctx').classList.remove('show'); }
document.addEventListener('click', e => {
  if (!e.target.closest('#pl-ctx') && !e.target.closest('#pl-speed-btn') && !e.target.closest('#pl-speed-pop')) {
    plHidePop();
    plCloseCtx();
  }
});

/// 清晰度切换：hls.js 解析出多个码率档位时才有意义
function plRefreshLevels() {
  const wrap = $('#pl-q-wrap');
  if (!hls || !hls.levels || hls.levels.length <= 1) {
    wrap.style.display = 'none';
    return;
  }
  wrap.style.display = '';
  const labels = hls.levels.map((l, i) => {
    const h = l.height ? `${l.height}P` : `${Math.round((l.bitrate || 0) / 1000)}k`;
    return { i, label: h };
  });
  // 去重：同一分辨率有多个码率时只留最高的
  const seen = new Map();
  labels.forEach(l => {
    const k = l.label;
    if (!seen.has(k) || (hls.levels[l.i].bitrate > hls.levels[seen.get(k).i].bitrate)) seen.set(k, l);
  });
  const uniq = [...seen.values()].sort((a, b) => (hls.levels[b.i].height || 0) - (hls.levels[a.i].height || 0));
  $('#pl-q-pop').innerHTML = `<button data-lv="-1" class="${hls.currentLevel === -1 ? 'active' : ''}">自动</button>` +
    uniq.map(l => `<button data-lv="${l.i}" class="${hls.currentLevel === l.i ? 'active' : ''}">${l.label}</button>`).join('');
  $$('#pl-q-pop button').forEach(b => b.onclick = () => {
    const lv = +b.dataset.lv;
    hls.currentLevel = lv;
    $$('#pl-q-pop button').forEach(x => x.classList.toggle('active', x === b));
    $('#pl-q-btn').textContent = lv === -1 ? '清晰度' : b.textContent;
    plHidePop();
    toast(lv === -1 ? '自动清晰度' : `切换到 ${b.textContent}`);
  });
  $('#pl-q-btn').onclick = e => {
    e.stopPropagation();
    $('#pl-q-pop').classList.toggle('show');
    $('#pl-speed-pop').classList.remove('show');
  };
}


// ---------- 分类浏览 ----------
// 分类是「源内局部」概念：360 源的 type_id=1 是电影，别的源可能是连续剧。
// 所以必须先选源再选分类，不能像搜索那样把多源结果混在一起。
// 记住上次选的源/分类，用户来回切换页面不会重置。
let catSrc = '';
let catId = '';
let catClasses = [];
let catPage = 1;
let catSeq = 0;

function renderCat() {
  const enabled = STATE.sources.filter(s => s.enabled);
  if (!enabled.length) return noSourcePage('分类');
  // 上次选的源可能被禁用/删掉了，回退到第一个
  if (!catSrc || !enabled.some(s => s.name === catSrc)) {
    catSrc = enabled[0].name;
    catId = '';
    catClasses = [];
  }
  $('#view').innerHTML = `
    <div class="page-title">分类浏览 <small id="cat-sub"></small></div>
    <div class="cat-bar">
      <span class="cat-label">源</span>
      <select id="cat-src">${enabled.map(s =>
        `<option value="${esc(s.name)}"${s.name === catSrc ? ' selected' : ''}>${esc(s.display ? s.display() : (s.label || s.name))}</option>`).join('')}</select>
      <span class="cat-label" style="margin-left:14px">分类</span>
      <div id="cat-list" class="cat-list"></div>
    </div>
    <div id="cat-body"><div class="empty"><span class="spin"></span> 载入分类…</div></div>`;

  $('#cat-src').onchange = () => {
    catSrc = $('#cat-src').value;
    catId = '';
    catClasses = [];
    loadClasses();
  };
  loadClasses();
}

async function loadClasses() {
  const seq = ++catSeq;
  const body = $('#cat-body');
  $('#cat-list').replaceChildren();
  $('#cat-sub').textContent = '';
  catClasses = [];
  if (body) body.innerHTML = `<div class="empty"><span class="spin"></span> 载入分类…</div>`;
  let cls = [];
  try { cls = await invoke('classes', { sourceName: catSrc }); }
  catch (e) {
    if (seq === catSeq && body?.isConnected) {
      $('#cat-list').replaceChildren();
      body.innerHTML = emptyHTML('无法加载分类：' + e);
    }
    return;
  }
  if (seq !== catSeq || currentView !== 'cat' || !document.contains(body)) return;
  cls = cls.filter(c => c.type_id != null && String(c.type_id).trim())
    .map(c => ({...c, type_id:String(c.type_id)}));
  catClasses = cls;
  if (!cls.length) {
    if (body) body.innerHTML = emptyHTML('这个源没有提供分类接口，直接用搜索找片');
    const sub = $('#cat-sub'); if (sub) sub.textContent = '';
    return;
  }
  // 只显示「子分类」：实测 360 源父分类（电影/连续剧，pid=0）查出来是空列表，
  // 子分类（动作片/喜剧片，pid>0）才有数据。若源完全不提供 pid（全是 0/空），
  // 说明它没有父子层级，此时全显示，否则会把分类列表清空。
  const isChild = c => {
    const pid = c.type_pid;
    if (pid == null || pid === '' || pid === 0 || pid === '0') return false;
    return true;
  };
  const visible = cls.some(isChild) ? cls.filter(isChild) : cls;
  // 没选过分类，或上次选的分类不在可见列表里了，默认第一个
  if (!catId || !visible.some(c => c.type_id === catId)) catId = visible[0].type_id;
  $('#cat-list').innerHTML = visible.map(c =>
    `<button data-cid="${esc(c.type_id)}" class="${c.type_id === catId ? 'active' : ''}">${esc(c.type_name)}</button>`).join('');
  $$('#cat-list button').forEach(b => b.onclick = () => {
    if (b.dataset.cid === catId) return;
    catId = b.dataset.cid;
    catPage = 1;
    $$('#cat-list button').forEach(x => x.classList.toggle('active', x.dataset.cid === catId));
    loadPage();
  });
  catPage = 1;
  loadPage();
}

async function loadPage() {
  const seq = ++catSeq;
  const body = $('#cat-body');
  if (!body) return;
  body.innerHTML = `<div class="grid">${skeletonCards(12)}</div>`;
  const t0 = performance.now();
  let r;
  try {
    r = await invoke('browse', { sourceName: catSrc, typeId: catId, page: catPage });
  } catch (e) {
    r = { error: String(e), items: [] };
  }
  if (seq !== catSeq || currentView !== 'cat' || !document.contains(body)) return;
  const ms = Math.round(performance.now() - t0);
  const cls = catClasses.find(c => c.type_id === catId);
  const sub = $('#cat-sub');
  if (sub) sub.textContent = cls ? cls.type_name : '';

  if (r.error || !r.items.length) {
    const message = r.error ? '加载失败：' + r.error : (catPage > 1 ? '已经到最后一页了' : '这个分类下没有影片');
    body.innerHTML = emptyHTML(message) + `<div class="pager">
      ${catPage > 1 ? '<button id="pg-prev" class="chip">← 上一页</button>' : ''}
      <button id="pg-retry" class="chip">重新加载</button></div>`;
    if ($('#pg-prev')) $('#pg-prev').onclick = () => { catPage--; loadPage(); };
    $('#pg-retry').onclick = loadPage;
    return;
  }
  // pagecount 有的源不给（0），此时只能靠「本页是否满」判断还有没有下一页
  const maxPage = r.pagecount || 0;
  const hasPrev = catPage > 1;
  const hasNext = maxPage ? catPage < maxPage : r.items.length > 0;
  body.innerHTML = `
    <div class="page-title" style="margin:4px 0 14px">
      <small>${r.total ? `${r.total} 部 · ` : ''}第 ${catPage} 页${maxPage ? ` / ${maxPage}` : ''} · ${ms}ms</small>
    </div>
    <div class="grid">${r.items.map(cardHTML).join('')}</div>
    <div class="pager">
      <button id="pg-prev" class="chip"${hasPrev ? '' : ' disabled'}>← 上一页</button>
      <span class="pg-info">${catPage}${maxPage ? ' / ' + maxPage : ''}</span>
      <button id="pg-next" class="chip"${hasNext ? '' : ' disabled'}>下一页 →</button>
      <span class="pg-jump">
        跳到 <input id="pg-input" type="number" min="1"${maxPage ? ` max="${maxPage}"` : ''} value="${catPage}"> 页
        <button id="pg-go" class="chip">确定</button>
      </span>
    </div>`;
  bindCards(body, openDetail);
  hydrateCovers(body);
  if ($('#pg-prev')) $('#pg-prev').onclick = () => { if (catPage > 1) { catPage--; loadPage(); scrollTop(); } };
  if ($('#pg-next')) $('#pg-next').onclick = () => { catPage++; loadPage(); scrollTop(); };
  const jump = () => {
    const input = $('#pg-input');
    const v = input.valueAsNumber;
    if (!Number.isInteger(v) || v < 1 || v > 4294967295 || (maxPage && v > maxPage)) {
      input.value = catPage;
      toast(maxPage ? '请输入 1 到 ' + maxPage + ' 之间的整数页码' : '请输入有效的正整数页码');
      return;
    }
    if (v === catPage) return;
    catPage = v;
    loadPage(); scrollTop();
  };
  if ($('#pg-go')) $('#pg-go').onclick = jump;
  if ($('#pg-input')) $('#pg-input').onkeydown = e => { if (e.key === 'Enter') jump(); };
}

function scrollTop() { $('#content-scroll').scrollTo({ top: 0, behavior: 'smooth' }); }

function renderSearch() {
  if (!STATE.sources.some(s => s.enabled)) return noSourcePage('搜索');
  $('#view').innerHTML = `
    <div class="page-title">搜索</div>
    <div class="searchbar"><input id="kw" placeholder="输入片名，回车搜索全部视频源…"><button id="do-search">搜索</button></div>
    <div id="result"></div>`;
  const seq = catalogSeq;
  let query = 0;
  const results = $('#result');
  const go = async () => {
    const id = ++query;
    const current = () => id === query && seq === catalogSeq;
    const kw = $('#kw').value.trim();
    if (!kw) { results.replaceChildren(); return; }
    results.innerHTML = `<div class="page-title">搜索结果 <small role="status">正在搜索…</small></div>
      <div class="grid">${skeletonCards(4)}</div>`;
    const {total,failed} = await streamCatalog(STATE.sources,
      sourceName => invoke('search', {wd:kw, sourceName}), current,
      appendCatalog($('.grid',results), $('small',results)));
    if (!current()) return;
    const unsupported = await invoke('search_unsupported').catch(() => []);
    if (!current()) return;
    const enabled = STATE.sources.filter(s => s.enabled && !unsupported.includes(s.name));
    if (!total) {
      const health = await invoke('source_health').catch(() => []);
      if (!current()) return;
      if (!enabled.length) {
        results.innerHTML = emptyHTML('当前视频源暂不支持搜索，请到首页或分类浏览');
      } else if (failed >= enabled.length || enabled.every(s => health.some(h => h.name === s.name && (h.tripped || h.last_ms < 0)))) {
        results.innerHTML = emptyHTML('搜索请求未成功，请稍后重试或到分类浏览');
      } else {
        results.innerHTML = `<div class="empty">
          <div class="ico">🔍</div>
          <div style="font-size:16px;color:var(--txt);margin-bottom:8px">没有找到「${esc(kw)}」</div>
          <div>试试更短的关键词，或换用片名的一部分</div>
        </div>`;
      }
    }
    if (unsupported.length) {
      const note = document.createElement('div');
      note.className = 'hint-line';
      note.textContent = '暂不支持搜索：' + unsupported.join('、') + '。仍可在首页和分类浏览。';
      if (total) $('.page-title',results).after(note);
      else results.append(note);
    }
  };
  $('#do-search').onclick = go;
  $('#kw').onkeydown = e => { if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) go(); };
  $('#kw').oninput = e => {
    if (!e.target.value.trim()) { ++query; results.replaceChildren(); }
  };
  $('#kw').focus();
}

function refreshResume() {
  const button = $('#play-btn');
  if (!button || !detailItem) return;
  const recent = library.recent(detailItem);
  button.textContent = recent && recent.progress < 1
    ? '▶ 继续播放 ' + library.episode(recent) : '▶ 立即播放';
}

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

async function openPlayer(v, title, record = library.recent(v)) {
  if (!sourceAvailable(v)) return;
  const session = ++playerSeq;
  episodeControls.clear();
  if (playback) stopMedia();
  setCopySource('');
  returnFocus = document.activeElement;
  playerCtx = v;
  playerTitle = (title || v.name || '').replace(/\s{2,}/g, ' ').trim();
  epUserToggled = false;
  PL.video.loop = false;
  $('#app').inert = true;
  $('#player').classList.remove('hidden');
  $('#p-back').focus();
  $('#p-title').textContent = playerTitle;
  bindFavorite($('#p-fav'), v);
  $('#p-copy').onclick = async () => {
    const url = playback?.src || playerSrc;
    if (!url) { toast('播放线路还在加载，请稍候再复制'); return; }
    try {
      await navigator.clipboard.writeText(url);
      toast(/\.m3u8(\?|$)/i.test(url) ? '已复制当集 m3u8 链接' : '已复制当集播放链接');
    } catch { toast('复制失败'); }
  };
  const lineSel = $('#p-line');
  lineSel.replaceChildren();
  lineSel.style.display = 'none';
  $('#episodes').replaceChildren();
  $('#ep-count').textContent = '';
  showStage('正在获取播放线路…', true);
  let lines = [];
  const desired = record ? library.episode(record) : '';

  function setLineOptions(preferName, fallbackIndex) {
    lineSel.innerHTML = lines.map((l,i) => `<option value="${i}">${esc(l.name)}</option>`).join('');
    lineSel.style.display = lines.length > 1 ? '' : 'none';
    let idx = preferName ? lines.findIndex(l => l.name === preferName) : -1;
    if (idx < 0) idx = Math.max(0, Math.min(fallbackIndex, lines.length - 1));
    lineSel.value = String(idx);
    return idx;
  }

  function loadLine(index, wanted, resume) {
    const {episodes: eps, name} = lines[index];
    $('#ep-count').textContent = eps.length ? eps.length + ' 集' : '';
    $('#episodes').innerHTML = eps.map((ep,i) =>
      `<button data-i="${i}" title="${esc(ep.title)}">${esc(ep.title.trim())}</button>`).join('');
    const buttons = $$('#episodes button');
    const select = (i, position) => {
      if (session !== playerSeq) return;
      episodeControls.selected(i);
      buttons.forEach((b,j) => {
        b.classList.toggle('active', i === j);
        if (i === j) b.setAttribute('aria-current','true');
        else b.removeAttribute('aria-current');
      });
      buttons[i].scrollIntoView({block:'nearest',inline:'nearest'});
      const ep = eps[i];
      const ready = ep.prepared;
      delete ep.prepared;
      playURL(ready || ep.url, ep.title, name, position, ready ? null : ep.resolve);
    };
    buttons.forEach((b,i) => b.onclick = () => select(i));
    autoCollapseEpisodes(eps.length);
    const initial = episodeControls.bind(eps,select);
    const selected = wanted ? episodeIndex(eps, wanted) : eps.length ? initial : -1;
    if (selected >= 0) select(selected, resume);
    else {
      stopMedia();
      setCopySource('');
      $('.episodes-wrap').classList.remove('solo');
      $('#episodes').classList.remove('collapsed');
      $('#ep-toggle').textContent = '收起';
      showStage(eps.length ? '该线路未匹配到原剧集，请手动选集' : '该线路没有剧集', false);
    }
  }
  lineSel.onchange = () => {
    const video = $('#video');
    const value = playback?.started && video.duration > 0 ? video.currentTime / video.duration : playback?.resume;
    loadLine(+lineSel.value, playback?.title || desired, value);
  };

  // 刷新：重新向源站要一次线路（播放地址可能已过期或 403），再按当前线路名、当前集名与观看进度续播。
  // 正在播放时刷新失败不动原播放，只提示原因；首次线路就没取到时，刷新按钮同样可重试。
  const reloadBtn = $('#p-reload');
  reloadBtn.disabled = false;
  let reloading = false;
  reloadBtn.onclick = async () => {
    if (reloading || session !== playerSeq) return;
    reloading = true;
    reloadBtn.disabled = true;
    const video = $('#video');
    const prev = playback;
    const wantedEp = prev ? prev.title : desired;
    const lineName = prev?.line || '';
    const previousIndex = +lineSel.value || 0;
    const progress = prev
      ? (prev.started && Number.isFinite(video.duration) && video.duration > 0
          ? video.currentTime / video.duration
          : (prev.resume ?? prev.last ?? 0))
      : (STATE.settings.history ? record?.progress || 0 : 0);
    if (!prev) showStage('正在重新获取播放线路…', true);
    try {
      const refreshSeq = playSeq;
      const fresh = await invoke('play_lines', { sourceName: v.source, id: v.id });
      if (session !== playerSeq || refreshSeq !== playSeq) return;
      if (!fresh.length) {
        if (!prev) showStage('未获取到播放线路，请返回后换源', false);
        toast('刷新失败：未获取到播放线路');
        return;
      }
      const eps = fresh[0]?.episodes || [];
      const ep = eps[episodeIndex(eps, wantedEp)] || eps[0];
      if (ep?.resolve) {
        const oldSeq = playSeq;
        ep.prepared = await ep.resolve();
        if (session !== playerSeq || oldSeq !== playSeq) return;
      }
      lines = fresh;
      const index = setLineOptions(lineName, previousIndex);
      loadLine(index, wantedEp, progress);
      toast('已刷新当前线路');
    } catch (err) {
      if (session !== playerSeq) return;
      if (!prev) showStage('未获取到播放线路：' + errText(err), false);
      toast('刷新失败：' + errText(err));
    } finally {
      if (session === playerSeq) {
        reloading = false;
        reloadBtn.disabled = false;
      }
    }
  };

  try { lines = await invoke('play_lines', { sourceName: v.source, id: v.id }); }
  catch (err) {
    if (session === playerSeq) showStage('未获取到播放线路：' + errText(err), false);
    return;
  }
  if (session !== playerSeq) return;
  if (!lines.length) {
    showStage('未获取到播放线路，请返回后换源', false);
    return;
  }
  const preferred = lines.findIndex(l => l.name === record?.line && episodeIndex(l.episodes, desired) >= 0);
  const first = preferred >= 0 ? preferred : Math.max(0, lines.findIndex(l => episodeIndex(l.episodes, desired) >= 0));
  setLineOptions('', first);
  loadLine(first, desired, STATE.settings.history ? record?.progress : 0);
  // 点播即记：解析接口超时回退 + 起播缓冲可能耗 5~20 秒，这期间返回/退出
  // 也必须留下"看过"，不能等 onplaying 才写第一条历史。
  // 只在本片首次进入播放器时记；播放器内换集仍等真正开播（避免误点覆盖续播进度）。
  if (playback && playerCtx) library.save(playerCtx, playback.title, playback.line, playback.resume || 0);
}

function saveProgress(ended = false) {
  const video = $('#video');
  if (!playback?.started || !playerCtx || !STATE.settings.history) return;
  if (playback.completed && !ended) return;
  const value = ended ? 1 : video.currentTime / video.duration;
  if (!Number.isFinite(value) || value < 0 || value === playback.last) return;
  playback.last = value;
  playback.savedAt = performance.now();
  library.save(playerCtx, playback.title, playback.line, value);
}

function showRoute(label = '', reason = '') {
  const badge = $('#p-route');
  badge.hidden = !label;
  badge.textContent = label;
  badge.title = reason || label;
  badge.classList.toggle('fallback', !!reason);
  badge.setAttribute('aria-label', reason ? label + '，' + reason : label);
}

function stopMedia() {
  showRoute();
  episodeControls.cancel();
  ++playSeq;
  clearTimeout(playback?.startupTimer);
  playback?.track?.stop();
  saveProgress();
  playback = null;
  const video = $('#video');
  for (const name of ['loadedmetadata', 'playing', 'pause', 'ended', 'timeupdate', 'canplay', 'waiting', 'resize', 'error']) {
    video['on' + name] = null;
  }
  video.pause();
  if (hls) { hls.destroy(); hls = null; }
  video.removeAttribute('src');
  video.load();
  PL.srcURL = '';
  thumbReset('__none__');
}

// 剧集数很少时整条收起：1 集时"1 集 / 展开"没有任何信息量，纯粹白占 42px 画面高度
let epUserToggled = false;
function autoCollapseEpisodes(n) {
  const wrap = $('.episodes-wrap');
  if (wrap) wrap.classList.toggle('solo', n <= 1);
  if (epUserToggled) return;
  // 2~12 集直接平铺（不会撑太高），超过 12 集才默认收起避免挤占画面
  const shouldCollapse = n > 12;
  $('#episodes').classList.toggle('collapsed', shouldCollapse);
  $('#ep-toggle').textContent = shouldCollapse ? '展开' : '收起';
  $('#ep-toggle').style.display = n === 0 ? 'none' : '';
}

// 视频舞台状态提示：加载中 / 错误 / 点一下播放
// 关键：waiting/playing 事件顺序不稳定（playing 可能先于 waiting 触发），
// 只靠事件配对会让"缓冲中"永久卡住挡住画面，所以必须加超时兜底。
let stageTimer = null;
function showStage(text, spinning) {
  const box = $('#stage-msg');
  if (!box) return;
  if (stageTimer) { clearTimeout(stageTimer); stageTimer = null; }
  box.classList.remove('hidden');
  // 只有"需要用户点一下"的提示才接受点击，加载中的遮罩不能挡住画面
  box.classList.toggle('tappable', !spinning && text.indexOf('点一下') === 0);
  if (spinning) {
    box.querySelector('.big').innerHTML = '<span class="spin" style="width:34px;height:34px;border-width:3px"></span>';
  } else {
    box.querySelector('.big').textContent = '▶';
  }
  $('#stage-text').textContent = text;
  // 缓冲提示最多显示 6 秒，之后自动让位（画面已在动就别挡着）
  if (spinning && text.indexOf('缓冲') === 0) {
    stageTimer = setTimeout(() => {
      const v = $('#video');
      if (v && !v.paused && v.readyState >= 2) hideStage();
    }, 6000);
  }
}
function hideStage() {
  const box = $('#stage-msg');
  if (stageTimer) { clearTimeout(stageTimer); stageTimer = null; }
  if (box) { box.classList.add('hidden'); box.classList.remove('tappable'); }
}

function fmtTime(sec) {
  if (!isFinite(sec) || sec < 0) return '0:00';
  const s = Math.floor(sec % 60);
  const m = Math.floor(sec / 60) % 60;
  const h = Math.floor(sec / 3600);
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
    : `${m}:${String(s).padStart(2, '0')}`;
}

/// 竖屏/窄幅视频在宽屏容器里会留大片黑边。
/// 用视频帧做背景铺满舞台（模糊+压暗），主体仍用 contain 保持完整画面。
/// 注意：CSS 的 background:inherit 拿不到视频帧，必须用 canvas 抓一帧。
function fitStage(video) {
  const stage = video.closest('.stage');
  if (!stage) return;
  const vw = video.videoWidth, vh = video.videoHeight;
  if (!vw || !vh) return;
  const cw = stage.clientWidth, ch = stage.clientHeight;
  if (!cw || !ch) return;
  const vr = vw / vh, cr = cw / ch;
  const needFill = Math.abs(vr - cr) / cr > 0.25;
  stage.classList.toggle('pillarbox', needFill);
  if (!needFill) { stage.style.removeProperty('--poster'); return; }

  // 抓一帧缩到 64px 宽当模糊背景（够用且几乎无开销）
  try {
    const c = document.createElement('canvas');
    const w = 64, h = Math.max(1, Math.round(64 * vh / vw));
    c.width = w; c.height = h;
    c.getContext('2d').drawImage(video, 0, 0, w, h);
    stage.style.setProperty('--poster', `url(${c.toDataURL('image/jpeg', 0.6)})`);
  } catch { /* 跨域帧抓不到就退回纯黑，不影响播放 */ }
}

/// 首帧往往是黑的（还没解码出画面），onresize 触发时机太早。
/// 起播后再补抓一次，背景才有真实内容。
function refreshPoster(video) {
  if (!video.videoWidth) return;
  fitStage(video);
  setTimeout(() => fitStage(video), 1200);
}

// HLS 播放：WebView2 的 <video> 原生只支持 mp4/mp4a，m3u8 必须交给 hls.js 解封装。
// 不用 hls.js 时 video.error.code = 4 (MEDIA_ERR_SRC_NOT_SUPPORTED)，用户只看到黑屏。
let hls = null;

// hls.js 必须知道清单最终 URL，才能正确解析相对分片、密钥和子清单。
// 只替换首次 manifest 的读取；后续子清单、刷新和分片仍使用原生加载器。
function playlistOptions(manifest) {
  if (!manifest) return {};
  return {
    pLoader: class extends window.Hls.DefaultConfig.loader {
      load(context, config, callbacks) {
        if (context.type !== 'manifest') return super.load(context, config, callbacks);
        this.context = context;
        const stats = this.stats;
        stats.loading.start = performance.now();
        queueMicrotask(() => {
          if (this.context !== context || stats.aborted) return;
          stats.loading.first = stats.loading.end = performance.now();
          stats.loaded = stats.total = manifest.length;
          callbacks.onSuccess({url: context.url, data: manifest, code: 200}, stats, context, null);
        });
      }
      abort() {
        if (this.context?.type === 'manifest') this.stats.aborted = true;
        super.abort();
      }
    }
  };
}

function isHlsUrl(raw) {
  try {
    const url = new URL(raw);
    return /^https?:$/.test(url.protocol) && /\.m3u8$/i.test(url.pathname);
  } catch { return false; }
}

let playSeq = 0;

async function playURL(original, title, line, resume, resolve) {
  stopMedia();
  const seq = playSeq;
  const video = $('#video');
  const position = resume ?? library.progress(playerCtx, title);
  playback = { title, line, src: original, resume: position, started: false, savedAt: 0, last: null };
  if (resolve) {
    setCopySource('');
    showStage('正在获取本集播放地址…', true);
    try { original = await resolve(); }
    catch (err) {
      if (seq === playSeq) showStage('获取地址失败：' + errText(err), false);
      return;
    }
    if (seq !== playSeq) return;
    playback.src = original;
  }
  setCopySource(original);
  // 换集必须清掉上一集的模糊背景，否则会残留上一个画面的残影
  const stageEl = video.closest('.stage');
  if (stageEl) { stageEl.classList.remove('pillarbox'); stageEl.style.removeProperty('--poster'); }
  // 控制条状态重置：进度归零、缩略图缓存作废（换了片子，旧帧全是错的）
  $('#pl-played').style.width = '0%';
  $('#pl-buf').style.width = '0%';
  $('#pl-dot').style.left = '0%';
  $('#pl-cur').textContent = '0:00';
  $('#pl-dur').textContent = '0:00';
  $('#pl-q-wrap').style.display = 'none';

  // 标题固定显示影片名，当前剧集名放副标题，避免"合全集"这种信息量低的覆盖片名
  const epName = title || '';
  if (playerTitle && epName && epName !== playerTitle) {
    $('#p-title').innerHTML = `${esc(playerTitle)} <span class="ep-name">· ${esc(epName)}</span>`;
  } else {
    $('#p-title').textContent = playerTitle || epName;
  }

  let parsed = null;
  if (isHlsUrl(original) && STATE.parses?.some(p => p.enabled)) {
    showRoute('解析中');
    showStage('正在解析播放地址…', true);
    try { parsed = await invoke('resolve_play_url', { url: original }); }
    catch { /* 接口不可用不影响原线路 */ }
    if (seq !== playSeq) return;
    if (!parsed?.url) {
      toast('解析未成功，正在使用原线路');
      loadMedia(original, null, '解析未返回可用地址');
      return;
    }
  }
  loadMedia(original, parsed);
}

function hlsNetworkReason(data) {
  const detail = data.details || '';
  const sn = data.frag?.sn;
  const part = /^key/i.test(detail) ? '解密密钥'
    : sn === 'initSegment' ? '视频初始化数据'
    : /^manifest|^level/i.test(detail) ? '播放清单'
    : Number.isInteger(sn) ? '视频分片（序号 ' + sn + '）' : '网络请求';
  const code = data.response?.code || data.networkDetails?.status;
  return part + (/timeout/i.test(detail) ? '超时' : '加载失败') + (code ? ' · HTTP ' + code : '');
}

// 每次挂载有独立序号；回退不重新调用解析接口，也不让旧事件影响新线路。
function loadMedia(original, parsed, fallbackReason = '') {
  showRoute(parsed ? '解析线路' : '原线路', fallbackReason);
  const seq = playSeq;
  const video = $('#video');
  const url = parsed?.url || original;
  const position = playback.resume;
  playback.manifest = parsed?.manifest;
  PL.srcURL = url;
  PL.warmed = false;
  thumbReset(url);
  showStage('正在加载…', true);

  function fail(reason = '媒体加载失败') {
    if (seq !== playSeq) return;
    const {title, line, src, started, last} = playback;
    const progress = started && Number.isFinite(video.duration) && video.duration > 0
      ? video.currentTime / video.duration : last ?? position;
    stopMedia();
    if (!parsed) {
      showRoute('原线路', reason);
      showStage('播放失败：' + reason + '，请重新选集或切换线路', false);
      return;
    }
    playback = {title, line, src, resume: progress, started: false, savedAt: 0, last: null};
    toast(reason + '，已切回原线路');
    loadMedia(original, null, reason);
  }

  // 只在本次挂载尚未起播时计时。首帧之后，预加载、拖动和恢复缓冲都不能重启计时器。
  // 播放中的真实致命错误仍由 video.onerror / Hls.ERROR 单独处理。
  const stall = parsed ? 5000 : 35000;
  const deadline = performance.now() + (parsed ? 30000 : 35000);
  let waitingTap = false;
  const starting = () => seq === playSeq && !playback.started && !waitingTap;
  function arm() {
    if (!starting()) return;
    clearTimeout(playback.startupTimer);
    const remaining = Math.max(0, deadline - performance.now());
    playback.startupTimer = setTimeout(() => {
      if (!starting()) return;
      fail(remaining <= stall ? '起播超时' : '解析线路连续 5 秒无进展');
    }, Math.min(stall, remaining));
  }
  const alive = () => { if (parsed) arm(); };
  arm();
  function start() {
    if (seq !== playSeq) return;
    video.play().catch(err => {
      if (seq !== playSeq) return;
      if (err.name === 'NotAllowedError') {
        waitingTap = true;
        clearTimeout(playback.startupTimer);
        showStage('点一下画面开始播放', false);
      } else if (err.name !== 'AbortError') fail();
    });
  }

  video.onloadedmetadata = () => {
    if (seq !== playSeq) return;
    if (position > 0 && position < 1 && Number.isFinite(video.duration) && video.duration > 0) {
      video.currentTime = position * video.duration;
      toast('已跳转到 ' + fmtTime(video.currentTime));
    }
  };
  video.oncanplay = () => {
    if (seq !== playSeq) return;
    alive();
    if (!$('#stage-msg').classList.contains('tappable')) hideStage();
    refreshPoster(video);
  };
  video.onwaiting = () => {
    if (seq === playSeq && video.readyState < 3 && !video.paused) showStage('缓冲中…', true);
  };
  video.onplaying = () => {
    if (seq !== playSeq) return;
    clearTimeout(playback.startupTimer);
    playback.startupTimer = null;
    playback.completed = false;
    hideStage();
    refreshPoster(video);
    if (!playback.started) {
      playback.started = true;
      saveProgress();
      // 主流下载优先；预加载期间不再另开一条流后台跳跃抓帧。
      if (!playback.track && !PL.warmed && PL.srcURL) { PL.warmed = true; thumbWarmup(); }
    }
  };
  video.onerror = () => {
    const reasons = {2: '网络连接中断', 3: '视频解码失败', 4: '媒体格式或地址不可用'};
    fail(reasons[video.error?.code]);
  };
  video.onpause = () => { if (seq === playSeq) saveProgress(video.ended); };
  video.onended = () => {
    if (seq !== playSeq || !playback.started || playback.completed) return;
    playback.completed = true;
    saveProgress(true);
    plShowCtrl(true);
    episodeControls.ended();
  };
  video.ontimeupdate = () => {
    if (seq !== playSeq) return;
    if (playback.started && performance.now() - playback.savedAt >= 10000) saveProgress();
    if (!video.paused && video.currentTime > 0) hideStage();
  };
  video.onresize = () => fitStage(video);

  const useHls = parsed ? !!parsed.manifest : isHlsUrl(url);
  if (!useHls || !window.Hls?.isSupported()) {
    video.src = url;
    start();
    return;
  }

  const track = playback.track = new SegTrack(video, position);
  // SegFast 后台会话收到字节就把进展喂给看门狗：分片很大、经代理下载慢时，
  // 首个分片完成前也可能已经下载了好几秒，不能被当成卡死切回原线路。
  track.onProgress = alive;
  track.onSupportRetry = alive;
  // hls.js 自带有限的分片和清单重试。fatal 表示这些重试已耗尽。
  try {
    const stream = hls = new window.Hls({
      ...playlistOptions(playback.manifest),
      // 只保留短解码缓冲；整集预载由后台独立调度。
      maxBufferLength: 30,
      maxMaxBufferLength: 60,
      enableWorker: true,
      lowLatencyMode: false,
      // 清单走原生通道；分片与 AES-128 密钥可在当前会话内补载。
      loader: segLoader(track),
    });
    stream.on(window.Hls.Events.MANIFEST_PARSED, () => {
      if (seq !== playSeq) return;
      plRefreshLevels();
      start();
    });
    stream.on(window.Hls.Events.LEVEL_LOADED, (_event,data) => {
      if (seq !== playSeq) return;
      plRefreshLevels();
      try { track.attach(data.details,data.level); }
      catch { track.release(); } // 不支持的清单保持常规播放。
    });
    stream.on(window.Hls.Events.ERROR, (_event, data) => {
      if (!data.fatal) return;
      const types = window.Hls.ErrorTypes;
      if (data.type === types.NETWORK_ERROR) fail('网络错误：' + hlsNetworkReason(data));
      else if (data.type === types.MEDIA_ERROR) fail('媒体处理失败');
      else fail();
    });
    // 分片真正下载/入缓冲才算「有进展」，用来给起播看门狗续命。
    for (const name of ['FRAG_LOADED', 'FRAG_BUFFERED']) {
      const ev = window.Hls.Events[name];
      if (ev) stream.on(ev, alive);
    }
    stream.loadSource(url);
    if (seq === playSeq) stream.attachMedia(video);
  } catch { fail(); }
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

// ---------- 在线更新（查询 GitHub 最新 Release） ----------
const UPDATE = {info:null, pending:null, error:'', checked:''};

function fmtUpdateSize(n) {
  if (!n) return '';
  return n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB';
}

function setUpdateBadge(info) {
  const badge = $('#upd-badge');
  if (!badge) return;
  const show = !!(info && info.has_update);
  badge.hidden = !show;
  if (show) {
    badge.textContent = '↑ ' + info.latest;
    badge.title = '发现新版本 ' + info.latest + '，点击到设置里更新';
  }
}

// 返回 {…更新信息} 或 {error}，不抛异常：启动时的静默检查不该打断任何流程。
function checkUpdate() {
  if (UPDATE.pending) return UPDATE.pending;
  if (['downloading','applying'].includes(updateJob?.phase)) return Promise.resolve(updateJob.info);
  UPDATE.error = '';
  UPDATE.pending = Promise.resolve().then(() => invoke('update_check')).then(info => {
    if (!info?.latest || !info.current) throw new Error('版本信息不完整');
    if (updateJob && (!info.has_update || info.latest !== updateJob.info.latest ||
        info.asset_url !== updateJob.info.asset_url || info.asset_md5 !== updateJob.info.asset_md5)) updateJob = null;
    UPDATE.info = info;
    UPDATE.checked = new Date().toLocaleString('zh-CN', {hour12:false});
    setUpdateBadge(info);
    return info;
  }).catch(e => {
    UPDATE.error = String(e).replace(/^Error: /, '');
    return {error:UPDATE.error};
  }).finally(() => {
    UPDATE.pending = null;
    $('#upd-box')?.refresh?.();
  });
  $('#upd-box')?.refresh?.();
  return UPDATE.pending;
}

// Keep the download independent of the lifetime of the settings page.
let updateJob = null;

function paintUpdateJob() {
  const job = updateJob;
  const host = $('#upd-progress');
  if (!job || !host) return;
  const busy = job.phase === 'downloading' || job.phase === 'applying';
  $('#upd-check').disabled = busy;
  $('#upd-go').disabled = job.phase !== 'failed';
  if (!host.firstElementChild) {
    host.innerHTML = '<div id="upd-state" role="status"></div><div class="upd-bar"><i id="upd-fill"></i></div>';
  }
  const line = $('#upd-state');
  line.className = 'upd-line' + (job.error ? ' bad' : job.phase === 'ready' ? ' ok' : '');
  line.textContent = job.error || job.message;
  $('#upd-fill').style.width = job.percent + '%';
  if (job.phase === 'ready' && !$('#upd-apply')) {
    host.insertAdjacentHTML('beforeend',
      '<div class="upd-actions"><button class="mini" id="upd-apply">立即重启并更新</button></div>');
    $('#upd-apply').onclick = () => applyUpdate(job);
  }
  if ($('#upd-apply')) $('#upd-apply').disabled = busy;
}

async function applyUpdate(job) {
  if (job !== updateJob || job.phase !== 'ready') return;
  Object.assign(job, {phase:'applying', message:'正在重启并更新…', error:''});
  paintUpdateJob();
  try {
    await invoke('update_apply', {path:job.path});
    setUpdateBadge(null);
    toast('正在重启以完成更新…');
  } catch (e) {
    Object.assign(job, {phase:'ready', error:'无法自动重启：' + errText(e)});
    paintUpdateJob();
  }
}

async function startUpdate(info) {
  if (updateJob && updateJob.phase !== 'failed') return;
  const job = updateJob = {info, phase:'downloading', percent:0, message:'正在连接下载源…'};
  paintUpdateJob();
  let polling = false;
  const timer = setInterval(async () => {
    if (polling) return;
    polling = true;
    try {
      const st = await invoke('update_download_state');
      if (job !== updateJob || job.phase !== 'downloading') return;
      const total = st.total || 0;
      job.percent = total ? Math.min(100, st.downloaded / total * 100) : 0;
      if (st.phase === 'verifying') job.message = '正在校验…';
      else if (st.phase === 'downloading') job.message = '正在下载 ' + fmtUpdateSize(st.downloaded)
        + (total ? ' / ' + fmtUpdateSize(total) : '');
      paintUpdateJob();
    } catch {} finally { polling = false; }
  }, 300);
  try {
    if (!info.asset_url) throw new Error('该版本没有可下载的 exe 附件');
    job.path = await invoke('update_download', {
      url:info.asset_url, name:info.asset_name, size:info.asset_size || 0, md5:info.asset_md5 || null,
    });
    Object.assign(job, {phase:'ready', percent:100, message:'下载并校验完成，请点击下方按钮重启并更新'});
  } catch (e) {
    Object.assign(job, {phase:'failed', percent:0, error:'下载失败：' + errText(e)});
  } finally {
    clearInterval(timer);
    paintUpdateJob();
  }
}

async function renderSettings() {
  const seq = viewSeq;
  $('#view').innerHTML = '<div class="empty">正在读取设置…</div>';
  await settingsTail;
  if (seq !== viewSeq) return;
  let s;
  try { s = await invoke('get_state'); }
  catch (err) {
    if (seq === viewSeq) $('#view').innerHTML = emptyHTML('设置读取失败：' + err);
    return;
  }
  if (seq !== viewSeq) return;
  function syncLists(snapshot) {
    STATE.sources = snapshot.sources;
    STATE.parses = snapshot.parses || [];
    sourceCount();
  }
  syncLists(s);
  const cfg = s.settings;
  // 界面上已移除「默认倍速 / 弹幕」，但后端字段保留着，
  // 保存时沿用原值，避免把用户已存的配置清成默认。
  const cfg0 = { speed: cfg.speed, danmu: cfg.danmu, volume: cfg.volume };
  $('#view').innerHTML = `<div class="page-title">设置</div>
    <div class="setting-group"><h3>界面</h3>
      <div class="setting-row"><label>字体缩放<span class="hint">1.0 为默认</span></label><input type="number" id="font" step="0.1" min="0.8" max="1.5" value="${cfg.font_scale}"></div>
      <div class="setting-row"><label>电视 / 盒子模式<span class="hint">放大焦点与字体</span></label><input type="checkbox" id="tv" ${cfg.tv_mode?'checked':''}></div>
    </div>
    <div class="setting-group"><h3>播放与记录</h3>
      <div class="setting-row"><label>自动播放下一集<span class="hint">倒计时期间可以取消或立即播放</span></label><input type="checkbox" id="auto-next" ${cfg.auto_next !== false?'checked':''}></div>
      <div class="setting-row"><label>连播等待时间<span class="hint">可填 0–600 秒，设为 0 时直接播放下一集</span></label>
        <div class="delay-field"><input type="number" id="auto-delay" min="0" max="600" step="1" required value="${cfg.auto_next_delay ?? 5}"><span>秒</span></div>
      </div>
      <div class="setting-row"><label>历史记录<span class="hint">每部影片只保留最近观看的剧集和进度</span></label><input type="checkbox" id="hist" ${cfg.history?'checked':''}></div>
    </div>
    <div class="setting-group"><h3>广告过滤</h3>
      <div class="setting-row"><label>开启过滤<span class="hint">按分类名称过滤</span></label><input type="checkbox" id="adf" ${cfg.ad_filter?'checked':''}></div>
      <div class="setting-row"><label>屏蔽分类<span class="hint">逗号分隔</span></label><input type="text" id="blk" value="${esc(cfg.block_classes.join(','))}"></div>
    </div>
    <div class="setting-group"><h3>视频源管理 <small style="color:var(--sub)" id="src-total">${s.sources.length} 个</small>
        <span style="margin-left:auto;display:flex;gap:8px">
          <button class="mini" id="imp-tvbox">导入 TVBox</button>
          <button class="mini" id="exp-tvbox">导出</button>
          <button class="mini" id="add-src">+ 新增</button>
          <button class="mini" id="bench">⚡ 测速</button>
        </span></h3>
      <div class="src-tools">
        <input type="text" id="src-filter" placeholder="筛选源名称 / 地址…">
        <label class="chk"><input type="checkbox" id="only-on"> 只看启用</label>
      </div>
      <div id="srcs" class="src-list"></div>
      <div id="health" class="diag"></div>
      <div id="src-hint" class="hint-line">拖动行可调整顺序 · 顺序即优先级</div>
    </div>

    <div class="setting-group"><h3>m3u8 解析接口 <small style="color:var(--sub)" id="parse-total"></small>
        <span style="margin-left:auto"><button class="mini" id="add-parse">+ 新增</button></span></h3>
      <div class="hint-line" style="margin-bottom:10px">
        用于把 m3u8 直链转成去广告地址。<b>只对 .m3u8 生效</b>，解析失败会自动回退原始地址，不影响播放。
        请自行填写解析接口，用 <code>{url}</code> 代表视频地址。
      </div>
      <div id="parses"></div>
    </div>

    <div class="setting-group"><h3>关于与更新</h3>
      <div class="setting-row"><label>当前版本<span class="hint" id="ver-now">读取中…</span></label>
        <button class="mini" id="upd-check">检查更新</button></div>
      <div class="setting-row"><label>启动时自动检查更新<span class="hint">只向 GitHub 查询版本号与说明，不上传本地数据</span></label>
        <input type="checkbox" id="upd-auto" ${cfg.update_auto !== false ? 'checked' : ''}></div>
      <div id="upd-status" role="status" class="hint"></div><div id="upd-box" class="upd-box" hidden></div>
    </div>
    <div class="setting-group"><h3>缓存</h3>
      <div class="setting-row"><label>封面图缓存<span class="hint" id="imgc">读取中…</span></label>
        <button id="clr-img" style="padding:8px 16px;border:1px solid var(--line);border-radius:8px;background:var(--card)">清空</button></div>
      <div class="setting-row"><label>列表 / 详情缓存<span class="hint">5 分钟自动过期</span></label>
        <button id="clr-list" style="padding:8px 16px;border:1px solid var(--line);border-radius:8px;background:var(--card)">立即刷新</button></div>
      <div class="setting-row"><label>视频临时文件<span class="hint" id="segsz">读取中…</span></label>
        <button id="clr-seg" style="padding:8px 16px;border:1px solid var(--line);border-radius:8px;background:var(--card)">清除</button></div>
    </div>
    <button id="save" style="padding:12px 32px;border:0;border-radius:10px;background:var(--accent);color:#fff;font-weight:700">保存设置</button>`;

  const index = document.createElement('aside');
  index.className = 'settings-index';
  index.setAttribute('aria-label','设置目录');
  for (const group of $$('#view .setting-group')) {
    const jump = document.createElement('button');
    jump.textContent = $('h3', group).firstChild.textContent.trim();
    jump.onclick = () => {
      group.scrollIntoView({block:'start'});
      $('h3',group).tabIndex = -1;
      $('h3',group).focus({preventScroll:true});
    };
    index.append(jump);
  }
  index.append($('#save'));
  $('#view .page-title').after(index);

  // 缓存统计与清理
  (async () => {
    try {
      const [n, bytes] = await invoke('imgcache_stats');
      if (seq !== viewSeq) return;
      $('#imgc').textContent = `${n} 张 · ${(bytes/1048576).toFixed(1)} MB`;
    } catch { if (seq === viewSeq) $('#imgc').textContent = '不可用'; }
  })();

  // 源健康度：把「成功/失败次数、最近延迟、是否熔断」摊开
  (async () => {
    try {
      if (!s.sources.length) return;
      const h = await invoke('source_health');
      if (seq !== viewSeq || !h.length) return;
      $('#health').innerHTML = `<div style="font-size:12px;color:var(--sub);margin-bottom:8px">
          源健康度（连续失败 3 次熔断 5 分钟）</div>
        ${h.map(x => `<div class="diag-row">
          <span class="dot ${x.last_ms >= 0 ? 'ok' : 'bad'}"></span>
          <b>${esc(x.name)}</b>
          <span class="diag-msg">成功 ${x.ok} · 失败 ${x.fail}${x.last_ms >= 0 ? ' · ' + x.last_ms + 'ms' : ''}${x.last_error ? ' · ' + esc(x.last_error) : ''}</span>
          ${x.tripped ? '<span class="diag-tag">已熔断</span>' : ''}
        </div>`).join('')}`;
    } catch {}
  })();
  $('#clr-img').onclick = async () => {
    try {
      await invoke('imgcache_clear');
      coverCache.clear();
      if (seq !== viewSeq) return;
      $('#imgc').textContent = '0 张 · 0.0 MB';
      toast('封面缓存已清空');
    } catch (err) { if (seq === viewSeq) toast('清除失败：' + err); }
  };
  $('#clr-list').onclick = async () => {
    try {
      await invoke('clear_caches');
      if (seq === viewSeq) toast('列表缓存已刷新');
    } catch (err) { if (seq === viewSeq) toast('刷新失败：' + err); }
  };

  // 视频落地文件：当前集播完即弃，残留只可能来自崩溃或异常退出。
  // 展示占用是为了让用户知道「清理能腾出多少」，而不是暗示它在积累。
  (async () => {
    try {
      const [bytes, files] = await invoke('seg_usage');
      if (seq !== viewSeq) return;
      $('#segsz').textContent = files
        ? `${segFmtBytes(bytes)} · ${files} 个文件`
        : '无残留';
    } catch { if (seq === viewSeq) $('#segsz').textContent = '不可用'; }
  })();
  $('#clr-seg').onclick = async () => {
    try {
      const [bytes, files] = await invoke('seg_purge');
      const [left, count] = await invoke('seg_usage');
      if (seq !== viewSeq) return;
      $('#segsz').textContent = count ? segFmtBytes(left)+' · '+count+' 个文件' : '无残留';
      toast(files ? `已清除 ${segFmtBytes(bytes)}（${files} 个文件）` : '没有需要清除的文件');
    } catch (e) { toast('清除失败：' + e); }
  };

  // 关于与更新：版本号 + 手动检查 + 下载/重启
  (async () => {
    try {
      const v = await invoke('version');
      if (seq === viewSeq && $('#ver-now')) $('#ver-now').textContent = 'UZ Lite ' + v;
    } catch { if (seq === viewSeq && $('#ver-now')) $('#ver-now').textContent = '未知'; }
  })();
  const updBox = $('#upd-box');
  const updRender = (info) => {
    if (!updBox) return;
    updBox.hidden = false;
    if (info.error) {
      updBox.innerHTML = `<div class="upd-line bad">检查失败：${esc(info.error)}</div>`;
      return;
    }
    if (!info.has_update) {
      updBox.innerHTML = `<div class="upd-line ok">${info.current === info.latest ? '已是最新版本' : '本地版本不低于发布版，无需更新'}（当前 ${esc(info.current)}，GitHub 最新 ${esc(info.latest)}）</div>`;
      return;
    }
    const when = info.published_at ? String(info.published_at).slice(0, 10) : '';
    updBox.innerHTML = `<div class="upd-line">发现新版本 <b>${esc(info.latest)}</b>，当前 ${esc(info.current)}${when ? ' · ' + esc(when) : ''}</div>
      <pre class="upd-notes">${esc(info.notes || '（该版本未附说明）')}</pre>
      <div class="upd-actions"><button class="mini" id="upd-go">下载并更新</button>
        <span class="hint">${fmtUpdateSize(info.asset_size)}</span></div><div id="upd-progress"></div>`;
    const go = $('#upd-go');
    if (!info.asset_url) {
      go.replaceWith('暂未提供 Windows 安装包，请稍后再检查');
      return;
    }
    go.onclick = () => startUpdate(info);
    paintUpdateJob();
  };
  const check = $('#upd-check');
  check.onclick = checkUpdate;
  updBox.refresh = () => {
    const pending = !!UPDATE.pending;
    check.disabled = pending;
    check.textContent = pending ? '检查中…' : UPDATE.error ? '重新检查' : '检查更新';
    $('#upd-status').textContent = pending ? '正在查询 GitHub 发布版本…' :
      UPDATE.checked ? '上次检查成功：' + UPDATE.checked : '';
    updBox.hidden = true;
    updBox.replaceChildren();
    if (pending) return;
    if (updateJob) updRender(updateJob.info);
    else if (UPDATE.error) updRender({error:UPDATE.error});
    else if (UPDATE.info) updRender(UPDATE.info);
    if (UPDATE.error && updateJob) {
      updBox.insertAdjacentHTML('afterbegin', '<div class="upd-line bad">检查失败：' + esc(UPDATE.error) + '</div>');
    }
  };
  updBox.refresh();


  // Each preference is independent of the source lists. Preserve newer volume changes.
  let revision = 0;
  const delay = $('#auto-delay');
  const savePreferences = () => {
    if (!delay.validity.valid) {
      delay.value = STATE.settings.auto_next_delay ?? 5;
      toast('请输入 0 到 600 之间的整数秒数');
      return;
    }
    const font = $('#font');
    if (!font.value || !font.validity.valid) {
      font.value = STATE.settings.font_scale;
      toast('字体缩放应在 0.8 到 1.5 之间');
      return;
    }
    const prefs = {
      speed: cfg0.speed, danmu: cfg0.danmu, ad_filter: $('#adf').checked,
      auto_next: $('#auto-next').checked, auto_next_delay: delay.valueAsNumber,
      history: $('#hist').checked, tv_mode: $('#tv').checked, font_scale: +font.value,
      block_classes: $('#blk').value.split(/[,，]/).map(x => x.trim()).filter(Boolean),
      update_auto: $('#upd-auto').checked,
    };
    const ticket = ++revision;
    return writeSettings(async () => {
      const settings = { ...prefs, volume: STATE.settings.volume };
      await invoke('set_settings', { s: settings });
      STATE.settings = settings;
      document.documentElement.style.setProperty('--hs', settings.tv_mode ? 1.2 : settings.font_scale);
      if (seq === viewSeq && ticket === revision) toast('设置已保存');
    }).catch(e => {
      if (seq !== viewSeq || ticket !== revision) return;
      const saved = STATE.settings;
      for (const [selector, key] of [['#hist','history'],['#tv','tv_mode'],['#adf','ad_filter'],['#auto-next','auto_next'],['#upd-auto','update_auto']]) {
        if ($(selector).checked === prefs[key]) $(selector).checked = saved[key] ?? (key === 'auto_next');
      }
      if (delay.valueAsNumber === prefs.auto_next_delay) delay.value = saved.auto_next_delay ?? 5;
      if (font.valueAsNumber === prefs.font_scale) font.value = saved.font_scale;
      const blocked = $('#blk');
      if (blocked.value.split(/[,，]/).map(x=>x.trim()).filter(Boolean).join(',') === prefs.block_classes.join(',')) {
        blocked.value = saved.block_classes.join(',');
      }
      toast('设置未保存：' + e);
    });
  };
  $$('.setting-row input').forEach(el => {
    el.onchange = savePreferences;
    const label = el.closest('.setting-row').querySelector('label');
    if (label) label.htmlFor = el.id;
  });
  $('#save').onclick = savePreferences;

  // 并发测速：走 bench 命令，一次把所有源的延迟拿回来
  $('#bench').onclick = async () => {
    $('#bench').textContent = '测速中…';
    $('#bench').disabled = true;
    try {
      const res = await invoke('bench');
      if (seq !== viewSeq) return;
      res.forEach(([name, ms]) => {
        const i = srcList.findIndex(x => x.name === name);
        if (i < 0) return;
        const el = $(`#lat-${i}`);
        if (!el) return;
        el.textContent = ms < 0 ? '失败' : ms + 'ms';
        el.style.color = ms < 0 ? '#ff5c5c' : (ms < 800 ? '#3fb950' : '#d29922');
      });
    } catch (err) {
      if (seq === viewSeq) toast('测速失败：' + err);
    } finally {
      if (seq !== viewSeq) return;
      $('#bench').textContent = '⚡ 测速';
      $('#bench').disabled = false;
    }
  };

  // ---------- 源管理 ----------
  // 任何对源的改动都必须立即写盘。
  // 之前只有点「保存设置」才落库，导致删除/勾选/编辑后切页面全部回滚，
  // 用户以为删除功能是坏的。
  // 持久化期间冻结这两组操作，防止连点删除使用已经偏移的行号。
  const groups = ['#srcs','#parses'].map(id => $(id).closest('.setting-group'));
  async function writeLists(job) {
    if (groups[0].inert) throw new Error('正在保存，请稍候');
    groups.forEach(group => { group.inert = true; });
    try { return await writeSettings(job); }
    finally { groups.forEach(group => { group.inert = false; }); }
  }

  async function commitSources(next) {
    const sources = next.map((x,weight) => ({...x,weight}));
    await writeLists(() => invoke('set_sources', {sources}));
    STATE.sources = sources;
    srcList = sources.map(x => ({...x}));
    sourceCount();
    if (seq === viewSeq) renderSrcList();
  }

  async function persistSources() {
    try { await commitSources(srcList); return true; }
    catch (err) {
      srcList = STATE.sources.map(x => ({...x}));
      if (seq === viewSeq) renderSrcList();
      toast('保存失败：' + err);
      return false;
    }
  }

  async function persistParses() {
    const parses = parseList.map(x => ({ ...x }));
    try {
      await writeLists(() => invoke('set_parses', { parses }));
      STATE.parses = parses;
      return true;
    } catch (err) {
      parseList = STATE.parses.map(x => ({...x}));
      if (seq === viewSeq) renderParseList();
      toast('保存失败：' + err);
      return false;
    }
  }
  let srcList = s.sources.map(x => ({ ...x }));
  let parseList = (s.parses || []).map(x => ({ ...x }));
  let srcFilter = '';
  let onlyOn = false;

  function renderSrcList() {
    if (seq !== viewSeq) return;
    const box = $('#srcs');
    if (!box) return;
    const kw = srcFilter.trim().toLowerCase();
    const shown = srcList.filter(x => {
      if (onlyOn && !x.enabled) return false;
      if (!kw) return true;
      return (x.name + ' ' + (x.label || '') + ' ' + x.api).toLowerCase().includes(kw);
    });
    $('#src-total').textContent = srcList.length + ' 个';
    $('#bench').hidden = !srcList.length;
    $('#src-hint').hidden = !srcList.length;
    if (!shown.length) {
      box.innerHTML = `<div class="empty" style="padding:26px">${srcList.length ? '没有匹配的源' : '暂无视频源。请点击「新增」或导入自己的 TVBox 配置。'}</div>`;
      return;
    }
    box.innerHTML = shown.map(x => {
      const i = srcList.indexOf(x);
      const disp = x.label || x.name;
      return `<div class="src-item" draggable="true" data-idx="${i}">
        <span class="drag">⋮⋮</span>
        <input type="checkbox" data-en="${i}" ${x.enabled ? 'checked' : ''}>
        <div class="src-main">
          <div class="src-title">${esc(disp)}<span class="source-format">${HG.matches(x.api) ? 'HG' : x.format === 'xml' ? 'XML' : x.format === 'json' ? 'JSON' : '自动'}</span>${x.group ? `<span class="grp">${esc(x.group)}</span>` : ''}</div>
          <div class="src-url" title="${esc(x.api)}">${esc(x.api)}</div>
        </div>
        <span class="lat" id="lat-${i}">—</span>
        <button class="mini" data-test="${i}" title="测速">测</button>
        <button class="mini" data-edit="${i}" title="编辑">改</button>
        <button class="rm" data-rm="${i}" title="删除">✕</button>
      </div>`;
    }).join('');
    bindSrcRows();
  }

  function bindSrcRows() {
    $$('#srcs [data-en]').forEach(cb => cb.onchange = () => {
      srcList[+cb.dataset.en].enabled = cb.checked;
      // 勾选也要立即落库，否则切页面就回滚（和删除同一个坑）
      persistSources();
    });
    $$('#srcs [data-rm]').forEach(b => b.onclick = async () => {
      if (groups[0].inert || !b.isConnected) return;
      const i = +b.dataset.rm;
      const nm = srcList[i].label || srcList[i].name;
      if (!confirm(`删除源「${nm}」？`)) return;
      srcList.splice(i, 1);
      // 关键：必须立刻写盘。之前只改内存数组，切页面 get_state 又把旧数据读回来，
      // 看起来像"根本没做删除动作"。
      if (!await persistSources()) return;
      toast(`已删除「${nm}」`);
    });
    $$('#srcs [data-edit]').forEach(b => b.onclick = () => {
      const i = +b.dataset.edit;
      sourceEditor(srcList[i], srcList, next => commitSources(srcList.with(i, next)));
    });
    $$('#srcs [data-test]').forEach(b => b.onclick = async () => {
      const i = +b.dataset.test;
      const el = $(`#lat-${i}`);
      const x = srcList[i];
      el.textContent = '测试中…';
      el.style.color = 'var(--sub)';
      try {
        const [ok, ms, , msg] = await invoke('test_source', { sourceName: x.name });
        el.textContent = ok ? `${ms}ms · ${msg}` : msg;
        el.title = el.textContent;
        el.style.color = ok ? (ms < 1200 ? '#3fb950' : '#d29922') : '#ff5c5c';
      } catch (e) {
        el.textContent = '失败';
        el.style.color = '#ff5c5c';
      }
    });

    // 拖拽排序
    let dragIdx = null;
    $$('#srcs .src-item').forEach(row => {
      row.ondragstart = e => {
        dragIdx = +row.dataset.idx;
        row.classList.add('dragging');
        e.dataTransfer.effectAllowed = 'move';
      };
      row.ondragend = () => { row.classList.remove('dragging'); dragIdx = null; };
      row.ondragover = e => { e.preventDefault(); row.classList.add('over'); };
      row.ondragleave = () => row.classList.remove('over');
      row.ondrop = e => {
        e.preventDefault();
        row.classList.remove('over');
        const to = +row.dataset.idx;
        if (dragIdx === null || dragIdx === to) return;
        const [m] = srcList.splice(dragIdx, 1);
        srcList.splice(to, 0, m);
        // 顺序即优先级，拖完立刻落库，否则切页面顺序会回滚
        persistSources();
        renderSrcList();
      };
    });
  }

  function renderParseList() {
    if (seq !== viewSeq) return;
    const box = $('#parses');
    if (!box) return;
    if (!parseList.length) {
      box.innerHTML = `<div class="empty" style="padding:22px">还没有解析接口，播放将直接使用原始地址</div>`;
      $('#parse-total').textContent = '0 个';
      return;
    }
    box.innerHTML = parseList.map((p, i) => `<div class="src-item parse-item">
      <input type="checkbox" data-pen="${i}" ${p.enabled ? 'checked' : ''}>
      <div class="src-main">
        <div class="src-title">${esc(p.name || '未命名')}</div>
        <div class="src-url" title="${esc(p.template)}">${esc(p.template)}</div>
      </div>
      <button class="mini" data-ptest="${i}" title="用样例地址测试">测</button>
      <button class="mini" data-pedit="${i}" title="编辑">改</button>
      <button class="rm" data-prm="${i}" title="删除">✕</button>
    </div>`).join('');
    $('#parse-total').textContent = `${parseList.length} 个`;
    $$('#parses [data-pen]').forEach(cb => cb.onchange = () => {
      parseList[+cb.dataset.pen].enabled = cb.checked;
      persistParses();
    });
    $$('#parses [data-prm]').forEach(b => b.onclick = async () => {
      if (groups[0].inert || !b.isConnected) return;
      const i = +b.dataset.prm;
      const nm = parseList[i].name;
      if (!confirm(`删除解析接口「${nm}」？`)) return;
      parseList.splice(i, 1);
      if (!await persistParses()) return;
      renderParseList();
      toast(`已删除「${nm}」`);
    });
    $$('#parses [data-pedit]').forEach(b => b.onclick = async () => {
      const i = +b.dataset.pedit;
      const p = parseList[i];
      const name = prompt('接口名称：', p.name);
      if (name === null) return;
      const tpl = prompt('URL 模板（用 {url} 占位）：', p.template);
      if (tpl === null) return;
      if (!tpl.includes('{url}')) { toast('模板必须包含 {url} 占位符'); return; }
      parseList[i] = { ...p, name: name.trim() || '未命名', template: tpl.trim() };
      if (!await persistParses()) return;
      renderParseList();
      toast('已更新');
    });
    $$('#parses [data-ptest]').forEach(b => b.onclick = async () => {
      const i = +b.dataset.ptest;
      const p = parseList[i];
      const sample = prompt('输入自己的 m3u8 地址用于测试：')?.trim();
      if (!sample) return;
      toast('测试中…');
      try {
        const r = await invoke('test_parse', { template: p.template, url: sample });
        alert(`「${p.name}」\n\n${r}`);
      } catch (e) { alert('测试失败：' + e); }
    });
  }

  renderSrcList();
  renderParseList();

  $('#src-filter').oninput = e => { srcFilter = e.target.value; renderSrcList(); };
  $('#only-on').onchange = e => { onlyOn = e.target.checked; renderSrcList(); };

  $('#add-src').onclick = () => sourceEditor(null, srcList, next => commitSources([...srcList, next]));

  $('#add-parse').onclick = async () => {
    const name = prompt('接口名称：', '去广告');
    if (name === null) return;
    const tpl = prompt('URL 模板（用 {url} 占位）：');
    if (!tpl) return;
    if (!tpl.includes('{url}')) { toast('模板必须包含 {url}'); return; }
    parseList.push({ name: name.trim() || '未命名', template: tpl.trim(), enabled: true, weight: parseList.length });
    if (!await persistParses()) return;
    renderParseList();
    toast('已新增');
  };

  // 导入 TVBox：优先用文件选择，拿不到就退回粘贴
  $('#imp-tvbox').onclick = () => {
    const inp = document.createElement('input');
    inp.type = 'file';
    inp.accept = '.json,.txt,application/json';
    inp.onchange = async () => {
      const f = inp.files && inp.files[0];
      if (!f) return;
      try {
        const text = await f.text();
        if (seq === viewSeq) await doImport(text, f.name);
      } catch (err) { toast('读取文件失败：' + err); }
    };
    inp.click();

  };

  async function doImport(text, from) {
    try {
      const rep = await writeLists(async () => {
        const report = await invoke('import_tvbox', {text});
        // 导入已写盘；列表刷新前不能再用旧下标保存，否则会覆盖刚导入的源。
        try { syncLists(await invoke('get_state')); }
        catch (err) {
          if (seq === viewSeq) {
            toast('导入已保存，刷新失败，正在重新读取：' + err);
            void renderSettings();
          }
          return null;
        }
        return report;
      });
      if (!rep || seq !== viewSeq) return;
      srcList = STATE.sources.map(x => ({ ...x }));
      parseList = STATE.parses.map(x => ({ ...x }));
      renderSrcList();
      renderParseList();
      const lines = [`新增 ${rep.added} 个源，跳过 ${rep.skipped} 个`,
        rep.parses_added ? `，导入 ${rep.parses_added} 个解析接口` : ''];
      let msg = lines.join('') + (from ? `\n来源：${from}` : '');
      if (rep.messages && rep.messages.length) {
        msg += '\n\n' + rep.messages.slice(0, 10).join('\n');
        if (rep.messages.length > 10) msg += `\n…还有 ${rep.messages.length - 10} 条`;
      }
      alert(msg);
    } catch (e) {
      if (seq === viewSeq) alert('导入失败：' + e);
    }
  }

  // 导出：写到剪贴板 + 提供下载
  $('#exp-tvbox').onclick = async () => {
    try {
      const json = await invoke('export_tvbox');
      const blob = new Blob([json], { type: 'application/json' });
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = 'uzlite-tvbox-' + new Date().toISOString().slice(0, 10) + '.json';
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 3000);
      try { await navigator.clipboard.writeText(json); toast('已导出并复制到剪贴板'); }
      catch { toast('已导出文件'); }
    } catch (e) { alert('导出失败：' + e); }
  };
}

function nav(v) {
  ++viewSeq;
  ++catalogSeq;
  detailItem = null;
  currentView = v;
  $('#content-scroll').scrollTo(0, 0);
  $$('nav button').forEach(b => {
    b.classList.toggle('active', b.dataset.nav === v);
    if (b.dataset.nav === v) b.setAttribute('aria-current','page');
    else b.removeAttribute('aria-current');
  });
  return ({home:renderHome, cat:renderCat, search:renderSearch, history:renderHistory, fav:renderFav, settings:renderSettings})[v]();
}

// ---------- 初始化 ----------
$$('nav button, .brand').forEach(b => b.onclick = () => nav(b.dataset.nav));
$('#src-count').onclick = openSources;
$('#upd-badge').onclick = async () => {
  await nav('settings');
  $('#upd-check')?.closest('.setting-group')?.scrollIntoView({block:'center'});
};

// 关闭播放器：停播 + 销毁 hls + 保存进度
function closePlayer() {
  plEndDrag();
  ++playerSeq;
  episodeControls.clear();
  stopMedia();
  setCopySource('');
  playerCtx = null;
  $('#p-line').onchange = null;
  $('#p-reload').onclick = null;
  $('#p-reload').disabled = false;
  PL.el.classList.remove('webfs');
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  plHidePop();
  plCloseCtx();
  $('#player').classList.add('hidden');
  $('#app').inert = false;
  hideStage();
  const vol = $('#video').volume;
  if (vol > 0 && vol !== STATE.settings.volume) {
    writeSettings(async () => {
      await invoke('set_volume', {volume: vol});
      STATE.settings.volume = vol;
    })
      .catch(err => toast('音量保存失败：' + err));
  }
  const focus = returnFocus;
  library.ready().then(() => {
    if (playerCtx) return;
    if (currentView === 'history') renderHistory();
    if (currentView === 'detail') refreshResume();
    if (currentView === 'home') renderContinue();
    if (focus?.isConnected) focus.focus({ preventScroll:true });
  });
}

$('#p-back').onclick = closePlayer;
// 遮罩上的"点一下开始播放"必须真的能点（autoplay 被拒时用户唯一出路）
$('#stage-msg').onclick = () => {
  if (!$('#stage-msg').classList.contains('tappable')) return;
  const v = $('#video');
  const seq = playSeq;
  v.play().then(() => { if (seq === playSeq) hideStage(); }).catch(err => {
    if (seq === playSeq) showStage('播放失败：' + (err.message || err.name), false);
  });
};
// ESC 也能退出播放器（全屏观看时的自然操作）
// 完整快捷键：空格播放/暂停 · ←→ 5秒 · ↑↓ 音量 · J/L 10秒 · F 全屏
//            W 网页全屏 · M 静音 · P 画中画 · 0-9 跳进度 · 双击画面全屏
document.addEventListener('keydown', e => {
  const playerOpen = !$('#player').classList.contains('hidden');
  if (!playerOpen) {
    const card = e.target.closest('.card[role=button]');
    if (card && (e.key === 'Enter' || e.key === ' ')) {
      e.preventDefault();
      card.click();
    } else if (e.key === 'Escape' && currentView === 'detail') {
      $('#detail-back')?.click();
    } else if (card && e.key.startsWith('Arrow')) {
      const cards = $$('.card[role=button]', card.parentElement);
      const columns = getComputedStyle(card.parentElement).gridTemplateColumns.split(' ').length;
      const offset = {ArrowUp:-columns, ArrowDown:columns, ArrowLeft:-1, ArrowRight:1}[e.key];
      e.preventDefault();
      cards[cards.indexOf(card)+offset]?.focus();
    }
    return;
  }
  // 输入控件里的按键一律不拦（否则无法在搜索框里按空格）
  const tag = (e.target.tagName || '').toUpperCase();
  if (e.key !== 'Escape' && ['INPUT','TEXTAREA','SELECT'].includes(tag)) return;
  const v = $('#video');

  if (e.key === 'Escape') {
    if (episodeControls.cancel()) { e.preventDefault(); return; }
    // 全屏时先退全屏，不退播放器（否则全屏状态会卡住）
    if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); return; }
    if ($('#pl-ctx').classList.contains('show')) { plCloseCtx(); return; }
    if (PL.el.classList.contains('webfs')) { PL.el.classList.remove('webfs'); return; }
    closePlayer();
    return;
  }
  if (e.ctrlKey || e.altKey || e.metaKey || e.isComposing) return;
  if (e.key === '[' || e.key === ']') {
    e.preventDefault();
    if (!e.repeat) episodeControls.step(e.key === '[' ? -1 : 1);
    return;
  }
  if (e.key === ' ' || e.code === 'Space') {
    if (e.target.closest('#up-next, #pl-auto, #pl-next, #pl-prev')) return;
    e.preventDefault();
    v.paused ? v.play().catch(() => {}) : v.pause();
    return;
  }
  const step = (n) => {
    if (!Number.isFinite(v.duration) || v.duration <= 0) return;
    v.currentTime = Math.max(0, Math.min(v.duration, v.currentTime + n));
    plShowCtrl(true);
    toast(`${n > 0 ? '快进' : '快退'} ${Math.abs(n)} 秒`);
  };
  switch (e.key) {
    case 'ArrowLeft': e.preventDefault(); step(-5); break;
    case 'ArrowRight': e.preventDefault(); step(5); break;
    case 'j': case 'J': step(-10); break;
    case 'l': case 'L': step(10); break;
    case 'ArrowUp':
      e.preventDefault();
      v.volume = Math.min(1, v.volume + 0.1); v.muted = false; plUpdateVol();
      toast(`音量 ${Math.round(v.volume * 100)}%`); break;
    case 'ArrowDown':
      e.preventDefault();
      v.volume = Math.max(0, v.volume - 0.1); plUpdateVol();
      toast(`音量 ${Math.round(v.volume * 100)}%`); break;
    case 'f': case 'F': plToggleFullscreen(); break;
    case 'w': case 'W': $('#pl-webfs').click(); break;
    case 'm': case 'M': toggleMute(); break;
    case 'p': case 'P': $('#pl-pip').click(); break;
    default:
      // 数字键 0-9 按百分比跳转（0 = 开头，9 = 90%）
      if (/^[0-9]$/.test(e.key) && Number.isFinite(v.duration) && v.duration > 0) {
        v.currentTime = v.duration * (+e.key / 10);
        toast(`跳到 ${e.key}0%`);
      }
  }
});

// 剧集栏收起 / 展开（看片时腾出画面高度）
$('#ep-toggle').onclick = () => {
  epUserToggled = true;
  const eps = $('#episodes');
  const collapsed = eps.classList.toggle('collapsed');
  $('#ep-toggle').textContent = collapsed ? '展开' : '收起';
};

// 倍速统一由底部控制条的 #pl-speed-pop 管理（旧顶栏那排已移除）

window.addEventListener('pagehide', () => {
  episodeControls?.cancel();
  saveProgress();
  playback?.track?.stop();
});
document.addEventListener('visibilitychange', () => { if (document.hidden) saveProgress(); });

(async () => {
  STATE = await invoke('get_state');
  library = createLibrary(STATE, invoke, toast);
  invoke('storage_error').then(error => {
    if (error) {
      const alert = document.createElement('div');
      alert.className = 'storage-warning';
      alert.setAttribute('role','alert');
      alert.textContent = error;
      $('#topbar').after(alert);
    }
  }).catch(() => {});
  document.documentElement.style.setProperty('--hs', STATE.settings.tv_mode ? 1.2 : STATE.settings.font_scale);
  sourceCount();
  // 播放器控制层必须在任何播放动作之前就绪（playURL 里会用到 PL.video）
  plInit();
  // 恢复上次的音量/倍速（存在 settings 里，跨会话生效）
  try {
    const v = $('#video');
    // volume=0 是老版本静音时误存的脏数据，读到时重置成满音量，
    // 否则用户打开软件永远没声音还找不到原因。
    const savedVol = (typeof STATE.settings.volume === 'number' && STATE.settings.volume > 0)
      ? STATE.settings.volume : 1;
    v.volume = savedVol;
    // 倍速不再从设置里读：界面上已移除「默认倍速」，
    // 每次播放统一从 1x 开始，用户要看快/慢自己在播放器里调（当次有效）。
    plUpdateVol();
  } catch {}
  nav('home');
  // 启动时的静默检查：只在顶栏挂一个「↑ 版本号」按钮，不弹窗、不打断首页加载。
  if (STATE.settings.update_auto !== false) checkUpdate();
})();
