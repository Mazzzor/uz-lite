// UZ Lite 前端公共层：全局状态、Tauri 调用与通用渲染工具
// UZ Lite 前端 —— 零框架、零构建，直接调用 Rust 命令
const invoke = (cmd,args) => HG.dispatch(cmd,args,STATE?.sources || []);
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];

let STATE = null;
let currentView = 'home';
let library;
let viewSeq = 0;
let catalogSeq = 0;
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

// 骨架卡片：立即给出视觉反馈，避免白屏等待
function skeletonCards(n) {
  return Array.from({length:n}, () => `<div class="card skeleton"><div class="sk-img"></div>
    <div class="sk-line" style="width:70%"></div><div class="sk-line" style="width:45%"></div></div>`).join('');
}

function emptyHTML(msg) { return `<div class="empty"><div class="ico">🎬</div>${esc(msg)}</div>`; }
