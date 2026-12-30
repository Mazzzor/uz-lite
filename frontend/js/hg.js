// HG 1.0.9: an anonymous video adapter, not a JavaScript plugin loader.
const HG = (() => {
  const manifests = new Map(), health = new Map();
  const native = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd,args);
  const matches = api => /^https:\/\/(?:fastly|cdn)\.jsdelivr\.net\/npm\/hghg-src@1\.0\.9\/hg\.json(?:[?#]|$)/i.test(api);
  const send = (s,scope,payload=null) => native('hg_request',{sourceName:s.name,scope,payload});
  function manifest(s) {
    const key = JSON.stringify([s.name,s.api]);
    if (!manifests.has(key)) {
      const task = send(s,'manifest').catch(e => {manifests.delete(key);throw e;});
      manifests.set(key,task);
    }
    return manifests.get(key);
  }
  const enc = new TextEncoder(), dec = new TextDecoder();
  const b64 = b => btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g,'-').replace(/\//g,'_').replace(/=+$/,'');
  const bytes = t => Uint8Array.from(atob(t.replace(/-/g,'+').replace(/_/g,'/')),c=>c.charCodeAt(0));
  function check(status, body) {
    if (status===401 || status===403) throw Error('该内容需要登录或访问权限（HTTP '+status+'）');
    if (status<200 || status>=300 || body?.error) throw Error(body?.msg || body?.message || body?.error || 'HG HTTP '+status);
    return body;
  }
  function unwrap(status,body) {
    check(status,body);
    if (body?.status!==1) throw Error(body?.msg || body?.message || 'HG 接口未返回有效数据');
    return body.data;
  }
  // Each operation owns one ephemeral session, so concurrent calls cannot reuse a nonce/key pair.
  async function secured(s,scope,request) {
    const c = crypto.subtle;
    if (!c) throw Error('当前 WebView 不支持 Web Crypto');
    const pair = await c.generateKey({name:'ECDH',namedCurve:'P-256'},false,['deriveBits']);
    const pub = b64(await c.exportKey('raw',pair.publicKey));
    const hello = await send(s,scope,{v:1,type:'hello',client_pub:pub});
    const h = check(hello.status,hello.body);
    if (h.v!==1 || h.type!=='hello' || !h.sid || !h.server_pub || !h.salt || !Number.isFinite(h.server_time)) throw Error('HG 握手响应无效');
    const peer = await c.importKey('raw',bytes(h.server_pub),{name:'ECDH',namedCurve:'P-256'},false,[]);
    const secret = await c.deriveBits({name:'ECDH',public:peer},pair.privateKey,256);
    const base = await c.importKey('raw',secret,'HKDF',false,['deriveKey']);
    const prefix = ['dx150-edge-v1',scope,h.site,h.kid,h.sid].join('\n');
    const key = dir => c.deriveKey({name:'HKDF',hash:'SHA-256',salt:bytes(h.salt),info:enc.encode(prefix+'\n'+dir)},
      base,{name:'AES-GCM',length:256},false,[dir==='req'?'encrypt':'decrypt']);
    const seq=1, ts=h.server_time, iv=new Uint8Array(12);
    iv[11]=seq;
    const params = dir => ({name:'AES-GCM',iv,additionalData:enc.encode([prefix,dir,seq,ts].join('\n'))});
    const ciphertext=b64(await c.encrypt(params('req'),await key('req'),enc.encode(JSON.stringify({request}))));
    const res=await send(s,scope,{v:1,type:'call',kid:h.kid,sid:h.sid,seq,ts,ciphertext});
    const r=check(res.status,res.body);
    if(r.v!==1 || r.type!=='result' || r.sid!==h.sid || r.kid!==h.kid || r.ts!==ts || r.seq!==seq) throw Error('HG 响应不匹配');
    const inner=JSON.parse(dec.decode(await c.decrypt(params('res'),await key('res'),bytes(r.ciphertext))));
    return unwrap(inner.status,inner.body ? JSON.parse(dec.decode(bytes(inner.body))) : null);
  }
  async function call(s,scope,path,post=false) {
    const req={method:post?'POST':'GET',path,body:post?'e30=':'',content_type:post?'application/json':''};
    if(scope==='public') {
      const [base,q]=path.split('?');
      if(q) req.path=base+'?'+q.split('&').sort().join('&');
      const {status,body}=await send(s,scope,req);
      if(status!==400 || !['invalid_request','unsupported_version'].includes(body?.error)) return unwrap(status,body);
    }
    return secured(s,scope,req);
  }
  function media(raw,m) {
    if(typeof raw!=='string' || !raw.trim()) return '';
    try {
      const url=new URL(raw,m.network.origins[0]);
      return /^https?:$/.test(url.protocol) ? url.href : '';
    } catch { return ''; }
  }
  function card(s,v,m) {
    const id=String(v?.video_id ?? v?.id ?? '');
    const name=String(v?.title || v?.name || '').trim();
    if(!/^\d+$/.test(id) || !name) return null;
    return {source:s.name,id,name,pic:media(v.cover || v.cover_url || v.poster,m),
      remarks:String(v.remarks || v.subtitle || (v.episode_count ? v.episode_count+' 集':'')),type_name:String(v.category?.name || v.category_name || ''),year:String(v.year || '')};
  }
  function classes(m) {
    return [...(m.catalog?.shortcuts||[]),...(m.catalog?.channels||[]).filter(x=>x.kind==='video')]
      .map(x=>({type_id:x.id,type_name:x.label,type_pid:0}));
  }
  async function list(s,m,cmd,a) {
    const page=Number(a.page)||1, size=20, cat=a.typeId;
    let path='/api/videos?page='+page+'&size='+size;
    if(cmd==='search') path='/api/search?q='+encodeURIComponent(a.wd)+'&page=1&size=20&type=video';
    else if(cat==='newest' || cat==='recommend') path+='&sort='+(cat==='newest'?'new':'hot');
    else if(cat==='original') path+='&is_original=1';
    else if(cat) path='/api/videos/category/'+encodeURIComponent(cat)+'?page='+page+'&size='+size;
    const result=await call(s,cmd==='search'?'dynamic':'public',path);
    const data=result?.videos || result;
    const rows=Array.isArray(data)?data:data?.items || data?.list;
    if(!Array.isArray(rows)) throw Error('HG 列表结构不匹配');
    const items=rows.map(v=>card(s,v,m)).filter(Boolean);
    const pg=data.pagination || result.pagination || data.meta || {};
    const total=Number(pg.total || pg.total_count || data.total || 0);
    return {items,total,page,pagecount:Number(pg.pages || pg.total_pages || pg.page_count || pg.last_page ||
      Math.ceil(total/size) || (rows.length===size?page+1:page))};
  }
  async function playback(s,id,ep,m) {
    const base='/api/videos/'+id;
    const extract = d=>[d?.video_url,d?.streams?.main,d?.video_url_hevc,d?.streams?.hevc]
      .map(u=>media(u,m)).find(Boolean);
    let url;
    try {
      url=extract(await call(s,'playback',base+'/episodes/'+ep+'/playback',true));
    } catch(e) {
      if(!/HTTP 40[45]\b/.test(String(e))) throw e;
    }
    if(!url) url=extract(await call(s,'playback',base+'/play?ep='+ep+'&page_texts=0'));
    if(!url) throw Error('HG 未提供可播放地址');
    return url;
  }
  async function route(s,cmd,a) {
    const m=await manifest(s);
    if(cmd==='classes') return classes(m);
    if(['home','search','browse','test_source'].includes(cmd)) {
      const start=performance.now();
      const data=await list(s,m,cmd,a);
      if(cmd==='test_source') return [true,Math.round(performance.now()-start),data.items.length,'HG · '+classes(m).length+' 类 · '+data.items.length+' 部'];
      return cmd==='browse'?data:data.items;
    }
    if(!/^\d+$/.test(a.id)) throw Error('HG 影片编号无效');
    const d=await call(s,'dynamic','/api/videos/'+a.id);
    const v=d?.video || d?.item || d;
    if(!v || String(v.video_id ?? v.id ?? a.id)!==String(a.id)) throw Error('HG 影片信息不匹配');
    const rows=d.episodes ?? v.episodes ?? d.episode_list ?? v.episode_list;
    const count=Math.min(5000,Math.max(1,Number(v.episode_count || v.total_episodes || rows)||1));
    const eps=Array.isArray(rows)&&rows.length?rows:Array.from({length:count},(_,i)=>i+1);
    const episodes=eps.map((e,i)=>{
      const ep=Number(e?.ep_num ?? e?.ep ?? e?.episode ?? e?.episode_number ?? e?.number ?? (typeof e==='number'?e:i+1));
      if(!Number.isSafeInteger(ep)||ep<1) return null;
      const title=String(e?.title || e?.name || '').trim();
      const label='第'+ep+'集';
      return {title:title.startsWith(label)?title:label+(title?' · '+title:''),resolve:()=>playback(s,a.id,ep,m)};
    }).filter(Boolean);
    if(cmd==='play_lines') return episodes.length?[{name:'HG',episodes}]:[];
    return {vod_id:a.id,vod_name:v.title||v.name||'',vod_pic:media(v.cover||v.cover_url,m),
      vod_content:v.description||v.intro||v.content||'',vod_play_from:'HG',vod_remarks:episodes.length+' 集',
      vod_year:v.year||String(v.created_at||'').match(/^\d{4}/)?.[0]||'',vod_actor:typeof v.actors==='string'?v.actors:v.author?.nickname||'',type_name:v.category?.name||v.category_name||''};
  }
  async function cover(s,url) {
    const m=await manifest(s);
    const data=await send(s,'cover',url);
    if(data.startsWith('data:image/')) return data;
    const cfg=m.media?.imageDecrypt;
    if(cfg?.algorithm!=='aes-128-cbc') return '';
    const key=await crypto.subtle.importKey('raw',enc.encode(cfg.key),'AES-CBC',false,['decrypt']);
    const raw=new Uint8Array(await crypto.subtle.decrypt({name:'AES-CBC',iv:enc.encode(cfg.iv)},key,bytes(data)));
    const mime=raw[0]===255 && raw[1]===216?'jpeg':raw[0]===137 && raw[1]===80?'png':
      dec.decode(raw.slice(8,12))==='WEBP'?'webp':dec.decode(raw.slice(0,3))==='GIF'?'gif':'';
    if(!mime) return '';
    let text='';
    for(let i=0;i<raw.length;i+=16384) text+=String.fromCharCode(...raw.subarray(i,i+16384));
    return 'data:image/'+mime+';base64,'+btoa(text);
  }
  async function dispatch(cmd,a={},sources=[]) {
    if(cmd==='cover' && /^https:\/\/pic\.hfdqcn\.cn\//i.test(a.url)) {
      const source=sources.find(s=>s.enabled && matches(s.api));
      if(source) return cover(source,a.url);
    }
    if(cmd==='clear_caches'||cmd==='set_sources') {manifests.clear();health.clear();}
    if(cmd==='source_health' && health.size) {
      const result=await native(cmd,a);
      return [...result.filter(r=>!health.has(r.name)),...health.values()];
    }
    if(cmd==='bench' && sources.some(s=>matches(s.api))) {
      return Promise.all(sources.filter(s=>s.enabled).map(async s=>{
        try {const [ok,ms]=await dispatch('test_source',{sourceName:s.name},sources);return [s.name,ok?ms:-1];}
        catch {return [s.name,-1];}
      }));
    }
    const s=a.sourceName && sources.find(x=>x.name===a.sourceName);
    if(!s || !matches(s.api) || !['home','search','classes','browse','detail','play_lines','test_source'].includes(cmd)) return native(cmd,a);
    if(!s.enabled) throw Error('视频源已停用');
    const t=performance.now();
    try {
      const result=await route(s,cmd,a);
      health.set(s.name,{name:s.name,last_ms:Math.round(performance.now()-t),last_error:''});
      return result;
    } catch(e) {
      const msg=e.message||String(e);
      health.set(s.name,{name:s.name,last_ms:-1,last_error:msg});
      if(cmd==='test_source') return [false,-1,0,msg];
      throw e;
    }
  }
  return {dispatch,matches};
})();
