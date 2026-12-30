// Bounded fan-out keeps a slow source from delaying the others. The consumer
// owns the view's lifetime; navigation stops scheduling work for discarded views.
async function streamCatalog(sources, request, current, receive, concurrency = 6) {
  const queue = sources.filter(s => s.enabled);
  let cursor = 0;
  let completed = 0;
  let total = 0;
  let failed = 0;
  async function worker() {
    while (current() && cursor < queue.length) {
      const source = queue[cursor++];
      let items;
      try { items = await request(source.name); }
      catch { items = []; failed++; }
      if (!current()) return;
      total += items.length;
      receive(items, ++completed, queue.length, total);
    }
  }
  const limit = Math.max(1, Math.floor(Number(concurrency)) || 1);
  await Promise.all(Array.from({length: Math.min(queue.length, limit)}, worker));
  return {total, failed};
}

function sourceEditor(current, sources, commit) {
  const dialog = document.createElement('dialog');
  dialog.className = 'source-editor';
  dialog.setAttribute('aria-labelledby','editor-title');
  dialog.innerHTML = `<form>
    <h2 id="editor-title">${current ? '编辑' : '新增'}视频源</h2>
    <label>采集地址<input type="url" name="api" placeholder="请填写自己的 HTTP 或 HTTPS 接口地址" required autofocus></label>
    <label>接口格式<select name="format">
      <option value="auto">自动识别（推荐）</option>
      <option value="json">JSON</option>
      <option value="xml">XML</option>
    </select></label>
    <small id="format-tip">自动识别按接口实际返回的内容解析。</small>
    <div class="probe-row"><button type="button" class="chip" id="probe-source">智能适配</button><span id="probe-report" role="status" class="probe-report"></span></div>
    <label>显示名称<input name="label" placeholder="可选，默认显示源标识"></label>
    <label>源标识<input name="name" placeholder="留空则从地址生成"></label>
    <small>历史和收藏通过标识关联，保存后不能更改。</small>
    <label>分组<input name="group" placeholder="例如：常用、备用"></label>
    <p class="error" role="alert"></p>
    <footer><button type="button" class="chip" id="source-cancel">取消</button><button type="submit" class="chip">保存视频源</button></footer>
  </form>`;
  const form = dialog.querySelector('form');
  const fields = form.elements;
  const message = form.querySelector('.error');
  if (current) {
    for (const key of ['api','label','name','group']) fields.namedItem(key).value = current[key] || '';
    fields.namedItem('name').readOnly = true;
  }
  const picker = fields.namedItem('format');
  const apiInput = fields.namedItem('api');
  const infer = () => apiInput.value.match(/(?:\/at\/|[?&]at=)(xml|json)(?=\/|[?&#]|$)/i)?.[1]?.toLowerCase();
  const tip = () => {
    const hint = infer();
    if (HG.matches(apiInput.value.trim())) {
      picker.value = 'auto';
      form.querySelector('#format-tip').textContent = '已识别 HG 1.0.9 视频插件，使用内置适配器，不执行远程脚本。';
      return;
    }
    form.querySelector('#format-tip').textContent = picker.value === 'auto'
      ? (hint ? '地址标注为 ' + hint.toUpperCase() + '，将按实际响应识别。' : '按接口实际返回的内容解析。')
      : '使用 ' + picker.value.toUpperCase() + ' 解析。若返回其他格式，测速会显示原因。';
  };
  picker.value = current?.format || 'auto';
  picker.onchange = tip;
  apiInput.oninput = tip;
  tip();
  const probeBtn = form.querySelector('#probe-source');
  const probeReport = form.querySelector('#probe-report');
  probeBtn.onclick = async () => {
    const api = apiInput.value.trim();
    if (!URL.canParse(api) || !/^https?:\/\//i.test(api)) {
      probeReport.textContent = '请先填写完整的 HTTP 或 HTTPS 地址。';
      return;
    }
    probeBtn.disabled = true;
    probeReport.textContent = '正在探测候选接口…';
    try {
      const rep = await invoke('probe_source_urls', { api, format: picker.value });
      if (!rep) { probeReport.textContent = '没有探测结果。'; return; }
      if (rep.message && /HG 源无需适配/.test(rep.message)) {
        probeReport.textContent = rep.message;
        return;
      }
      const best = rep.best;
      if (!best) {
        probeReport.textContent = rep.message || '所有候选接口都无法列出影片。';
        return;
      }
      apiInput.value = best.url;
      if (['auto','json','xml'].includes(best.format)) picker.value = best.format;
      tip();
      const search = best.search_supported ? '支持搜索' : '该源不支持搜索';
      probeReport.textContent = `已填入最佳接口：${best.url} · ${String(best.format).toUpperCase()} · ${search} · ${best.ms}ms`;
    } catch (err) {
      probeReport.textContent = '适配失败：' + errText(err);
    } finally {
      probeBtn.disabled = false;
    }
  };
  dialog.addEventListener('close', () => dialog.remove(), {once:true});
  form.querySelector('#source-cancel').onclick = () => dialog.close();
  form.onsubmit = async event => {
    event.preventDefault();
    if (form.inert) return;
    const value = key => fields.namedItem(key).value.trim();
    const api = value('api');
    if (!URL.canParse(api) || !/^https?:\/\//i.test(api)) {
      message.textContent = '请输入完整的 HTTP 或 HTTPS 地址。';
      return;
    }
    let name = current?.name || value('name') || new URL(api).host;
    // 同一主机的 JSON / XML 接口可分别添加，已有标识及其历史关联保持不变。
    if (!current && !value('name') && sources.some(s => s.name === name)) {
      const base = name + '-' + picker.value;
      name = base;
      for (let n=2; sources.some(s => s.name === name); n++) name = base + '-' + n;
    }
    if (sources.some(s => s !== current && s.api === api && (s.format || 'auto') === picker.value)) {
      message.textContent = '已存在相同地址和格式的视频源。';
      return;
    }
    if (name.includes('|') || sources.some(x => x !== current && x.name === name)) {
      message.textContent = '标识已存在或包含竖线，请换一个标识。';
      return;
    }
    form.inert = true;
    dialog.oncancel = e => e.preventDefault();
    try {
      await commit({ enabled:true, weight:sources.length, ...current,
        api, name, format:picker.value, label:value('label'), group:value('group') });
      dialog.close();
    } catch (err) {
      message.textContent = '保存失败：' + err;
    } finally {
      dialog.oncancel = null;
      form.inert = false;
    }
  };
  document.body.append(dialog);
  dialog.showModal();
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

// ---------- 分类浏览 ----------
// 分类是「源内局部」概念：360 源的 type_id=1 是电影，别的源可能是连续剧。
// 所以必须先选源再选分类，不能像搜索那样把多源结果混在一起。
// 记住上次选的源/分类，用户来回切换页面不会重置。
let catSrc = '';
let catId = '';
let catClasses = [];
let catPage = 1;
let catSeq = 0;
let catMode = 'browse';   // 'browse' | 'search'
let catKeyword = '';

function catSourceName(name = catSrc) {
  const s = STATE.sources.find(x => x.name === name);
  if (!s) return name;
  return s.display ? s.display() : (s.label || s.name);
}

function catKeywordPlaceholder() {
  return `在「${catSourceName()}」中搜索片名…`;
}

function updateCatClear() {
  const input = $('#cat-kw');
  const clear = $('#cat-clear');
  if (!clear) return;
  clear.hidden = !((input && input.value.length > 0) || catMode === 'search' || !!catKeyword);
}

function resetCatSearchInput() {
  catMode = 'browse';
  catKeyword = '';
  ++catSeq; // 使进行中的旧搜索/旧分类结果过期
  const input = $('#cat-kw');
  if (input) input.value = '';
  updateCatClear();
}

async function exitCatSearch(reload = true) {
  const wasSearch = catMode === 'search' || !!catKeyword;
  resetCatSearchInput();
  if (!wasSearch || !reload || currentView !== 'cat') return;
  if (!catClasses.length) {
    const body = $('#cat-body');
    if (body) body.innerHTML = emptyHTML('这个源没有提供分类接口，直接用搜索找片');
    return;
  }
  await loadPage();
}

function catSearchHeadHTML(kw, countText = '') {
  return `<div class="cat-search-head">
    <div class="cat-search-title">在「${esc(catSourceName())}」中搜索「${esc(kw)}」${countText ? `<span class="cat-search-count">${esc(countText)}</span>` : ''}</div>
    <button id="cat-back" class="chip" type="button">← 返回分类</button>
  </div>`;
}

function bindCatBack() {
  const btn = $('#cat-back');
  if (btn) btn.onclick = () => { void exitCatSearch(); };
}

async function showCatUnsupported() {
  catMode = 'browse';
  catKeyword = '';
  const input = $('#cat-kw');
  if (input) input.value = '';
  updateCatClear();
  if (!catClasses.length) {
    const body = $('#cat-body');
    if (body) body.innerHTML = '<div class="cat-notice">该源暂不支持搜索，可在上方分类中浏览</div>' +
      emptyHTML('这个源没有提供分类接口，直接用搜索找片');
    return;
  }
  await loadPage({ notice: '该源暂不支持搜索，可在上方分类中浏览' });
}

async function doCatSearch() {
  const input = $('#cat-kw');
  const kw = input ? input.value.trim() : '';
  if (!kw) {
    if (catMode === 'search') await exitCatSearch();
    else { if (input) input.value = ''; updateCatClear(); }
    return;
  }
  const body = $('#cat-body');
  if (!body || !catSrc) return;
  const seq = ++catSeq;
  catMode = 'search';
  catKeyword = kw;
  updateCatClear();
  const alive = () => seq === catSeq && currentView === 'cat' && $('#cat-body') === body && document.contains(body);
  body.innerHTML = `${catSearchHeadHTML(kw, '正在搜索…')}<div class="grid">${skeletonCards(10)}</div>`;
  bindCatBack();

  let unsupported = [];
  try { unsupported = await invoke('search_unsupported').catch(() => []); }
  catch { unsupported = []; }
  if (!alive()) return;
  if (Array.isArray(unsupported) && unsupported.includes(catSrc)) {
    await showCatUnsupported();
    return;
  }

  let items;
  try {
    items = await invoke('search', { wd: kw, sourceName: catSrc });
  } catch (e) {
    if (!alive()) return;
    const msg = errText(e);
    if (/暂不支持搜索|不支持搜索|搜索功能已关闭|暂未开放搜索/.test(msg)) {
      await showCatUnsupported();
      return;
    }
    body.innerHTML = `${catSearchHeadHTML(kw)}<div class="empty cat-search-state">
      <div class="ico">!</div>
      <div class="cat-state-title">搜索失败</div>
      <div class="cat-state-hint">${esc(msg)}</div>
      <div class="cat-state-actions"><button id="cat-retry" class="chip" type="button">重新搜索</button></div>
    </div>`;
    bindCatBack();
    const retry = $('#cat-retry');
    if (retry) retry.onclick = () => doCatSearch();
    return;
  }
  if (!alive()) return;
  items = Array.isArray(items) ? items : [];
  if (!items.length) {
    body.innerHTML = `${catSearchHeadHTML(kw, '找到 0 部')}<div class="empty cat-search-state">
      <div class="ico">🔍</div>
      <div class="cat-state-title">没有找到「${esc(kw)}」</div>
      <div class="cat-state-hint">在源「${esc(catSourceName())}」中没有匹配「${esc(kw)}」的影片，试试更短的关键词或片名的一部分。</div>
    </div>`;
    bindCatBack();
    return;
  }
  body.innerHTML = `${catSearchHeadHTML(kw, `找到 ${items.length} 部`)}<div class="grid">${items.map(cardHTML).join('')}</div>`;
  bindCatBack();
  bindCards(body, openDetail);
  hydrateCovers(body);
}

function renderCat() {
  const enabled = STATE.sources.filter(s => s.enabled);
  if (!enabled.length) return noSourcePage('分类');
  // 上次选的源可能被禁用/删掉了，回退到第一个
  if (!catSrc || !enabled.some(s => s.name === catSrc)) {
    catSrc = enabled[0].name;
    catId = '';
    catClasses = [];
  }
  catMode = 'browse';
  catKeyword = '';
  $('#view').innerHTML = `
    <div class="page-title">分类浏览</div>
    <div class="cat-panel">
      <div class="cat-row cat-row-source">
        <span class="cat-label">源</span>
        <select id="cat-src" aria-label="选择视频源">${enabled.map(s =>
          `<option value="${esc(s.name)}"${s.name === catSrc ? ' selected' : ''}>${esc(s.display ? s.display() : (s.label || s.name))}</option>`).join('')}</select>
        <small id="cat-sub" class="cat-sub"></small>
      </div>
      <div class="cat-row cat-search-row">
        <input id="cat-kw" type="text" autocomplete="off" spellcheck="false" placeholder="${esc(catKeywordPlaceholder())}" aria-label="在当前源内搜索">
        <button id="cat-search" class="cat-search-btn" type="button">搜索</button>
        <button id="cat-clear" class="cat-clear-btn" type="button" hidden>清除</button>
      </div>
      <div class="cat-row cat-row-classes">
        <span class="cat-label">分类</span>
        <div id="cat-list" class="cat-list"></div>
      </div>
    </div>
    <div id="cat-body"><div class="empty"><span class="spin"></span> 载入分类…</div></div>`;

  $('#cat-src').onchange = () => {
    catSrc = $('#cat-src').value;
    catId = '';
    catClasses = [];
    resetCatSearchInput();
    const kw = $('#cat-kw');
    if (kw) kw.placeholder = catKeywordPlaceholder();
    updateCatClear();
    loadClasses();
  };
  $('#cat-search').onclick = () => { void doCatSearch(); };
  $('#cat-clear').onclick = () => {
    if (catMode === 'search') { void exitCatSearch(); return; }
    const input = $('#cat-kw');
    if (input) { input.value = ''; input.focus(); }
    updateCatClear();
  };
  $('#cat-kw').oninput = () => updateCatClear();
  $('#cat-kw').onkeydown = e => {
    if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) {
      e.preventDefault();
      void doCatSearch();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      if (catMode === 'search') void exitCatSearch();
      else { e.target.value = ''; updateCatClear(); }
    }
  };
  updateCatClear();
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
    if (b.dataset.cid === catId && catMode !== 'search') return;
    catId = b.dataset.cid;
    catPage = 1;
    resetCatSearchInput();
    $$('#cat-list button').forEach(x => x.classList.toggle('active', x.dataset.cid === catId));
    loadPage();
  });
  catPage = 1;
  loadPage();
}

async function loadPage(opts = {}) {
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
  const notice = opts && opts.notice ? `<div class="cat-notice">${esc(opts.notice)}</div>` : '';

  if (r.error || !r.items.length) {
    const message = r.error ? '加载失败：' + r.error : (catPage > 1 ? '已经到最后一页了' : '这个分类下没有影片');
    body.innerHTML = notice + emptyHTML(message) + `<div class="pager">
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
  body.innerHTML = `${notice}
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
    // 先剔除已知不支持搜索的源，再把全部可用源一起并发（不再受 6 worker 限制）。
    const known = await invoke('search_unsupported').catch(() => []);
    if (!current()) return;
    const skip = Array.isArray(known) ? known : [];
    const targets = STATE.sources.filter(s => s.enabled && !skip.includes(s.name));
    const {total,failed} = await streamCatalog(targets,
      sourceName => invoke('search', {wd:kw, sourceName}), current,
      appendCatalog($('.grid',results), $('small',results)), Math.max(targets.length, 1));
    if (!current()) return;
    const discovered = await invoke('search_unsupported').catch(() => []);
    if (!current()) return;
    const unsupported = [...new Set([...skip, ...(Array.isArray(discovered) ? discovered : [])])];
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
