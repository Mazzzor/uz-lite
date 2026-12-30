// 导航、全局快捷键与启动初始化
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
    } else if (e.key === 'Escape' && currentView === 'cat' && !e.target.closest('dialog')) {
      if (catMode === 'search') { e.preventDefault(); void exitCatSearch(); }
      else if ($('#cat-kw') && $('#cat-kw').value) { e.preventDefault(); $('#cat-kw').value = ''; updateCatClear(); }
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
  invoke('storage_status').then(status => {
    const error = status && status.error;
    if (!error) return;
    const alert = document.createElement('div');
    alert.className = 'storage-warning';
    alert.setAttribute('role','alert');
    const message = document.createElement('span');
    message.textContent = error;
    alert.append(message);
    if (status.has_backup) {
      const when = status.backup_mtime_ms ? new Date(status.backup_mtime_ms).toLocaleString() : '';
      const info = document.createElement('span');
      info.textContent = when ? ` 可用备份：${when} ` : ' 有可用备份 ';
      const btn = document.createElement('button');
      btn.id = 'restore-backup';
      btn.type = 'button';
      btn.textContent = '从备份恢复';
      btn.onclick = async () => {
        if (!confirm('将从 state.json.bak 恢复个人数据，当前损坏的 state.json 会保留为 state.json.corrupt-毫秒 副本。继续？')) return;
        btn.disabled = true;
        try {
          await invoke('restore_backup');
          toast('已从备份恢复，正在重新加载…');
          location.reload();
        } catch (e) {
          btn.disabled = false;
          toast('恢复失败：' + e);
        }
      };
      alert.append(info, btn);
    }
    $('#topbar').after(alert);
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
