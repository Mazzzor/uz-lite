// 首页与空源诊断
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
