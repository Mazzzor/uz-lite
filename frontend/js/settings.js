// 设置页：界面/播放/源/解析/TVBox/数据与备份/缓存/更新面板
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
          <button class="mini" id="adapt-all">一键适配</button>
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
    <div class="setting-group"><h3>数据与备份</h3>
      <div class="setting-row"><label>数据目录<span class="hint">个人数据保存在此目录</span></label>
        <code id="data-dir" class="data-dir">读取中…</code></div>
      <div class="setting-row"><label>个人片库备份<span class="hint">包含视频源、解析接口、收藏、历史与设置</span></label>
        <span class="backup-actions"><button class="mini" id="exp-lib">导出个人数据</button><button class="mini" id="imp-lib">导入个人数据</button></span></div>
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
  // 数据目录：显示实际保存 state.json 的位置，可选中复制
  (async () => {
    try {
      const st = await invoke('storage_status');
      if (seq !== viewSeq) return;
      const el = $('#data-dir');
      if (el) el.textContent = (st && st.data_dir) || '未知';
    } catch { if (seq === viewSeq) { const el = $('#data-dir'); if (el) el.textContent = '不可用'; } }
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
    $('#adapt-all').hidden = !srcList.length;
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
        <button class="mini" data-fit="${i}" title="智能适配接口后缀">配</button>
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
    $$('#srcs [data-fit]').forEach(b => b.onclick = async () => {
      if (groups[0].inert || b.disabled) return;
      const x = srcList[+b.dataset.fit];
      if (!x) return;
      b.disabled = true;
      const old = b.textContent;
      b.textContent = '…';
      try {
        const rep = await invoke('adapt_source', { sourceName: x.name });
        if (seq !== viewSeq) return;
        applyAdaptReport(x.name, rep);
        renderSrcList();
        sourceCount();
        toast(adaptToast(x.name, rep));
      } catch (err) {
        if (seq === viewSeq) { b.disabled = false; b.textContent = old; toast('适配失败：' + errText(err)); }
      }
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

  const applyAdaptReport = (name, rep) => {
    if (!rep) return;
    for (const list of [srcList, STATE.sources]) {
      const item = list.find(s => s.name === name);
      if (item && rep.url) { item.api = rep.url; if (rep.format) item.format = rep.format; }
    }
  };
  const adaptToast = (name, rep) => {
    const msg = rep?.message || (rep?.updated ? '已更新为最佳接口' : '已是最佳接口');
    return `「${name}」${msg}`;
  };
  renderSrcList();
  renderParseList();

  let adapting = false;
  let adaptStop = false;
  $('#adapt-all').onclick = async () => {
    const btn = $('#adapt-all');
    if (adapting) {
      adaptStop = true;
      btn.textContent = '正在停止…';
      return;
    }
    const names = srcList.filter(s => s.enabled).map(s => s.name);
    if (!names.length) { toast('没有启用的视频源'); return; }
    adapting = true;
    adaptStop = false;
    let updated = 0, best = 0, failed = 0, nosearch = 0, processed = 0, stopped = false;
    try {
      for (let i = 0; i < names.length; i++) {
        if (adaptStop) { stopped = true; break; }
        if (seq !== viewSeq) break;
        btn.textContent = `适配中 ${i + 1}/${names.length} · 点击停止`;
        try {
          const rep = await invoke('adapt_source', { sourceName: names[i] });
          applyAdaptReport(names[i], rep);
          if (rep && rep.updated) updated++; else best++;
          if (rep && !rep.search_supported && !/HG/.test(rep.message || '')) nosearch++;
        } catch (err) {
          failed++;
        }
        processed = i + 1;
      }
      if (adaptStop) stopped = true;
    } finally {
      adapting = false;
      adaptStop = false;
      if (seq === viewSeq) btn.textContent = '一键适配';
    }
    if (seq !== viewSeq) return;
    renderSrcList();
    sourceCount();
    if (stopped) {
      toast(`已停止（已处理 ${processed}/${names.length}）：更新 ${updated} / 已最佳 ${best} / 失败 ${failed}（其中不支持搜索 ${nosearch}）`);
    } else {
      toast(`适配完成：更新 ${updated} / 已最佳 ${best} / 失败 ${failed}（其中不支持搜索 ${nosearch}）`);
    }
  };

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

  // 个人片库备份：导出（下载 + 尝试复制剪贴板）
  const backupStamp = () => {
    const d = new Date();
    const p = n => String(n).padStart(2, '0');
    return `${d.getFullYear()}${p(d.getMonth()+1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
  };
  $('#exp-lib').onclick = async () => {
    try {
      const json = await invoke('export_library');
      const blob = new Blob([json], { type: 'application/json' });
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = 'uzlite-backup-' + backupStamp() + '.json';
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 3000);
      try { await navigator.clipboard.writeText(json); toast('已导出个人数据并复制到剪贴板'); }
      catch { toast('已导出个人数据'); }
    } catch (e) { if (seq === viewSeq) toast('导出失败：' + e); }
  };

  async function importLibraryText(text, from) {
    if (!confirm('导入个人数据会替换当前的视频源、收藏、历史与设置（当前数据会保留为自动备份）。继续？')) return;
    try {
      const sum = await writeLists(() => invoke('import_library', { text }));
      const fresh = await invoke('get_state');
      Object.assign(STATE, fresh);
      sourceCount();
      document.documentElement.style.setProperty('--hs', STATE.settings.tv_mode ? 1.2 : STATE.settings.font_scale);
      if (seq !== viewSeq) return;
      const parts = [`${sum.sources} 个源`, `${sum.parses ?? 0} 个解析接口`,
        `${sum.favorites} 条收藏`, `${sum.history} 条历史`];
      toast('已导入个人数据：' + parts.join('、') + (from ? `（${from}）` : ''));
      await renderSettings();
    } catch (e) {
      if (seq === viewSeq) toast('导入失败：' + e);
    }
  }

  // 导入个人数据：文件选择优先，拿不到就退回粘贴
  $('#imp-lib').onclick = () => {
    const paste = () => {
      const text = prompt('粘贴个人数据备份 JSON：');
      if (text && text.trim()) void importLibraryText(text, '粘贴');
    };
    try {
      const inp = document.createElement('input');
      inp.type = 'file';
      inp.accept = '.json,application/json';
      inp.onchange = async () => {
        const f = inp.files && inp.files[0];
        if (!f) return;
        try {
          const text = await f.text();
          if (seq === viewSeq) await importLibraryText(text, f.name);
        } catch (err) { toast('读取文件失败：' + err); }
      };
      inp.addEventListener('cancel', () => { if (seq === viewSeq) paste(); });
      inp.click();
    } catch { paste(); }
  };
}
