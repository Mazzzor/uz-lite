// 仅预载当前点播流。密钥/初始化段由 hls.js 请求，网络失败才在同会话补取。
let segSession = null;

function segAhead(ranges, at) {
  let end = at;
  for (const [a,b] of ranges) {
    if (a > end + 0.05) break;
    end = Math.max(end,b);
  }
  return end - at;
}

function segFmtBytes(n) {
  if (n >= 1073741824) return (n / 1073741824).toFixed(2) + ' GB';
  if (n >= 1048576) return (n / 1048576).toFixed(1) + ' MB';
  if (n >= 1024) return (n / 1024).toFixed(0) + ' KB';
  return n + ' B';
}

function segToBuffer(raw) {
  if (raw instanceof ArrayBuffer) return raw.byteLength ? raw : null;
  if (ArrayBuffer.isView(raw)) return raw.byteLength ? raw.buffer.slice(raw.byteOffset,raw.byteOffset+raw.byteLength) : null;
  return Array.isArray(raw) && raw.length ? new Uint8Array(raw).buffer : null;
}

function usableFragment(f) {
  const key = f.decryptdata;
  return Number.isSafeInteger(f.sn) && Number.isFinite(f.duration) && f.duration > 0 &&
    Number.isFinite(f.start) && /^https?:\/\//i.test(f.url) && !f.byteRange?.length && !f.gap &&
    (!f.encrypted || key) && (!key || key.method === 'NONE' ||
      (key.method === 'AES-128' && (!key.keyFormat || key.keyFormat === 'identity')));
}

class SegTrack {
  constructor(video, resume) {
    this.video = video;
    this.resume = resume;
    this.current = null;
    this.closed = false;
    this.seek = () => {
      const c = this.current;
      if (!c) return;
      if (!c.id) { c.seekPending = true; return; }
      const sn = this.indexAt(c, video.currentTime);
      invoke('seg_prioritize', {id:c.id,sn}).catch(() => {});
      this.render(c);
    };
    video.addEventListener('seeking',this.seek);
  }

  indexAt(c, time) {
    const i = c.parts.findIndex(f => f.start + f.duration > time);
    return i < 0 ? c.parts.length - 1 : i;
  }

  release() {
    const c = this.current;
    this.current = null;
    if (!c) return;
    clearInterval(c.timer);
    if (c.id) {
      if (segSession === c.id) segSession = null;
      invoke('seg_end',{id:c.id}).catch(() => {});
    }
    document.getElementById('seg-stats').hidden = true;
    document.getElementById('seg-ranges').replaceChildren();
  }

  stop() {
    this.closed = true;
    this.video.removeEventListener('seeking',this.seek);
    this.release();
  }

  attach(details, level) {
    if (this.closed) return;
    const list = details?.fragments;
    if (details?.live || !list?.length || list.length > 20000 || !list.every(usableFragment)) {
      this.release();
      return;
    }
    const old = this.current;
    if (old && old.level === level && old.parts.length === list.length &&
        list.every((f,i) => f.url === old.parts[i].url && f.sn === old.parts[i].sn)) return;
    this.release();
    const parts = list.map(({sn,url,start,duration}) => ({sn,url,start,duration}));
    const last = parts[parts.length-1];
    const keys = new Set(), inits = new Set();
    for (const f of list) {
      const k = f.decryptdata;
      if (k?.method === 'AES-128' && /^https?:\/\//i.test(k.uri)) keys.add(k.uri);
      const init = f.initSegment;
      if (init && !init.byteRange?.length && /^https?:\/\//i.test(init.url)) inits.add(init.url);
    }
    const c = this.current = {
      keys, inits, attempted:new Set(),
      level, parts, index:new Map(parts.map((p,i)=>[p.sn,i])), ranges:[],
      duration:last.start + last.duration, time:performance.now(), bytes:0, seconds:0,
    };
    const at = this.video.currentTime || (this.resume > 0 && this.resume < 1 ? this.resume*c.duration : 0);
    const start = this.indexAt(c,at);
    const support = {keys:[...keys], inits:[...inits]};
    c.ready = invoke('seg_begin',{urls:parts.map(p=>p.url),start,support}).then(id => {
      if (this.current !== c) {
        invoke('seg_end',{id}).catch(()=>{});
        return null;
      }
      c.id = segSession = id;
      if (c.seekPending) this.seek();
      c.timer = setInterval(()=>this.poll(c),1000);
      this.poll(c);
      return id;
    }).catch(()=>{ if (this.current===c) this.release(); return null; });
  }

  lookup(ctx) {
    const c = this.current;
    const f = ctx.frag;
    if (!c || !f || (ctx.type !== 'media-fragment' && ctx.type !== 'fragment') ||
        f.type !== 'main' || f.level !== c.level || ctx.part || f.byteRange?.length) return -1;
    const i = c.index.get(f.sn);
    return i != null && c.parts[i].url === ctx.url ? i : -1;
  }

  async read(ctx,preview,repair=false) {
    // LEVEL_LOADED 同一轮事件里可能先触发分片请求，等各监听器执行完再匹配。
    await Promise.resolve();
    const i = this.lookup(ctx);
    if (i < 0) return null;
    const c = this.current;
    const session = await c.ready;
    if (!session || c !== this.current) return null;
    const raw = await invoke('seg_get',{session,sn:i,preview,repair});
    if (c !== this.current) return null;
    const buf = segToBuffer(raw);
    if (repair && buf) {
      // 上一轮统计可能已经以“部分回源”结束，补片后重新核对范围。
      if (c.busy) c.refreshPending = true;
      else { c.finished = false; this.poll(c); }
    }
    return buf;
  }

  async recover(ctx) {
    const c = this.current;
    if (!c || ctx.frag?.type !== 'main' || ctx.frag.level !== c.level) return null;
    const key = ctx.type === 'key';
    if (!key && ctx.frag.sn !== 'initSegment') return this.read(ctx,false,true);
    const allowed = key ? c.keys : c.inits;
    if (!allowed.has(ctx.url) || (!key && ctx.frag.byteRange?.length)) return null;
    const token = ctx.type + ':' + ctx.url;
    if (c.attempted.has(token)) return null;
    c.attempted.add(token);
    const session = await c.ready;
    if (!session || c !== this.current) return null;
    this.onSupportRetry?.();
    const raw = await invoke('seg_support',{session,url:ctx.url,key});
    return c === this.current ? segToBuffer(raw) : null;
  }

  async poll(c) {
    if (this.current!==c || c.busy) return;
    if (c.finished) { this.render(c); return; }
    c.busy = true;
    try {
      const [stats,spans] = await Promise.all(['seg_progress','seg_ranges'].map(cmd=>invoke(cmd,{id:c.id})));
      if (this.current!==c || !stats[1]) return;
      const [done,total,bytes,active,finished,failed] = stats;
      // 收到字节即算进展：大分片经代理可能要 5~10 秒才下完一片，
      // 只按「完成的分片」通知会让起播看门狗误判卡死。
      if (bytes > (c.seenBytes || 0)) {
        c.seenBytes = bytes;
        this.onProgress?.();
      }
      const ranges = spans.map(([i,j])=>[c.parts[i].start,c.parts[j-1].start+c.parts[j-1].duration]);
      const seconds = ranges.reduce((n,[a,b])=>n+b-a,0);
      const now = performance.now(), elapsed = (now-c.time)/1000;
      if (elapsed>=0.5) {
        c.speed = (bytes-c.bytes)/elapsed;
        c.ratio = Math.max(0,seconds-c.seconds)/elapsed;
        Object.assign(c,{time:now,bytes,seconds});
      }
      Object.assign(c,{done,total,active,finished,failed,ranges});
      const bar = document.getElementById('seg-ranges');
      bar.replaceChildren(...ranges.map(([a,b])=>{
        const el = document.createElement('i');
        el.style.left = 100*a/c.duration+'%';
        el.style.width = 100*(b-a)/c.duration+'%';
        return el;
      }));
      this.render(c);
    } catch { /* 统计失败不影响播放 */ }
    finally {
      c.busy=false;
      if (c.refreshPending) {
        c.refreshPending = c.finished = false;
        this.poll(c);
      }
    }
  }

  render(c) {
    if (!c.total || c!==this.current) return;
    const el = document.getElementById('seg-stats');
    const ahead = segAhead(c.ranges,this.video.currentTime);
    const pct = c.done > 0 && c.done*100 < c.total ? '<1' : Math.floor(100*c.done/c.total);
    const state = c.finished ? (c.done===c.total ? '视频分片已预载' : '部分回源') : '预加载';
    const waiting = c.done===c.total && this.video.readyState < 2 ? ' · 等待播放数据' : '';
    const speed = c.speed==null ? '测速中' : segFmtBytes(c.speed)+'/s · '+c.ratio.toFixed(1)+'×';
    el.textContent = state+' '+pct+'%  ·  '+(c.finished?'':speed+'  ·  ')+'连续 '+fmtTime(ahead)+waiting;
    el.title = '连续预载仅统计当前位置向后的相邻视频分片，不含密钥、初始化数据和独立音轨。\n'+
      c.done+' / '+c.total+' 片，'+c.active+' 路下载，'+c.failed+' 片失败。倍率为每秒预载的视频秒数。';
    el.hidden = false;
  }
}

function segLoader(track,preview=false) {
  return class extends window.Hls.DefaultConfig.loader {
    load(ctx,config,callbacks) {
      if (!ctx.frag) return super.load(ctx,config,callbacks);
      this.context=ctx;
      const stats=this.stats;
      const started=performance.now();
      this.pending=true;
      const valid = () => this.context===ctx && !this.cancelled && !track.closed;
      const deliver = buf => {
        stats.aborted=false;
        stats.loading.start=started;
        stats.loading.first=stats.loading.end=performance.now();
        stats.loaded=stats.total=buf.byteLength;
        stats.chunkCount=1;
        callbacks.onSuccess({url:ctx.url,data:buf,code:200},stats,ctx,null);
      };
      track.read(ctx,preview).catch(()=>null).then(buf=>{
        if (!valid() || !this.pending) return;
        this.pending=false;
        if (buf) return deliver(buf);

        // 原生通道出错后先核对晚到的分片或补取缺项，不销毁整集会话。
        const current = track.current;
        // hls.js 默认会先在同一通道重试密钥 8 次，远超解析线路的起播等待。
        // 只调整本清单中可补载的普通密钥和初始化段；直播和未登记请求保留原策略。
        const canRetryKey = ctx.type === 'key' && current?.keys.has(ctx.url);
        const canRetryInit = ctx.frag.sn === 'initSegment' && !ctx.frag.byteRange?.length && current?.inits.has(ctx.url);
        if (!preview && (canRetryKey || canRetryInit)) {
          config = {...config, loadPolicy: {...config.loadPolicy,
            maxTimeToFirstByteMs: 2500, maxLoadTimeMs: canRetryKey ? 3500 : config.loadPolicy.maxLoadTimeMs,
            errorRetry: null, timeoutRetry: null}};
        }
        const rescue = (handler,args) => {
          if (!valid()) return;
          if (preview || !current || current!==track.current) return handler(...args);
          track.recover(ctx).catch(()=>null).then(data=>{
            if (!valid()) return;
            if (data && current===track.current) deliver(data);
            else handler(...args);
          });
        };
        super.load(ctx,config,{
          ...callbacks,
          onProgress(...args) { track.onProgress?.(); callbacks.onProgress?.(...args); },
          onError(...args) {
            const code = args[0]?.code;
            if (!code || code===408 || code>=500) return rescue(callbacks.onError,args);
            callbacks.onError(...args);
          },
          onTimeout(...args) { rescue(callbacks.onTimeout,args); },
        });
      });
    }
    destroy() {
      this.cancelled=true;
      super.destroy();
    }
    abort() {
      this.cancelled=true;
      if (this.pending && this.stats) this.stats.aborted=true;
      this.pending=false;
      super.abort();
    }
  };
}
