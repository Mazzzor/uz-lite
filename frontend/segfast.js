// SegFast 2.0：只加速当前选中的 HLS 点播流。清单、密钥、初始化段仍由 hls.js 处理。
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
      if (!c?.id) return;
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
    const c = this.current = {
      level, parts, index:new Map(parts.map((p,i)=>[p.sn,i])), ranges:[],
      duration:last.start + last.duration, time:performance.now(), bytes:0, seconds:0,
    };
    const at = this.video.currentTime || (this.resume > 0 && this.resume < 1 ? this.resume*c.duration : 0);
    const start = this.indexAt(c,at);
    c.ready = invoke('seg_begin',{urls:parts.map(p=>p.url),start}).then(id => {
      if (this.current !== c) {
        invoke('seg_end',{id}).catch(()=>{});
        return null;
      }
      c.id = segSession = id;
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

  async read(ctx,preview) {
    // LEVEL_LOADED 同一轮事件里可能先触发分片请求，等各监听器执行完再匹配。
    await Promise.resolve();
    const i = this.lookup(ctx);
    if (i < 0) return null;
    const c = this.current;
    const session = await c.ready;
    if (!session || c !== this.current) return null;
    const raw = await invoke('seg_get',{session,sn:i,preview});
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
    finally { c.busy=false; }
  }

  render(c) {
    if (!c.total || c!==this.current) return;
    const el = document.getElementById('seg-stats');
    const ahead = segAhead(c.ranges,this.video.currentTime);
    const pct = c.done > 0 && c.done*100 < c.total ? '<1' : Math.floor(100*c.done/c.total);
    const state = c.finished ? (c.done===c.total ? '整集已预载' : '部分回源') : '预加载';
    const speed = c.speed==null ? '测速中' : segFmtBytes(c.speed)+'/s · '+c.ratio.toFixed(1)+'×';
    el.textContent = state+' '+pct+'%  ·  '+(c.finished?'':speed+'  ·  ')+'连续 '+fmtTime(ahead);
    el.title = '连续预载仅统计当前位置向后的相邻视频分片，不含密钥和独立音轨。\n'+
      c.done+' / '+c.total+' 片，'+c.active+' 路下载，'+c.failed+' 片失败。倍率为每秒预载的视频秒数。';
    el.hidden = false;
  }
}

function segLoader(track,preview=false) {
  return class extends window.Hls.DefaultConfig.loader {
    load(ctx,config,callbacks) {
      this.context=ctx;
      const stats=this.stats;
      const started=performance.now();
      this.pending=true;
      track.read(ctx,preview).catch(()=>null).then(buf=>{
        if (this.context!==ctx || stats.aborted || !this.pending) return;
        this.pending=false;
        // 原生 loader 依赖 loading.start===0，未命中时不能提前写它。
        if (!buf) {
          // 退回原生加载时，字节进度也要通知播放器（用于起播看门狗续命）。
          const original = callbacks.onProgress;
          const wrapped = track.onProgress
            ? { ...callbacks, onProgress(...a) { track.onProgress(); original?.(...a); } }
            : callbacks;
          return super.load(ctx,config,wrapped);
        }
        stats.loading.start=started;
        stats.loading.first=stats.loading.end=performance.now();
        stats.loaded=stats.total=buf.byteLength;
        stats.chunkCount=1;
        callbacks.onSuccess({url:ctx.url,data:buf,code:200},stats,ctx,null);
      });
    }
    abort() {
      if (this.pending && this.stats) this.stats.aborted=true;
      this.pending=false;
      super.abort();
    }
  };
}
