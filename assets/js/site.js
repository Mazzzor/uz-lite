(function () {
  'use strict';

  // Mobile nav
  var menuBtn = document.getElementById('menu-btn');
  var nav = document.getElementById('site-nav');
  if (menuBtn && nav) {
    menuBtn.addEventListener('click', function () {
      var open = nav.classList.toggle('open');
      menuBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
    nav.addEventListener('click', function (e) {
      if (e.target.closest('a')) {
        nav.classList.remove('open');
        menuBtn.setAttribute('aria-expanded', 'false');
      }
    });
  }

  // Header shadow on scroll
  var header = document.querySelector('.site-header');
  var onScroll = function () {
    if (header) header.classList.toggle('scrolled', window.scrollY > 8);
  };
  window.addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  // Reveal on scroll
  var revealEls = Array.prototype.slice.call(document.querySelectorAll('.reveal'));
  if ('IntersectionObserver' in window && revealEls.length) {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (en) {
        if (en.isIntersecting) {
          en.target.classList.add('in');
          io.unobserve(en.target);
        }
      });
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    revealEls.forEach(function (el) { io.observe(el); });
  } else {
    revealEls.forEach(function (el) { el.classList.add('in'); });
  }

  // Screenshot gallery tabs
  var tabs = Array.prototype.slice.call(document.querySelectorAll('.shot-tab'));
  var stageImg = document.getElementById('shot-img');
  var capTitle = document.getElementById('shot-title');
  var capDesc = document.getElementById('shot-desc');
  if (tabs.length && stageImg) {
    var shots = {
      home: { src: 'assets/img/shot-home.png', title: '首页 · 继续观看 + 多源最近更新', desc: '4 个演示源并发返回，快源先出；继续观看卡片一键续播上次的集数与进度。' },
      category: { src: 'assets/img/shot-category.png', title: '分类 · 筛选与多源聚合', desc: '按大类、年份、地区筛选；单个源超时或限流不会拖住整页，后到的源追加到结果里。' },
      detail: { src: 'assets/img/shot-detail.png', title: '详情 · 多线路与续播入口', desc: '自动解析出多条播放线路，直接定位到上次看到的第 8 集；简介与演职员信息可选中复制。' },
      player: { src: 'assets/img/shot-player.png', title: '播放器 · SegFast 边看边缓存', desc: '进度 / 音量拖动、倍速、画中画、网页全屏、连播倒计时；控制条显示当前集的缓存区间。' }
    };
    var selectTab = function (key, focus) {
      var s = shots[key];
      if (!s) return;
      tabs.forEach(function (t) {
        var on = t.getAttribute('data-shot') === key;
        t.setAttribute('aria-selected', on ? 'true' : 'false');
        t.tabIndex = on ? 0 : -1;
        if (on && focus) t.focus();
      });
      stageImg.src = s.src;
      stageImg.alt = s.title;
      if (capTitle) capTitle.textContent = s.title;
      if (capDesc) capDesc.textContent = s.desc;
    };
    tabs.forEach(function (t) {
      t.addEventListener('click', function () { selectTab(t.getAttribute('data-shot')); });
      t.addEventListener('keydown', function (e) {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        e.preventDefault();
        var i = tabs.indexOf(t);
        var next = (i + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
        selectTab(tabs[next].getAttribute('data-shot'), true);
      });
    });
    selectTab('home');
  }

  // Copy buttons
  document.addEventListener('click', function (e) {
    var btn = e.target.closest('.copy-btn');
    if (!btn) return;
    var text = btn.getAttribute('data-copy') || '';
    var done = function () {
      var old = btn.getAttribute('data-label') || btn.textContent;
      btn.setAttribute('data-label', old);
      btn.textContent = '已复制';
      btn.classList.add('done');
      setTimeout(function () { btn.textContent = old; btn.classList.remove('done'); }, 1600);
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, function () { fallbackCopy(text); done(); });
    } else {
      fallbackCopy(text); done();
    }
  });
  function fallbackCopy(text) {
    var ta = document.createElement('textarea');
    ta.value = text;
    ta.style.cssText = 'position:fixed;left:-9999px;top:0';
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand('copy'); } catch (err) { /* ignore */ }
    document.body.removeChild(ta);
  }

  // Year
  var y = document.getElementById('year');
  if (y) y.textContent = String(new Date().getFullYear());

  // Live GitHub release check: only upgrade the download links if a newer version exists.
  // Every failure path is silent — the static links are always valid on their own.
  var CURRENT = '1.8.18';
  if (window.fetch && location.protocol.indexOf('http') === 0) {
    fetch('https://api.github.com/repos/Mazzzor/uz-lite/releases/latest', {
      headers: { 'Accept': 'application/vnd.github+json' }
    }).then(function (r) { return r.ok ? r.json() : null; }).then(function (rel) {
      if (!rel || !rel.tag_name) return;
      var ver = String(rel.tag_name).replace(/^v/i, '');
      if (compareVer(ver, CURRENT) <= 0) return;
      var winAsset = (rel.assets || []).filter(function (a) { return /\.exe$/i.test(a.name); })[0];
      if (!winAsset) return;
      Array.prototype.forEach.call(document.querySelectorAll('[data-dl-link]'), function (a) {
        a.href = winAsset.browser_download_url;
      });
      Array.prototype.forEach.call(document.querySelectorAll('[data-dl-version]'), function (el) {
        el.textContent = 'v' + ver;
      });
      var note = document.getElementById('dl-newer');
      if (note) note.hidden = false;
      var relPage = document.getElementById('dl-release-page');
      if (relPage && rel.html_url) relPage.href = rel.html_url;
    }).catch(function () { /* stay on static release info */ });
  }
  function compareVer(a, b) {
    var pa = String(a).split('.').map(Number);
    var pb = String(b).split('.').map(Number);
    for (var i = 0; i < Math.max(pa.length, pb.length); i++) {
      var d = (pa[i] || 0) - (pb[i] || 0);
      if (d) return d > 0 ? 1 : -1;
    }
    return 0;
  }
})();
