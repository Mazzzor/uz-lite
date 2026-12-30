// 播放器生命周期与媒体控制
// 播放器全局状态
let playerCtx = null;
let playerTitle = '';
let playerSeq = 0;
let playback = null;
// 当前集原始播放地址。与 playback 分开保存：线路加载中/解析中/失败回退时 playback 会被重建或清空，
// 但「复制链接」仍应拿到用户刚点的那一集的地址。
let playerSrc = '';
let episodeControls;
let returnFocus = null;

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
