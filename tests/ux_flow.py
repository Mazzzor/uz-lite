"""Offline interaction tests: real application UI; synthetic Tauri responses and media clock."""
import json
import re
import unittest
from pathlib import Path
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1] / "frontend"
BRIDGE = """
window.calls=[]; window.item={source:"demo",id:"42",name:"测试影片",pic:"",remarks:"",type_name:"剧情",year:"2026"};
window.state={sources:[{name:'demo',label:'测试源',enabled:true,api:'https://demo.invalid'}],history:[{...item,key:'demo|42|第5集',progress:.55}],favorites:[{...item,key:'demo|42',progress:0}],settings:{font_scale:1,volume:1,history:true,block_classes:[],tv_mode:false,ad_filter:false},parses:[]};
window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
calls.push([cmd,args]);
// 允许单个测试在路由表里插桩：app.js 第 2 行就把 invoke 抓成 const 了，
// 事后替换 __TAURI_INTERNALS__.invoke 对已加载的页面无效，
// 所以桩必须挂在桥接内部这一层。
if(window.route&&window.route[cmd])return window.route[cmd](args);
switch(cmd){
case "resolve_play_url":return window.resolveSample(args.url);
case "get_state":return structuredClone(state);
case "home":
 if(args?.sourceName==="slow")await new Promise(r=>window.releaseSlow=r);
 return state.sources.length?[{...item,source:args?.sourceName||'demo'}]:[];
case "source_health":return [{name:"demo",last_ms:-1,last_error:"超时",fail:1}];
case "search":if(args.wd=='AAA')await new Promise(r=>setTimeout(r,650));
 if(args.sourceName&&args.sourceName!=='demo')return [{...item,source:args.sourceName,name:args.wd+'·'+args.sourceName}];
 return [{...item,source:args.sourceName||'demo',name:args.wd}];
case "search_unsupported":return [];
case "detail":if(!args.id)return null;return {vod_pic:'',vod_name:item.name,vod_play_from:"A$$$B",vod_content:"简介"};
case "classes":return [{type_id:'1',type_name:'电影'}];
case "browse":return {items:args.page==1?[item]:[],pagecount:0};
case "imgcache_stats":return [0,0];
case "play_lines":if(window.slow)await new Promise(r=>setTimeout(r,500));return ['A','B'].map(name=>({name,episodes:[1,2,3,4,5].map(i=>({title:'第'+i+'集',url:'https://mock.invalid/ep'+i+(window.extension||'.mp4')}))}));
case "clear_history":state.history=[];return;
case "del_history":state.history=state.history.filter(x=>x.key!==args.key);return;
case "del_favorite":state.favorites=state.favorites.filter(x=>x.key!==args.key);return;
case "add_favorite":state.favorites.push(args.r);return;
case "add_history":state.history=[args.r,...state.history.filter(r=>r.source!==args.r.source||r.id!==args.r.id)];return;
case "set_settings":state.settings=args.s;return;
case "set_auto_next":state.settings.auto_next=args.enabled;return;
case "import_tvbox":state.sources.push({name:'second',api:'https://demo.invalid',enabled:true});return {added:1,skipped:0};
case "probe_source_urls":return {base:args.api,best:null,candidates:[],message:'所有候选接口都无法列出影片'};
case "adapt_source":{const s=state.sources.find(x=>x.name===args.sourceName)||{};return {name:args.sourceName,url:s.api||'',format:s.format||'auto',updated:false,search_supported:false,message:'已是最佳接口'};}
case "storage_status":return {error:null,has_backup:false,backup_mtime_ms:null,data_dir:"C:/mock/UZLite"};
case "restore_backup":return;
case "export_library":return JSON.stringify({format:"uzlite-library",version:1,exported_at:1,state:structuredClone(state)});
case "import_library":return {sources:state.sources.length,parses:state.parses.length,favorites:state.favorites.length,history:state.history.length};
case "set_sources":if(window.rejectSave)throw Error('磁盘不可写');state.sources=structuredClone(args.sources);return;
case "storage_error":case "set_volume":case "imgcache_clear":case "reorder_sources":case "set_parses":
case "update_progress":case "update_apply":return;
case "version":return "1.8.15";
case "update_check":return {current:"1.8.15",latest:"1.8.15",has_update:false,notes:"",html_url:"",published_at:"",asset_name:"",asset_url:"",asset_size:0,asset_md5:null};
case "update_download_state":return {phase:"idle",downloaded:0,total:0,message:""};
default:throw Error('unexpected command: '+cmd);
}}};
// Control media timing without downloading or decoding real video.
const m=HTMLMediaElement.prototype;
Object.defineProperties(m,{
 duration:{get(){return 1000}},
 currentTime:{get(){return this._t||0},set(v){this._t=v}},
 src:{set(url){this.setAttribute('data-play',url)},get(){return this.dataset.play||''}}
});
m.load=function(){this._t=0;delete this.dataset.play};
m.play=async function(){this.dispatchEvent(new Event('loadedmetadata'))};
m.pause=function(){};
"""


def local_only(route):
    parts = urlsplit(route.request.url)
    if parts.scheme == "https" and parts.netloc == "mock.invalid":
        rel = unquote(parts.path).lstrip("/")
        target = (ROOT / rel).resolve()
        try:
            target.relative_to(ROOT.resolve())
        except ValueError:
            route.abort()
            return
        if rel and target.is_file():
            route.fulfill(path=target)
            return
    route.abort()


class Flows(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.pw = sync_playwright().start()
        cls.browser = cls.pw.chromium.launch(channel="msedge", headless=True, chromium_sandbox=True)

    @classmethod
    def tearDownClass(cls):
        cls.browser.close()
        cls.pw.stop()

    def setUp(self):
        self.p = self.browser.new_page(viewport={"width":900,"height":600})
        self.addCleanup(self.p.close)
        self.p.set_default_timeout(1800)
        self.errors = []
        self.p.on("pageerror", lambda err: self.errors.append(str(err)))
        self.p.on("dialog", lambda d: d.accept())
        self.p.route("**/*", local_only)
        self.p.add_init_script(BRIDGE)
        self.p.goto("https://mock.invalid/index.html")
        self.p.wait_for_selector(".card:not(.skeleton)")
        self.js = self.p.evaluate
        self.click = self.p.click

    def tearDown(self):
        self.assertEqual(self.errors, [])

    def nav(self, tab):
        self.click(f'nav [data-nav="{tab}"]')

    def play(self):
        self.click(".card")
        self.click("#play-btn")

    def test_drag_controls_but_keep_copy_and_sort(self):
        p = self.p
        def drag_text(selector, selectable=False):
            target = p.locator(selector).first
            target.scroll_into_view_if_needed()
            box = target.bounding_box()
            x, y = box['x'], box['y'] + box['height']/2
            self.js("getSelection().removeAllRanges()")
            p.mouse.move(x+2, y)
            p.mouse.down()
            try:
                p.mouse.move(x+box['width']+8, y, steps=6)
                self.assertEqual(bool(self.js("getSelection().toString()")), selectable, selector)
            finally:
                p.mouse.up()
        drag_text('nav button')
        drag_text('.card .name')
        self.nav('home')
        self.click('.card')
        drag_text('.synopsis', True)
        self.nav('search')
        p.fill('#kw','可以复制')
        p.press('#kw','Control+a')
        self.assertEqual(self.js('getSelection().toString()'),'可以复制')
        self.js("state.sources.push({...state.sources[0],name:'second',label:'第二源'})")
        self.nav('settings')
        p.drag_and_drop('#srcs [data-idx="0"] .drag','#srcs [data-idx="1"]')
        p.wait_for_function("state.sources[0].name==='second'")
        self.assertFalse(self.js("getSelection().toString()"))
        self.click('[data-edit="0"]')
        p.press('dialog [name=api]','Control+a')
        self.assertEqual(self.js("getSelection().toString()"),'https://demo.invalid')

    def test_drag_player_sliders(self):
        self.play()
        p = self.p
        self.js('plShowCtrl(true)')
        p.locator('#pl-progress').wait_for(state='visible')
        p.locator('#pl-progress').hover()
        for selector, value in [('#pl-progress','PL.video.currentTime/1000'),('#pl-vol','PL.video.volume')]:
            box = p.locator(selector).bounding_box()
            x,y,w = box['x'],box['y']+box['height']/2,box['width']
            p.mouse.move(x+.2*w,y)
            p.mouse.down()
            p.mouse.move(x+.75*w,y+33,steps=6)
            p.mouse.up()
            self.assertAlmostEqual(self.js(value),.75,delta=.03)
            self.assertFalse(self.js('getSelection().toString()'))
            p.mouse.click(x+.1*w,y,button='right')
            self.assertAlmostEqual(self.js(value),.75,delta=.03)
            self.assertFalse(p.locator(selector+'.drag').count())

    def test_drag_touch_and_cancel(self):
        self.play()
        p = self.p
        self.js('plShowCtrl(true)')
        p.locator('#pl-progress').hover()
        box = p.locator('#pl-progress').bounding_box()
        session = p.context.new_cdp_session(p)
        def touch(kind, fraction=None):
            points = [] if fraction is None else [dict(x=box['x']+fraction*box['width'],y=box['y']+2)]
            session.send('Input.dispatchTouchEvent',dict(type=kind,touchPoints=points))
        touch('touchStart',.15)
        touch('touchMove',.65)
        touch('touchCancel')
        self.assertAlmostEqual(self.js('PL.video.currentTime'),650,delta=10)
        self.assertFalse(p.locator('#pl-progress.drag').count())
        self.assertFalse(self.js('getSelection().toString()'))
        touch('touchStart',.25)
        touch('touchEnd')
        self.assertAlmostEqual(self.js('PL.video.currentTime'),250,delta=10)

    def test_audit_cover_dedup_and_retry(self):
        self.js("window.route={cover:async()=>{throw Error('offline')}}")
        self.assertEqual(self.js("Promise.all([coverSrc('retry'),coverSrc('retry')])"),['',''])
        self.assertEqual(self.js("calls.filter(([c])=>c==='cover').length"),1)
        self.js("route.cover=async()=> 'data:image/png;base64,ok'")
        self.assertTrue(self.js("coverSrc('retry')"))

    def test_audit_empty_source_clears_categories(self):
        self.js("""STATE.sources.push({...item,name:'empty',enabled:true});
          window.route={classes:({sourceName})=>sourceName==='empty'?[]:[{type_id:7,type_name:'动作'}]}""")
        self.nav('cat')
        self.p.wait_for_selector('#cat-body .card:not(.skeleton)')
        self.p.select_option('#cat-src','empty')
        self.assertFalse(self.p.locator('#cat-list button').count())
        self.assertEqual(self.p.inner_text('#cat-sub'),'')
        self.assertEqual(self.js("calls.find(([cmd])=>cmd==='browse')[1].typeId"),'7')

    def test_audit_pager_rejects_invalid_number(self):
        self.nav('cat')
        self.p.fill('#pg-input','1.8')
        self.click('#pg-go')
        self.assertEqual(self.js("calls.filter(([cmd])=>cmd==='browse').length"),1)

    def test_audit_search_ime_and_clearing(self):
        self.nav('search')
        self.p.fill('#kw','拼音')
        self.js("$('#kw').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',isComposing:true,bubbles:true}))")
        self.assertFalse(self.js("calls.some(([c])=>c==='search')"))
        self.p.fill('#kw','AAA')
        self.p.press('#kw','Enter')
        self.p.fill('#kw','')
        self.p.wait_for_timeout(750)
        self.assertFalse(self.p.inner_text('#result'))

    def test_audit_detail_updates_resume_and_history(self):
        self.play()
        self.click('#episodes button:first-child')
        self.js("PL.video.dispatchEvent(new Event('playing')); PL.video.currentTime=240")
        self.click('#p-back')
        self.js("library.ready()")
        self.assertIn('第1集',self.p.inner_text('#play-btn'))
        self.nav('history')
        self.assertIn('24%',self.p.inner_text('#recs'))
        self.assertEqual(self.p.locator('#recs .info').count(),1)

    def test_audit_remove_unavailable_favorite(self):
        self.js('window.route={detail:()=>null}')
        self.nav('fav')
        self.click('.card')
        self.click('#fav-btn')
        self.click('#detail-back')
        self.assertEqual(self.p.locator('.card').count(),0)
        self.assertEqual(self.js('state.history.length'),1)

    def test_audit_zero_volume_and_shortcuts(self):
        self.play()
        self.js("PL.video.volume=.42;PL.video.volume=0; PL.video.muted=true; $('#pl-mute').click()")
        self.assertTrue(self.js("!PL.video.muted && PL.video.volume>0"))
        self.p.keyboard.press('Control+m')
        self.assertFalse(self.js("PL.video.muted"))
        self.p.keyboard.press('m')
        self.assertTrue(self.js('PL.video.muted'))

    def test_audit_loop_does_not_leak_to_next_movie(self):
        self.play()
        self.js('PL.video.loop=true; episodeControls.refresh()')
        self.click('#p-back')
        self.nav('home')
        self.play()
        self.assertFalse(self.js('PL.video.loop'))
        self.assertEqual(self.p.get_attribute('#pl-auto','aria-pressed'),'true')

    def test_audit_seek_during_cache_start(self):
        self.js("""() => {
          window.route={seg_begin:()=>new Promise(r=>window.finishSeg=r),seg_end:()=>true,
            seg_prioritize:()=>true,seg_progress:()=>[0,3,0,0,false,0],seg_ranges:()=>[]};
          window.t=new SegTrack(PL.video,0);
          t.attach({live:false,fragments:[0,1,2].map(i=>({sn:i,type:'main',
            url:'https://media.invalid/'+i,duration:3,start:i*3}))},0);
          for(const x of [3,7]) { PL.video.currentTime=x; PL.video.dispatchEvent(new Event('seeking')); }
          finishSeg('delayed');
          return t.current.ready;
        }""")
        self.assertEqual(self.js("calls.filter(([c])=>c==='seg_prioritize').map(x=>x[1].sn)"),[2])
        self.js('t.stop()')

    def test_audit_settings_failure_rolls_back(self):
        self.js("window.route={set_settings:()=>Promise.reject('写入失败')}")
        self.nav('settings')
        self.assertTrue(self.p.is_checked('#hist'))
        self.click('#hist')
        self.p.wait_for_function("$('#toast').textContent.includes('未保存')")
        self.assertTrue(self.p.is_checked('#hist'))
        self.assertTrue(self.js('STATE.settings.history'))

    def test_audit_double_delete_does_not_delete_neighbor(self):
        self.js("""state.sources.push({...state.sources[0],name:'second'});
            window.route={set_sources:({sources})=>new Promise(r=>window.doneSave=()=>{state.sources=sources;r()})}""")
        self.nav('settings')
        self.p.wait_for_selector('[data-rm="0"]')
        self.js("""() => {const btn=$('[data-rm="0"]');btn.click();btn.click()}""")
        self.assertEqual(self.js("calls.filter(([c])=>c==='set_sources').length"),1)
        self.js("doneSave()")
        self.assertEqual(self.js('state.sources.map(s=>s.name)'),['second'])

    def test_audit_parse_count_after_last_delete(self):
        self.js("state.parses=[{name:'test',template:'https://test.invalid/?url={url}',enabled:false}]")
        self.nav('settings')
        self.click('[data-prm="0"]')
        self.assertEqual(self.p.inner_text('#parse-total'),'0 个')

    def test_audit_cache_action_after_navigation(self):
        self.js('window.route={imgcache_clear:()=>new Promise(r=>window.doneClear=r)}')
        self.nav('settings')
        self.click('#clr-img')
        self.nav('search')
        self.js('doneClear()')
        self.p.wait_for_timeout(80)
        self.assertTrue(self.p.is_visible('#kw'))

    def test_audit_slow_save_then_reopen_settings(self):
        self.js("""window.route={set_settings:({s})=>new Promise(r=>window.releasePrefs=()=>{state.settings=s;r()})}""")
        self.nav('settings')
        self.p.fill('#auto-delay','13')
        self.p.press('#auto-delay','Tab')
        self.nav('search')
        self.nav('settings')
        self.js('releasePrefs()')
        self.assertEqual(self.p.input_value('#auto-delay'),'13')

    def test_audit_separate_parser_deletions(self):
        self.js("""state.parses=['one','two'].map(name=>({name,enabled:true,template:'https://demo.invalid/?url={url}'}));
            window.route={set_parses:({parses})=>new Promise(r=>window.releaseParse=()=>{state.parses=parses;r()})}""")
        self.nav('settings')
        self.p.wait_for_selector('[data-prm="0"]')
        self.js("""() => {const btn=$('[data-prm="0"]');btn.click();btn.click()}""")
        self.assertEqual(self.js("calls.filter(([c])=>c==='set_parses').length"),1)
        self.js('releaseParse()')
        self.assertEqual(self.js('state.parses.map(p=>p.name)'),['two'])

    def finish(self):
        self.js("""() => {
            const v=PL.video; v.dispatchEvent(new Event('playing')); v.currentTime=v.duration;
            v.dispatchEvent(new Event('ended'));
        }""")

    def test_auto_next_stays_on_line_and_records_played_episodes(self):
        self.p.clock.install()
        self.play()
        self.p.select_option('#p-line','1')
        self.click('#episodes button:first-child')
        self.finish()
        self.assertTrue(self.p.is_visible('#up-next'))
        self.assertIn('第2集', self.p.inner_text('#up-next'))
        self.js("library.ready()")
        self.assertEqual(self.js("state.history[0].progress"),1)
        self.p.clock.fast_forward(5100)
        self.assertIn("第2集",self.p.inner_text('#p-title'))
        self.assertEqual(self.p.input_value('#p-line'),'1')
        self.assertEqual(self.js('PL.video.currentTime'),0)
        self.assertTrue(self.js("state.history[0].key.endsWith('第1集')"))
        self.js("PL.video.dispatchEvent(new Event('playing')); library.ready()")
        self.assertTrue(self.js("state.history[0].key.endsWith('第2集') && state.history[0].line==='B'"))
        self.assertEqual(self.js("state.history.length"),1)
        self.assertEqual(self.js("STATE.history.length"),1)
        self.assertEqual(self.js("STATE.history[0].progress"),0)

    def set_delay(self, seconds):
        self.nav('settings')
        self.p.fill('#auto-delay',str(seconds))
        self.p.press('#auto-delay','Tab')
        self.p.wait_for_function('s=>STATE.settings.auto_next_delay===s',arg=seconds)
        self.nav('home')

    def test_delay_custom_countdown_and_zero(self):
        self.p.clock.install()
        self.set_delay(12)
        self.play()
        self.click('#episodes button:first-child')
        self.finish()
        self.assertIn('12 秒',self.p.inner_text('#up-time'))
        self.p.clock.fast_forward(6000)
        self.assertTrue(self.p.is_visible('#up-next'))
        self.p.clock.fast_forward(6100)
        self.assertIn('第2集',self.p.inner_text('#p-title'))
        self.click('#p-back')
        self.set_delay(0)
        self.play()
        self.click('#episodes button:first-child')
        self.finish()
        self.assertFalse(self.p.is_visible('#up-next'))
        self.assertIn('第2集',self.p.inner_text('#p-title'))

    def test_delay_invalid_values_do_not_save(self):
        self.nav('settings')
        self.assertEqual(self.p.input_value('#auto-delay'),'5')
        for bad in ('-1','1.5','601',''):
            self.p.fill('#auto-delay',bad)
            self.p.press('#auto-delay','Tab')
            self.assertEqual(self.p.input_value('#auto-delay'),'5')
        self.assertFalse(self.js("calls.some(([c])=>c==='set_settings')"))

    def test_history_one_movie_one_row_latest_not_highest_episode(self):
        self.play()
        self.click('#episodes button:nth-child(2)')
        self.js("""() => {
          const v=PL.video; v.dispatchEvent(new Event('playing')); v.currentTime=362;
          v.dispatchEvent(new Event('pause')); return library.ready()
        }""")
        self.click('#p-back')
        self.nav('history')
        self.assertEqual(self.p.locator('#recs .list-row').count(),1)
        self.assertIn('第2集', self.p.inner_text('#recs'))
        self.assertNotIn('第5集', self.p.inner_text('#recs'))
        self.click('#recs .info')
        self.assertIn('第2集',self.p.inner_text('#p-title'))
        self.assertAlmostEqual(self.js('PL.video.currentTime'),362)
        self.click('#p-back')
        self.click('#recs .del')
        self.assertEqual(self.p.locator('#recs .list-row').count(),0)
        self.assertEqual(self.js('STATE.favorites.length'),1)

    def test_cancel_now_and_last_episode(self):
        self.p.clock.install()
        self.play()
        self.finish()
        self.assertFalse(self.p.is_visible('#up-next'))
        self.assertTrue(self.js("document.querySelector('#pl-next').disabled"))
        self.click('#episodes button:first-child')
        self.finish()
        self.click('#up-cancel')
        self.p.clock.fast_forward(6000)
        self.assertIn('第1集',self.p.inner_text('#p-title'))
        self.click('#episodes button:first-child')
        self.finish()
        self.click('#up-now')
        self.p.clock.fast_forward(6000)
        self.assertIn('第2集',self.p.inner_text('#p-title'))
        self.assertEqual(self.js("document.querySelector('#episodes .active').dataset.i"),'1')

    def test_pending_next_cannot_overwrite_new_episode_or_reopen(self):
        self.p.clock.install()
        self.play()
        self.click('#episodes button:first-child')
        self.finish()
        self.click('#episodes button:nth-child(3)')
        self.p.clock.fast_forward(6000)
        self.assertIn('第3集',self.p.inner_text('#p-title'))
        self.finish()
        self.p.select_option('#p-line','1')
        self.p.clock.fast_forward(6000)
        self.assertIn('第3集',self.p.inner_text('#p-title'))
        self.finish()
        self.click('#p-back')
        self.p.clock.fast_forward(6000)
        self.assertFalse(self.p.is_visible('#player'))
        self.assertFalse(self.js("!!PL.video.src"))

    def test_auto_next_preference_and_replay(self):
        self.play()
        self.click('#episodes button:first-child')
        self.finish()
        self.p.keyboard.press('Escape')
        self.assertFalse(self.p.is_visible('#up-next'))
        self.assertTrue(self.p.is_visible('#player'))
        self.click('#episodes button:first-child')
        self.finish()
        self.js("PL.video.dispatchEvent(new Event('play'))")
        self.assertFalse(self.p.is_visible('#up-next'))
        self.js("document.querySelector('#pl-auto').click()")
        self.assertFalse(self.js("state.settings.auto_next"))
        self.click('#episodes button:first-child')
        self.finish()
        self.assertFalse(self.p.is_visible('#up-next'))
        self.click('#p-back')
        self.nav('settings')
        self.assertFalse(self.p.is_checked('#auto-next'))
        self.p.check('#auto-next')
        self.assertTrue(self.js("state.settings.auto_next"))

    def test_auto_next_ignores_loop_and_single_episode(self):
        self.play()
        self.click('#episodes button:first-child')
        self.js("PL.video.loop=true")
        self.finish()
        self.assertFalse(self.p.is_visible('#up-next'))
        self.click('#p-back')
        self.js("""() => {
            PL.video.loop=false;
            window.route={play_lines:()=>[{name:'特辑',episodes:[{title:'全集',url:'https://mock.invalid/one.mp4'}]}]};
            STATE.history=[];
        }""")
        self.click('#play-btn')
        self.finish()
        self.assertFalse(self.p.is_visible('#up-next'))
        self.assertTrue(self.js("document.querySelector('#pl-next').hidden"))

    def test_reversed_episode_order_and_shortcuts(self):
        self.js("""() => {
            window.route={play_lines:()=>[{name:'逆序',episodes:[3,2,1].map(i=>({title:'第'+i+'集',url:'https://mock.invalid/'+i+'.mp4'}))}]};
            STATE.history=[];
        }""")
        self.play()
        self.click('#episodes button:last-child')
        self.p.keyboard.press(']')
        self.assertIn('第2集',self.p.inner_text('#p-title'))
        self.p.keyboard.press('[')
        self.assertIn('第1集',self.p.inner_text('#p-title'))
        self.finish()
        self.assertIn('第2集',self.p.inner_text('#up-next'))

    def use_parser(self):
        self.js("""() => {
          STATE.parses=[{enabled:true}];
          window.extension='.M3U8?sig=a&b=1';
          window.resolveSample=()=>({url:'https://parser.invalid/play.php?sig=x',manifest:'#EXTM3U'});
          window.loads=[];
          window.Hls=class {
            static isSupported(){return true}
            static DefaultConfig={loader:class {}};
            static Events={MANIFEST_PARSED:'parsed',LEVEL_LOADED:'level',ERROR:'error',FRAG_LOADED:'fragloaded',FRAG_BUFFERED:'fragbuffered'};
            static ErrorTypes={NETWORK_ERROR:'network',MEDIA_ERROR:'media'};
            constructor(options){this.options=options;this.handlers={};loads.push(this)}
            on(event,handler){this.handlers[event]=handler}
            attachMedia(v){this.v=v}
            loadSource(url){this.url=url}
            parsed(){this.handlers.parsed()}
            frag(){this.handlers.fragloaded?.()}
            fail(){this.handlers.error(null,{fatal:true,type:'network',details:'manifestLoadError'})}
            startLoad(){this.retries=(this.retries||0)+1}
            destroy(){this.destroyed=true}
          }
        }""")

    def test_network_error_reports_input_not_signed_url(self):
        self.use_parser()
        self.play()
        self.js("""loads[0].fail();loads[1].handlers.error(null,{type:'network',fatal:true,
            details:'keyLoadError',response:{code:503,url:'https://demo.invalid/?sig=PRIVATE'}})""")
        message = self.p.inner_text('#stage-text')
        self.assertIn('解密密钥',message)
        self.assertIn('503',message)
        self.assertNotIn('PRIVATE',message)
        self.assertIn('视频初始化',self.js("hlsNetworkReason({frag:{sn:'initSegment'}})"))
        self.assertIn('序号 77',self.js("hlsNetworkReason({frag:{sn:77}})"))
        self.assertIn('清单超时',self.js("hlsNetworkReason({details:'manifestLoadTimeOut'})"))

    def test_recovery_limited_to_current_playlist_and_drops_late_key(self):
        self.use_parser()
        self.play()
        self.js("""() => {
          window.route={seg_begin:()=> 's',seg_end:()=>true,seg_progress:()=>[1,1,50,0,true,0],
            seg_ranges:()=>[[0,1]],seg_support:()=>new Promise(r=>window.finishKey=r)};
          window.track=new SegTrack(PL.video,0);
          const url='https://media.invalid/1.key';
          const frag={sn:32,type:'main',level:0,start:0,duration:2,url:'https://media.invalid/1.ts',
            decryptdata:{method:'AES-128',uri:url}};
          track.attach({fragments:[frag]},0);
          window.ctx={type:'key',url,frag};
          window.waitKey=track.recover(ctx);
        }""")
        self.p.wait_for_function('!!window.finishKey')
        self.assertIsNone(self.js("track.recover(ctx)"))
        self.assertIsNone(self.js("track.recover({...ctx,url:'https://media.invalid/unlisted.key'})"))
        self.assertEqual(self.js("calls.filter(([k])=>k==='seg_support').length"),1)
        self.assertIsNone(self.js("() => {track.stop(); finishKey(Array(16).fill(42)); return waitKey}"))

    def test_seg_identity_and_encrypted_sequence(self):
        self.use_parser()
        self.play()
        self.js("""() => {
          window.route={seg_begin:()=> 'test', seg_progress:()=>[0,2,0,3,false,0]};
          window.track=new SegTrack(PL.video,0);
          window.fragments=[41,42].map((sn,i)=>({sn,level:1,type:'main',duration:4,start:i*4,
            url:'https://media.invalid/'+sn+'.ts?k=1',decryptdata:{method:'AES-128'}}));
          track.attach({live:false,fragments},1);
          window.match=f=>track.lookup({frag:f,url:f.url,type:'media-fragment'});
        }""")
        self.assertEqual(self.js("match(fragments[0])"),0)
        self.assertEqual(self.js("match(fragments[1])"),1)
        for change in ["level:2","url:'https://media.invalid/other.ts'","type:'audio'","sn:0"]:
            self.assertEqual(self.js("match({...fragments[0],"+change+"})"),-1)
        self.js("track.stop()")

    def test_seg_contiguous_buffer_and_seek(self):
        self.assertEqual(self.js("segAhead([[0,12],[20,30]],8)"),4)
        self.assertEqual(self.js("segAhead([[0,12],[20,30]],16)"),0)
        self.assertEqual(self.js("segAhead([[0,12],[20,30]],21)"),9)

    def test_seg_stale_session_is_disposed(self):
        self.use_parser()
        self.play()
        self.js("""() => {
          window.route={seg_begin:()=>new Promise(r=>window.finishSeg=r),seg_end:()=>true};
          const t=new SegTrack(PL.video,0);
          t.attach({live:false,fragments:[{sn:1,type:'main',url:'https://media.invalid/1',duration:3,start:0}]},0);
          t.stop();
          finishSeg('late');
        }""")
        self.p.wait_for_function("calls.some(([cmd,a])=>cmd==='seg_end' && a.id==='late')")
        self.assertFalse(self.js("!!segSession"))

    def test_parser_dynamic_manifest_and_thumbnails(self):
        self.use_parser()
        self.play()
        self.assertTrue(self.js("loads[0]?.url===resolveSample().url && THUMB.url===loads[0].url"))
        self.js("loads[0].parsed(); THUMB.pending=20; void thumbGrab()")
        self.assertTrue(self.js("loads[1].url===loads[0].url && !!loads[1].options.pLoader"))
        self.assertEqual(self.js("PL.video.currentTime"),550)

    def test_parser_fatal_falls_back_once_with_progress(self):
        self.use_parser()
        self.play()
        self.js("loads[0].parsed(); PL.video.dispatchEvent(new Event('playing')); PL.video.currentTime=637; loads[0].fail(); loads[0].fail()")
        self.assertTrue(self.js("loads.length===2 && loads[1].url.includes('ep5.M3U8') && loads[0].destroyed"))
        self.js("loads[1].parsed()")
        self.assertEqual(self.js("PL.video.currentTime"),637)
        self.js("loads[1].fail();loads[1].fail()")
        self.assertIn("播放失败",self.p.inner_text("#stage-text"))
        self.assertEqual(self.js("calls.filter(x=>x[0]==='resolve_play_url').length"),1)

    def test_parser_late_result_cannot_replace_next_episode_or_reopen(self):
        self.use_parser()
        self.js("void (window.resolveSample=url=>new Promise(r=>(window.pending??=[]).push(r)))")
        self.play()
        self.click("#episodes button:first-child")
        self.js("pending[0](null); pending[1](null)")
        self.assertTrue(self.js("loads.length===1 && loads[0].url.includes('ep1.M3U8')"))
        self.click("#episodes button:last-child")
        self.click("#p-back")
        self.js("pending[2](null)")
        self.assertTrue(self.js("loads.length===1 && !PL.srcURL"))

    def test_parser_error_uses_original(self):
        self.use_parser()
        self.js("void (window.resolveSample=()=>Promise.reject(Error('offline')))")
        self.play()
        self.assertTrue(self.js("loads[0].url.includes('ep5.M3U8')"))

    def test_parser_does_not_forward_mp4(self):
        self.use_parser()
        self.js("window.extension='.mp4?title=demo.m3u8'")
        self.play()
        self.assertFalse(self.js("calls.some(x=>x[0]==='resolve_play_url')"))
        self.assertTrue(self.js("PL.video.src.includes('.mp4') && !loads.length"))

    def test_parser_video_error_and_startup_timeout(self):
        self.use_parser()
        self.js("void (window.resolveSample=()=>({url:'https://parser.invalid/clip.mp4',manifest:null}))")
        self.play()
        self.js("PL.video.dispatchEvent(new Event('error'))")
        self.assertTrue(self.js("loads[0].url.includes('ep5.M3U8')"))
        self.p.clock.install()
        self.click("#episodes button:first-child")
        self.p.clock.fast_forward(6000)
        self.assertTrue(self.js("loads.length===2 && loads[1].url.includes('ep1.M3U8')"))

    def test_parser_slow_but_loading_is_not_killed_at_5s(self):
        self.use_parser()
        self.click(".card")
        self.p.clock.install()
        self.click("#play-btn")
        self.p.clock.fast_forward(4000)
        self.assertTrue(self.js("loads.length===1"))
        self.js("loads[0].frag()")            # 分片已下载/入缓冲 = 真实进展
        self.p.clock.fast_forward(4000)       # 累计 8s，超过旧的固定 5s
        self.assertTrue(self.js("loads.length===1 && !loads[0].destroyed"))
        self.js("loads[0].parsed(); PL.video.dispatchEvent(new Event('playing'))")
        self.p.clock.fast_forward(30000)
        self.assertTrue(self.js("loads.length===1 && loads[0].url===resolveSample().url"))

    def test_playing_then_fragments_do_not_restart_timeout(self):
        self.use_parser()
        self.click(".card")
        self.p.clock.install()
        self.click("#play-btn")
        self.js("loads[0].parsed(); PL.video.dispatchEvent(new Event('playing'))")
        self.js("loads[0].frag(); loads[0].handlers.fragbuffered()")
        self.p.clock.fast_forward(5100)
        self.assertTrue(self.js("loads.length===1 && playback.started && !loads[0].destroyed"))
        self.js("PL.video.dispatchEvent(new Event('waiting')); PL.video.dispatchEvent(new Event('canplay'))")
        self.p.clock.fast_forward(3600000)
        self.assertTrue(self.js("loads.length===1 && playback.started && !loads[0].destroyed"))

    def test_playing_then_bytes_past_deadline_and_pause(self):
        self.use_parser()
        self.click(".card")
        self.p.clock.install()
        self.click("#play-btn")
        self.js("loads[0].parsed(); PL.video.dispatchEvent(new Event('playing'))")
        for _ in range(9):
            self.js("playback.track.onProgress()")
            self.p.clock.fast_forward(4000)
            self.assertTrue(self.js("loads.length===1 && !loads[0].destroyed"))
        self.js("PL.video.dispatchEvent(new Event('pause')); playback.track.onProgress()")
        self.p.clock.fast_forward(60000)
        self.assertTrue(self.js("loads.length===1 && playback.started"))
        self.js("PL.video.currentTime=612; loads[0].fail(); loads[1].parsed()")
        self.assertEqual(self.js('PL.video.currentTime'),612)
        self.assertIn('原线路', self.p.inner_text('#p-route'))
        self.assertIn('网络', self.p.get_attribute('#p-route','title'))

    def test_original_timeout_and_stale_parser_callbacks(self):
        self.use_parser()
        self.click(".card")
        self.p.clock.install()
        self.click("#play-btn")
        self.js("window.oldProgress=playback.track.onProgress")
        self.p.clock.fast_forward(5500)
        self.assertEqual(self.js("loads.length"),2)
        self.assertIn('进展', self.p.get_attribute('#p-route','title'))
        self.js("oldProgress(); loads[0].frag(); loads[0].fail()")
        self.p.clock.fast_forward(34000)
        self.assertTrue(self.js("loads.length===2 && !loads[1].destroyed"))
        self.p.clock.fast_forward(1500)
        self.assertIn('超时',self.p.inner_text('#stage-text'))
        self.assertTrue(self.js("loads.length===2 && loads[1].destroyed"))

    def test_parser_progress_still_bounded_by_total_wait(self):
        self.use_parser()
        self.click(".card")
        self.p.clock.install()
        self.click("#play-btn")
        for _ in range(9):                    # 每 4s 都有进展，但总是不起播（总上限 30s）
            self.p.clock.fast_forward(4000)
            if self.js("loads.length===1"):
                self.js("loads[0].frag()")
        self.assertTrue(self.js("loads.length===2 && loads[1].url.includes('ep5.M3U8')"))

    def test_seg_byte_progress_keeps_parser_alive(self):
        # 大分片经代理下载很慢：首片完成前已经有字节进来，不能被 5 秒看门狗误杀。
        self.use_parser()
        self.click(".card")
        self.p.clock.install()
        self.click("#play-btn")
        self.js("""() => {
          window.rx = 0;
          window.route = {
            seg_begin: () => 's1', seg_end: () => true, seg_ranges: () => [],
            seg_progress: () => { rx += 100; return [0, 1, rx, 1, false, 0]; },
          };
          playback.track.attach({live: false, fragments: [
            {sn: 0, type: 'main', url: 'https://media.invalid/0.ts', duration: 2, start: 0}]}, 0);
        }""")
        self.p.clock.fast_forward(4000)
        self.js("""(async () => {
          await playback.track.current.ready;
          await playback.track.poll(playback.track.current);
        })()""")
        self.p.clock.fast_forward(4000)       # 累计 8s：没有进展早就回退了
        self.assertTrue(self.js("loads.length===1 && !loads[0].destroyed"))
        self.assertGreater(self.js("rx"), 0)

    def test_open_and_remove_favorite(self):
        self.nav("fav")
        self.click(".card")
        self.assertTrue(self.p.locator("#play-btn").count())
        self.click("#fav-btn")
        self.nav("fav")
        self.assertEqual(self.p.locator(".card").count(), 0)

    def test_history_delete_does_not_touch_favorite(self):
        self.nav("history")
        self.click(".del")
        self.assertEqual(self.p.locator(".list-row").count(), 0)
        self.nav("fav")
        self.assertEqual(self.p.locator(".card").count(), 1)

    def test_no_history_if_disabled(self):
        self.nav("settings")
        self.p.uncheck("#hist")
        self.click("#save")
        self.nav("home")
        self.play()
        self.js("document.querySelector('#video').dispatchEvent(new Event('playing'))")
        self.click("#p-back")
        self.assertFalse(self.js("calls.some(([c])=>['add_history','update_progress'].includes(c))"))

    def test_records_play_intent_before_first_frame(self):
        self.play()
        self.js("library.ready()")
        self.assertTrue(self.js("state.history[0].key.endsWith('第5集') && state.history[0].line==='A'"))
        self.assertAlmostEqual(self.js("state.history[0].progress"),.55)
        self.js("""() => {
          const v=document.querySelector('#video');
          v.dispatchEvent(new Event('playing')); v.currentTime=300;
          v.dispatchEvent(new Event('pause')); return library.ready()
        }""")
        self.assertAlmostEqual(self.js("state.history[0].progress"),.3)

    def test_new_movie_recorded_when_player_opens(self):
        self.js("STATE.history=[]")
        self.play()
        self.js("library.ready()")
        self.assertTrue(self.js(
            "state.history.length===1 && state.history[0].key==='demo|42|第1集'"
            " && state.history[0].progress===0 && state.history[0].line==='A'"))

    def test_copy_current_episode_link(self):
        self.js("Object.defineProperty(navigator,'clipboard',{value:{writeText:async t=>{window.copied=t}},configurable:true})")
        self.play()
        self.click('#p-copy')
        self.assertEqual(self.js('window.copied'), 'https://mock.invalid/ep5.mp4')
        self.click('#episodes button:first-child')
        self.click('#p-copy')
        self.assertEqual(self.js('window.copied'), 'https://mock.invalid/ep1.mp4')

    def test_copy_keeps_original_link_when_parser_active(self):
        self.use_parser()
        self.js("Object.defineProperty(navigator,'clipboard',{value:{writeText:async t=>{window.copied=t}},configurable:true})")
        self.play()
        self.click('#p-copy')
        self.assertEqual(self.js('window.copied'), 'https://mock.invalid/ep5.M3U8?sig=a&b=1')

    def test_copy_disabled_until_episode_link_known(self):
        self.js("window.slow=true")
        self.click(".card")
        self.click("#play-btn")
        self.assertTrue(self.js("$('#p-copy').disabled"))
        self.p.wait_for_function("!$('#p-copy').disabled")
        self.js("Object.defineProperty(navigator,'clipboard',{value:{writeText:async t=>{window.copied=t}},configurable:true})")
        self.click('#p-copy')
        self.assertEqual(self.js('window.copied'), 'https://mock.invalid/ep5.mp4')

    def test_copy_still_works_after_playback_failed(self):
        self.use_parser()
        self.js("Object.defineProperty(navigator,'clipboard',{value:{writeText:async t=>{window.copied=t}},configurable:true})")
        self.play()
        self.js("loads[0].parsed(); loads[0].fail(); loads[1].fail()")
        self.assertIn("播放失败", self.p.inner_text("#stage-text"))
        self.assertTrue(self.js("!playback && playerSrc.includes('ep5.M3U8')"))
        self.click('#p-copy')
        self.assertEqual(self.js('window.copied'), 'https://mock.invalid/ep5.M3U8?sig=a&b=1')

    def test_copy_cleared_on_close_and_unmatched_line(self):
        self.play()
        self.assertTrue(self.js("!$('#p-copy').disabled && playerSrc==='https://mock.invalid/ep5.mp4'"))
        self.click('#p-back')
        self.assertTrue(self.js("!playerSrc && $('#p-copy').disabled"))

    def _reload_lines(self, prefix):
        # 覆盖 play_lines 桩：返回带新地址前缀的线路，用来证明刷新真的重新取了线路
        return ("window.route={play_lines:()=>{window.reloadCount=(window.reloadCount||0)+1;"
                "return ['A','B'].map(name=>({name,episodes:[1,2,3,4,5].map(i=>"
                "({title:'第'+i+'集',url:'https://mock.invalid/" + prefix + "'+i+'.mp4'}))}))}}")

    def test_reload_refetches_lines_and_keeps_episode_and_position(self):
        self.play()
        self.js("let v=document.querySelector('#video');v.dispatchEvent(new Event('playing'));v.currentTime=612")
        self.js(self._reload_lines('reloaded-'))
        self.click('#p-reload')
        self.p.wait_for_function("document.querySelector('#video').dataset.play==='https://mock.invalid/reloaded-5.mp4'")
        self.assertEqual(self.js('window.reloadCount'), 1)
        self.assertIn('第5集', self.p.inner_text('#p-title'))
        self.assertAlmostEqual(self.js("document.querySelector('#video').currentTime"), 612)
        self.assertEqual(self.js("$('#p-line').options[$('#p-line').value].textContent"), 'A')
        self.assertIn('已刷新当前线路', self.p.inner_text('#toast'))
        self.assertTrue(self.js("!$('#p-reload').disabled"))

    def test_reload_failure_keeps_playback_and_shows_reason(self):
        self.play()
        self.js("let v=document.querySelector('#video');v.dispatchEvent(new Event('playing'));v.currentTime=300")
        self.js("window.route={play_lines:()=>{throw Error('HTTP 403')}}")
        self.click('#p-reload')
        self.p.wait_for_function("$('#toast').textContent.includes('刷新失败')")
        self.assertIn('刷新失败：HTTP 403', self.p.inner_text('#toast'))
        self.assertTrue(self.js("!!playback && playback.src==='https://mock.invalid/ep5.mp4'"))
        self.assertEqual(self.js("document.querySelector('#video').dataset.play"), 'https://mock.invalid/ep5.mp4')
        self.assertIn('第5集', self.p.inner_text('#p-title'))
        self.assertTrue(self.js("!$('#p-reload').disabled"))

    def test_reload_recovers_after_initial_lines_error(self):
        self.js("window.route={play_lines:()=>{window.tries=(window.tries||0)+1;"
                "if(window.tries===1)throw Error('HTTP 403');"
                "return ['A'].map(name=>({name,episodes:[1,2,3,4,5].map(i=>"
                "({title:'第'+i+'集',url:'https://mock.invalid/re-'+i+'.mp4'}))}))}}")
        self.play()
        self.assertIn('未获取到播放线路：HTTP 403', self.p.inner_text('#stage-text'))
        self.click('#p-reload')
        self.p.wait_for_function("document.querySelector('#video').dataset.play==='https://mock.invalid/re-5.mp4'")
        self.assertEqual(self.js('window.tries'), 2)
        self.assertIn('第5集', self.p.inner_text('#p-title'))
        self.assertTrue(self.js("!$('#p-copy').disabled && playerSrc==='https://mock.invalid/re-5.mp4'"))

    def test_reload_ignores_stale_result_after_closing_player(self):
        self.js("window.slow=true")
        self.click(".card")
        self.click("#play-btn")
        self.p.wait_for_function("!$('#p-copy').disabled")
        self.js("window.route={play_lines:()=>new Promise(r=>setTimeout(()=>r([{name:'迟到的线路',episodes:[{title:'第1集',url:'https://mock.invalid/late.mp4'}]}]),300))}")
        self.click('#p-reload')
        self.click('#p-back')
        self.p.wait_for_timeout(450)
        self.assertTrue(self.js("$('#player').classList.contains('hidden') && !playback && !playerSrc && !PL.srcURL"))

    def test_history_resumes_exact_episode(self):
        self.nav("history")
        self.click(".list-row .info")
        if self.p.is_hidden("#player"):
            self.click("#play-btn")
        self.assertIn("第5集", self.p.inner_text("#p-title"))
        self.assertAlmostEqual(self.js("document.querySelector('#video').currentTime"), 550)

    def test_switch_line_keeps_episode_and_position(self):
        self.play()
        self.click("#episodes button:last-child")
        self.js("let v=document.querySelector('#video');v.dispatchEvent(new Event('playing'));v.currentTime=612")
        self.p.select_option("#p-line","1")
        self.assertIn("第5集", self.p.inner_text("#p-title"))
        self.assertAlmostEqual(self.js("document.querySelector('#video').currentTime"), 612)

    def test_clear_removes_resume(self):
        self.nav("history")
        self.click("#clr")
        self.nav("home")
        self.play()
        self.click("#episodes button:last-child")
        self.assertEqual(self.js("document.querySelector('#video').currentTime"), 0)

    def test_missing_cover_keeps_primary_action_visible(self):
        self.click(".card")
        box = self.p.locator("#play-btn").bounding_box()
        self.assertLess(box["y"]+box["height"], 600)

    def test_last_query_wins(self):
        self.nav("search")
        for kw in ("AAA","BBB"):
            self.p.fill("#kw",kw)
            self.p.press("#kw","Enter")
        self.p.wait_for_timeout(750)
        self.assertEqual(self.p.inner_text("#result .name"),"BBB")

    def test_global_search_runs_all_enabled_sources_concurrently(self):
        self.js("""() => {
          STATE.sources = Array.from({length:10}, (_,i)=>({
            name: i===0?'demo':'s'+i, label:'源'+i, enabled:true, api:'https://s'+i+'.invalid'
          }));
          state.sources = STATE.sources.map(x=>({...x}));
          window.searchInflight=0; window.searchMax=0; window.searchCalls=[];
          window.route={search:(args)=>{
            window.searchCalls.push(args);
            window.searchInflight++; window.searchMax=Math.max(window.searchMax, window.searchInflight);
            return new Promise(r=>setTimeout(()=>{
              window.searchInflight--;
              r([{...window.item, source:args.sourceName, name:'并发·'+args.sourceName}]);
            }, 300));
          }};
        }""")
        self.nav("search")
        self.p.fill("#kw", "并发")
        self.p.press("#kw", "Enter")
        self.p.wait_for_function(
            "document.querySelectorAll('#result .card:not(.skeleton)').length===10", timeout=5000)
        self.assertEqual(self.js("window.searchMax"), 10)
        self.assertGreater(self.js("window.searchMax"), 6)
        self.assertEqual(self.js("window.searchCalls.length"), 10)
        self.assertEqual(len({c["sourceName"] for c in self.js("window.searchCalls")}), 10)
        self.assertIn("并发·demo", self.p.inner_text("#result"))
        # Known-unsupported sources are filtered out before fan-out.
        self.js("""() => {
          window.route.search_unsupported = () => ['s9'];
          window.searchInflight=0; window.searchMax=0; window.searchCalls=[];
        }""")
        self.p.fill("#kw", "过滤")
        self.p.press("#kw", "Enter")
        self.p.wait_for_function(
            "document.querySelectorAll('#result .card:not(.skeleton)').length===9 && document.querySelector('#result .page-title small')?.textContent.includes('9 部影片')",
            timeout=5000)
        self.assertEqual(self.js("window.searchMax"), 9)
        self.assertNotIn("s9", [c["sourceName"] for c in self.js("window.searchCalls")])

    def test_detail_shows_filtered_line_count(self):
        self.js("window.route={detail:()=>({vod_pic:'',vod_name:item.name,vod_play_from:'A',vod_content:'简介'})}")
        self.click(".card")
        self.p.wait_for_selector("#play-btn")
        self.assertIn("线路：1 条", self.p.inner_text("#detail"))

    def test_return_restores_search(self):
        self.nav("search")
        self.p.fill("#kw","BBB")
        self.p.press("#kw","Enter")
        self.click(".card")
        self.click(".page-title button")
        self.assertTrue(self.p.locator("#kw").count())
        self.assertEqual(self.p.input_value("#kw"),"BBB")
        self.assertEqual(self.p.inner_text("#result .name"),"BBB")

    def test_empty_page_can_go_back(self):
        self.nav("cat")
        self.click("#pg-next")
        self.assertTrue(self.p.locator("#pg-prev").count())
        self.click("#pg-prev")
        self.assertEqual(self.p.inner_text("#cat-body .name"),"测试影片")

    def test_close_before_lines_arrive(self):
        self.js("window.slow=true")
        self.play()
        self.click("#p-back")
        self.p.wait_for_timeout(600)
        self.assertFalse(self.js("document.querySelector('#video').src"))

    def test_escape_exits_web_fullscreen_first(self):
        self.play()
        self.p.keyboard.press("w")
        self.p.keyboard.press("Escape")
        self.assertTrue(self.p.is_visible("#player"))
        self.assertFalse(self.p.locator("#stage.webfs").count())

    def test_audit_import_locks_until_new_lists_are_loaded(self):
        self.nav("settings")
        self.p.wait_for_selector("#imp-tvbox")
        self.js("""window.route={get_state:()=>new Promise(r=>window.finishImport=()=>r(structuredClone(state)))}""")
        with self.p.expect_file_chooser() as fc:
            self.click("#imp-tvbox")
        fc.value.set_files({"name":"test.json","mimeType":"application/json","buffer":b"{}"})
        self.p.wait_for_function("!!window.finishImport")
        self.assertTrue(self.js("['#srcs','#parses'].every(id=>$(id).closest('.setting-group').inert)"))
        self.js("finishImport()")
        self.p.wait_for_function("document.querySelectorAll('#srcs .src-item').length===2")
        self.assertFalse(self.js("$('#srcs').closest('.setting-group').inert"))

    def test_import_refreshes_categories(self):
        self.nav("settings")
        with self.p.expect_file_chooser() as fc:
            self.click("#imp-tvbox")
        fc.value.set_files({"name":"test.json","mimeType":"application/json","buffer":b"{}"})
        self.p.wait_for_function("document.querySelectorAll('#srcs .src-item').length===2")
        self.nav("cat")
        self.assertEqual(self.p.locator("#cat-src option").count(),2)

    def test_category_click_sends_that_category_id(self):
        """点不同分类必须发不同的 typeId，且列表要跟着变。

        回归自真实 bug：源站认的参数名是 `t` 而不是 `type_id`，后端一律
        按 `type_id` 传，结果所有分类都返回同一份全量列表——点哪个都一样。
        后端已改为自动探测参数名；这里守住前端这一半：**点哪个分类，
        发给后端的 typeId 就必须是哪个**，不能卡在第一个。
        """
        # 注意：必须通过 window.route 插桩，不能替换 __TAURI_INTERNALS__.invoke。
        # app.js 第 2 行是 `const invoke = window.__TAURI_INTERNALS__.invoke;`，
        # 加载时就抓走了引用，事后替换外层属性对已加载页面完全无效——
        # 这个坑会让测试看起来「跑了但没生效」，直接假绿。
        self.js("""() => {
          window.browseArgs = [];
          window.route = {
            classes: () => [
              {type_id: '6', type_name: '动作片', type_pid: '1'},
              {type_id: '7', type_name: '喜剧片', type_pid: '1'},
              {type_id: '8', type_name: '爱情片', type_pid: '1'},
              // 父分类：后端已过滤，但前端也要能兜住（不能显示、不能选中）
              {type_id: '1', type_name: '电影', type_pid: '0'},
            ],
            browse: (args) => {
              browseArgs.push(args.typeId);
              return {items: [{...window.item, name: '片-' + args.typeId}], pagecount: 1};
            },
          };
        }""")
        self.nav("cat")
        self.p.wait_for_selector("#cat-list button")
        # 父分类不显示
        labels = self.p.locator("#cat-list button").all_inner_texts()
        self.assertEqual(labels, ["动作片", "喜剧片", "爱情片"])
        # 首屏发的是第一个子分类
        self.p.wait_for_function("window.browseArgs.length >= 1")
        self.assertEqual(self.js("window.browseArgs[0]"), "6")
        # 点第二个分类：必须发 7，且列表跟着换
        self.p.locator("#cat-list button", has_text="喜剧片").click()
        self.p.wait_for_function("window.browseArgs.length >= 2")
        self.assertEqual(self.js("window.browseArgs.at(-1)"), "7")
        self.p.wait_for_selector("#cat-body .card")
        self.assertIn("片-7", self.p.inner_text("#cat-body"))
        # 点第三个：8
        self.p.locator("#cat-list button", has_text="爱情片").click()
        self.p.wait_for_function("window.browseArgs.at(-1) === '8'")
        self.assertIn("片-8", self.p.inner_text("#cat-body"))
        # 再点回第一个：不能因为「当前已是它」而漏发（catId 比较必须生效）
        self.p.locator("#cat-list button", has_text="动作片").click()
        self.p.wait_for_function("window.browseArgs.at(-1) === '6'")

    def test_not_claiming_source_is_online(self):
        self.assertNotIn("在线", self.p.inner_text("#src-count"))

    def test_keyboard_opens_card(self):
        self.p.locator(".card").first.focus()
        self.p.keyboard.press("Enter")
        self.assertTrue(self.p.locator("#play-btn").count())

    def test_home_continue_in_one_click(self):
        self.assertIn("继续观看",self.p.inner_text("#view"))
        self.click("#continue button")
        self.assertIn("第5集",self.p.inner_text("#p-title"))


    def test_fast_source_visible_before_slow_one(self):
        self.js("STATE.sources.unshift({name:'slow',enabled:true})")
        self.nav("home")
        self.p.wait_for_selector("#grid [data-src=demo]")
        self.assertEqual(self.p.locator("#grid [data-src=slow]").count(),0)
        self.assertTrue(self.js("!!window.releaseSlow"))
        self.js("releaseSlow()")
        self.p.wait_for_selector("#grid [data-src=slow]")
        self.assertEqual(self.p.locator("#grid .card").first.get_attribute("data-src"), "demo")

    def test_source_format_selection_roundtrip(self):
        self.nav("settings")
        self.click("[data-edit='0']")
        picker = "dialog select[name=format]"
        self.assertEqual(self.p.locator(picker).count(), 1)
        self.assertEqual(self.p.input_value(picker),"auto")
        for fmt in ("xml", "json", "auto"):
            self.p.select_option(picker,fmt)
            self.click("dialog [type=submit]")
            self.nav("home")
            self.nav("settings")
            self.click("[data-edit='0']")
            self.assertEqual(self.p.input_value(picker),fmt)

    def test_mixed_sources_share_host_and_keep_formats(self):
        self.nav("settings")
        for fmt in ('json','xml'):
            self.click('#add-src')
            self.p.fill('dialog [name=api]','https://dual.invalid/api.php/provide/vod')
            self.p.select_option('dialog [name=format]',fmt)
            self.click('dialog [type=submit]')
            self.p.wait_for_selector('dialog',state='detached')
        self.assertEqual(self.js("state.sources.slice(1).map(s=>[s.name,s.format])"),
                         [['dual.invalid','json'],['dual.invalid-xml','xml']])

    def test_manual_source_starts_blank_and_still_accepts_xml(self):
        self.nav("settings")
        self.click("#add-src")
        self.assertEqual(self.p.locator("#preset-xigua").count(),0)
        for field in ("name","api","group","label"):
            self.assertEqual(self.p.input_value(f"dialog [name={field}]"),"")
        self.assertEqual(self.p.input_value("dialog select[name=format]"),"auto")
        self.p.fill("dialog [name=api]","https://demo.invalid/vod/at/xml/")
        self.assertIn("XML",self.p.inner_text("#format-tip"))
        self.p.select_option("dialog [name=format]","xml")
        self.p.keyboard.press("Escape")
        self.assertEqual(self.p.locator("#srcs .src-item").count(),1)

    def test_scroll_starts_below_frame(self):
        self.nav("settings")
        self.p.wait_for_selector("#save")
        for width,height in [(900,600),(1280,800)]:
            self.p.set_viewport_size(dict(width=width,height=height))
            self.assertTrue(self.js('''()=>{const area=$('#content-scroll'),bar=$('#topbar');
                area.scrollTop=250;
                return area.scrollTop>0 && window.scrollY===0 &&
                  area.getBoundingClientRect().top===bar.getBoundingClientRect().bottom &&
                  bar.getBoundingClientRect().top===0 && area.scrollWidth===area.clientWidth}'''))
        self.nav("home")
        self.assertEqual(self.js("$('#content-scroll').scrollTop"),0)

    def test_welcome_shortcuts_and_settings_layout(self):
        self.js("state.sources=STATE.sources=[];sourceCount()")
        for width,height in [(900,600),(1280,800)]:
            self.p.set_viewport_size(dict(width=width,height=height))
            self.nav("home")
            self.assertGreater(self.p.locator(".vista").bounding_box()["height"], 160)
            self.assertTrue(self.js("document.body.scrollWidth<=innerWidth && document.body.scrollHeight<=innerHeight"))
            self.click("#quick-add")
            self.p.wait_for_selector("dialog[open]")
            self.click("#source-cancel")
            self.assertTrue(self.js("document.body.scrollWidth<=innerWidth"))
            self.assertEqual(self.p.locator(".settings-index button").count(),9)
            self.click("#src-count")
            self.p.wait_for_selector("#add-src")
            self.assertTrue(self.js("$('#add-src').getBoundingClientRect().top>=$('#topbar').getBoundingClientRect().bottom"))

    def test_empty_catalog_never_requests_resources(self):
        self.js("state.sources=STATE.sources=[];state.history=STATE.history=[];calls.length=0")
        for tab in ("home","cat","search"):
            self.nav(tab)
            self.assertIn("尚未添加视频源",self.p.inner_text("#view"))
            self.assertEqual(self.p.locator(".card").count(),0)
        self.click("#diag-set")
        self.assertEqual(self.p.inner_text("#src-total"),"0 个")
        self.assertIn("暂无视频源",self.p.inner_text("#srcs"))
        self.assertFalse(self.js("calls.some(([cmd])=>['home','search','classes','browse','cover','bench','source_health'].includes(cmd))"))

    def test_parser_and_test_url_have_no_default_address(self):
        self.js("""state.parses=[{name:'local',template:'https://example.invalid/?url={url}',enabled:false}];
            window.defaults=[]; window.prompt=(message,initial='')=>{
              defaults.push(initial);return defaults.length===1?'local':null;
            }; void 0""")
        self.nav('settings')
        self.click('#add-parse')
        self.click('[data-ptest="0"]')
        self.assertEqual(self.js("defaults.slice(1)"),["",""])
        self.assertFalse(self.js("calls.some(([cmd])=>cmd==='test_parse')"))

    def test_source_form_cancel_and_failed_save(self):
        self.nav("settings")
        self.click("#add-src")
        self.assertTrue(self.p.is_visible("dialog"))
        self.p.fill("dialog [name=api]", "https://demo.invalid/test")
        self.p.keyboard.press("Escape")
        self.assertEqual(self.p.locator("#srcs .src-item").count(),1)
        self.click("#add-src")
        self.p.fill("dialog [name=api]", "https://demo.invalid/test")
        self.p.fill("dialog [name=label]", "新源")
        self.js("window.rejectSave=true")
        self.click("dialog [type=submit]")
        self.assertIn("磁盘不可写",self.p.inner_text("dialog"))
        self.assertEqual(self.p.locator("#srcs .src-item").count(),1)
        self.js("window.rejectSave=false")
        self.click("dialog [type=submit]")
        self.assertIn("新源", self.p.inner_text("#srcs"))

    def test_pause_then_resume_after_switch(self):
        self.play()
        self.js("let v=document.querySelector('#video');v.dispatchEvent(new Event('playing'));v.currentTime=728;v.dispatchEvent(new Event('pause'))")
        self.click("#episodes button:first-child")
        self.click("#p-back")
        self.nav("history")
        self.assertIn("73%", self.p.inner_text("#view"))
        self.click(".list-row .info")
        self.assertAlmostEqual(self.js("document.querySelector('#video').currentTime"),728)

    def test_intro_title_absent_from_new_line(self):
        self.js("state.history[0].key='demo|42|特别篇';STATE.history[0].key='demo|42|特别篇'")
        self.nav("history")
        self.click(".list-row .info")
        self.assertFalse(self.js("document.querySelector('#video').src"))
        self.assertIn("手动选集",self.p.inner_text("#stage-text"))

    # ---------- 在线更新 ----------
    UPDATE = (
        "window.route={"
        "update_check:()=>({current:'1.8.15',latest:'1.8.16',has_update:true,"
        "notes:'## 修复\\\\n- 示例条目',html_url:'https://github.com/Mazzzor/uz-lite/releases/tag/v1.8.16',"
        "published_at:'2026-12-15T03:00:00Z',asset_name:'UZLite-1.8.16.exe',"
        "asset_url:'https://github.com/Mazzzor/uz-lite/releases/download/v1.8.16/UZLite-1.8.16.exe',"
        "asset_size:3635200,asset_md5:'0123456789abcdef0123456789abcdef'}),"
        "update_download:(a)=>'C:/tmp/'+a.name,"
        "update_download_state:()=>({phase:'ready',downloaded:3635200,total:3635200,message:''})"
        "}"
    )

    def test_update_retry_and_detached_settings(self):
        self.js(self.UPDATE)
        self.nav("settings")
        self.click("#upd-check")
        self.js("()=>{route.update_download=()=>new Promise((ok,fail)=>{window.finish=ok;window.fail=fail})}")
        self.click("#upd-go")
        self.js("()=>{fail('模拟断网')}")
        self.p.wait_for_selector("#upd-state.bad")
        self.click("#upd-go")
        self.assertEqual(self.p.locator("#upd-state").count(), 1)
        self.assertNotIn("模拟断网", self.p.inner_text("#upd-box"))
        self.nav("home")
        self.nav("settings")
        self.p.wait_for_selector("#upd-state")
        self.assertTrue(self.p.is_disabled("#upd-go"))
        self.nav("home")
        self.js("()=>{finish('mock.exe')}")
        self.nav("settings")
        self.p.wait_for_selector("#upd-apply")
        self.assertEqual(self.p.locator("#upd-state").count(), 1)
        self.assertIn("校验完成", self.p.inner_text("#upd-state"))
        self.assertEqual(self.js("calls.filter(([c])=>c==='update_download').length"), 2)

    def test_update_check_download_and_apply(self):
        p = self.p
        self.js(self.UPDATE)
        self.nav("settings")
        self.assertIn("1.8.15", p.inner_text("#ver-now"))
        self.click("#upd-check")
        p.wait_for_selector("#upd-go")
        box = p.inner_text("#upd-box")
        self.assertIn("1.8.16", box)
        self.assertIn("示例条目", box)
        self.assertIn("3.5 MB", box)
        # 顶栏徽标同步出现
        self.assertFalse(self.js("document.querySelector('#upd-badge').hidden"))
        self.assertIn("1.8.16", p.inner_text("#upd-badge"))
        self.click("#upd-go")
        p.wait_for_selector("#upd-apply")
        self.assertIn("校验完成", p.inner_text("#upd-state"))
        self.click("#upd-apply")
        p.wait_for_function("calls.some(([c])=>c==='update_apply')")
        arg = self.js("calls.find(([c])=>c==='update_apply')[1]")
        self.assertEqual(arg, {"path": "C:/tmp/UZLite-1.8.16.exe"})
        dl = self.js("calls.find(([c])=>c==='update_download')[1]")
        self.assertEqual(dl["md5"], "0123456789abcdef0123456789abcdef")
        self.assertEqual(dl["size"], 3635200)
        # 触发更新后徽标收起
        self.assertTrue(self.js("document.querySelector('#upd-badge').hidden"))

    def test_update_shared_across_pages(self):
        self.nav("settings")
        self.js("window.nChecks=0;window.route={update_check:()=>new Promise(r=>{window.nChecks++;window.finishCheck=r})};checkUpdate();checkUpdate();void 0")
        self.p.wait_for_function("window.nChecks===1")
        self.nav("home")
        self.nav("settings")
        self.assertTrue(self.p.is_disabled("#upd-check"))
        self.js("finishCheck({current:'2.0.0',latest:'1.8.19',has_update:false})")
        self.p.wait_for_function("document.querySelector('#upd-box').innerText.includes('无需更新')")
        self.assertIn("上次检查成功", self.p.inner_text("#upd-status"))
        self.assertEqual(self.js("window.nChecks"), 1)

    def test_update_missing_package(self):
        self.js("window.route={update_check:()=>({current:'1',latest:'2',has_update:true})}")
        self.nav("settings")
        self.click("#upd-check")
        self.p.wait_for_function("document.querySelector('#upd-box').innerText.includes('暂未提供')")
        self.assertEqual(self.p.locator("#upd-go").count(), 0)

    def test_update_check_when_up_to_date(self):
        p = self.p
        self.nav("settings")
        self.click("#upd-check")
        p.wait_for_function("document.querySelector('#upd-box').innerText.includes('最新')")
        self.assertIn("已是最新版本", p.inner_text("#upd-box"))
        self.assertTrue(self.js("document.querySelector('#upd-badge').hidden"))

    def test_update_check_failure_is_shown_not_thrown(self):
        p = self.p
        self.js("window.route={update_check:()=>{throw new Error('无网络')}}")
        self.nav("settings")
        self.click("#upd-check")
        p.wait_for_function("document.querySelector('#upd-box').innerText.includes('检查失败')")
        self.assertIn("无网络", p.inner_text("#upd-box"))

    def test_update_auto_toggle_saved_with_preferences(self):
        p = self.p
        self.js("state.settings.update_auto=true")
        self.nav("settings")
        self.assertTrue(self.js("document.querySelector('#upd-auto').checked"))
        self.click("#upd-auto")
        p.wait_for_function("calls.some(([c,a])=>c==='set_settings'&&a.s.update_auto===false)")
        saved = self.js("calls.filter(([c])=>c==='set_settings').pop()[1].s")
        # 旧版配置文件没有该字段时按开启处理
        self.assertIn("update_auto", saved)

    def test_play_lines_failure_shows_reason(self):
        self.js("window.route={play_lines:()=>{throw 'HTTP 403'}}")
        self.play()
        self.p.wait_for_function("document.querySelector('#stage-text').innerText.includes('未获取到播放线路')")
        self.assertIn("HTTP 403", self.p.inner_text("#stage-text"))

    def test_detail_failure_shows_reason(self):
        self.js("window.route={detail:()=>{throw '网络错误：连接被重置'}}")
        self.click(".card")
        self.p.wait_for_function("document.querySelector('#detail').innerText.includes('无法打开这部影片')")
        self.assertIn("网络错误", self.p.inner_text("#detail"))

    # ---------- 数据与备份 ----------
    def test_export_library_downloads_and_copies(self):
        self.nav("settings")
        self.p.wait_for_selector("#exp-lib")
        self.assertEqual(self.p.inner_text("#data-dir"), "C:/mock/UZLite")
        self.js("""() => {
            window.downloads=[]; window.copied='';
            URL.createObjectURL = () => 'blob:mock';
            URL.revokeObjectURL = () => {};
            HTMLAnchorElement.prototype.click = function(){ downloads.push(this.download); };
            Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async t=>{ window.copied=t; }}});
        }""")
        self.click("#exp-lib")
        self.p.wait_for_function("window.downloads.length===1")
        name = self.js("downloads[0]")
        self.assertRegex(name, r"^uzlite-backup-\d{8}-\d{6}\.json$")
        exported = json.loads(self.js("window.copied"))
        self.assertEqual(exported["format"], "uzlite-library")
        self.assertEqual(exported["version"], 1)
        self.assertEqual(exported["state"]["sources"][0]["name"], "demo")
        self.assertIn("已导出个人数据", self.p.inner_text("#toast"))

    def test_import_library_file_success_refreshes_ui(self):
        self.nav("settings")
        self.p.wait_for_selector("#imp-lib")
        self.js("""() => {
            window.importText='';
            window.route={import_library:(args)=>{
                window.importText=args.text;
                if(!args.text.includes('good')) throw new Error('备份中的字体缩放应在 0.8 到 1.5 之间');
                state.parses=[{name:'导入接口',template:'https://parse.invalid/?url={url}',enabled:false,weight:0}];
                return {sources:1,parses:1,favorites:0,history:0};
            }};
        }""")
        with self.p.expect_file_chooser() as fc:
            self.click("#imp-lib")
        fc.value.set_files({"name":"backup.json","mimeType":"application/json",
                            "buffer":b'{"format":"uzlite-library","version":1,"good":true}'})
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('已导入个人数据')")
        self.assertIn("good", self.js("window.importText"))
        self.assertEqual(self.js("STATE.parses.length"), 1)
        self.p.wait_for_function("document.querySelector('#parses').innerText.includes('导入接口')")
        self.assertIn("1 个源", self.p.inner_text("#toast"))

    def test_import_library_failure_keeps_data_and_shows_reason(self):
        self.nav("settings")
        self.p.wait_for_selector("#imp-lib")
        self.js("""() => {
            window.route={import_library:()=>{ throw new Error('不是有效的 UZ Lite 个人数据备份'); }};
        }""")
        with self.p.expect_file_chooser() as fc:
            self.click("#imp-lib")
        fc.value.set_files({"name":"bad.json","mimeType":"application/json","buffer":b'{"bad":1}'})
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('导入失败')")
        self.assertIn("不是有效的 UZ Lite 个人数据备份", self.p.inner_text("#toast"))
        self.assertEqual(self.js("STATE.parses.length"), 0)
        self.assertEqual(self.js("STATE.sources.length"), 1)

    def test_import_library_falls_back_to_paste(self):
        self.nav("settings")
        self.p.wait_for_selector("#imp-lib")
        self.js("""() => {
            window.importText='';
            window.route={import_library:(args)=>{
                window.importText=args.text;
                state.sources=[...state.sources,{name:'pasted',api:'https://p.invalid',enabled:true}];
                return {sources:2,parses:0,favorites:0,history:0};
            }};
            window.prompt=()=>'{"format":"uzlite-library","version":1,"paste":true}';
            HTMLInputElement.prototype.click=function(){ throw new Error('file dialog unavailable'); };
        }""")
        self.click("#imp-lib")
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('已导入个人数据')")
        self.assertIn("paste", self.js("window.importText"))
        self.assertTrue(self.js("STATE.sources.some(s=>s.name==='pasted')"))

    def test_corrupt_banner_restores_from_backup_and_reloads(self):
        self.p.add_init_script("""window.route={
            storage_status: ()=> sessionStorage.getItem('uz-restored')
                ? {error:null,has_backup:false,backup_mtime_ms:null,data_dir:'C:/mock/UZLite'}
                : {error:'配置文件无法解析，已禁止覆盖。请先备份并修复 state.json',
                   has_backup:true,backup_mtime_ms:1700000000000,data_dir:'C:/mock/UZLite'},
            restore_backup: ()=>{ sessionStorage.setItem('uz-restored','1'); return; }
        }""")
        self.p.reload()
        self.p.wait_for_selector(".storage-warning")
        self.assertIn("配置文件无法解析", self.p.inner_text(".storage-warning"))
        self.assertIn("备份", self.p.inner_text(".storage-warning"))
        self.click("#restore-backup")
        self.p.wait_for_function("sessionStorage.getItem('uz-restored')==='1'")
        self.p.wait_for_function("!document.querySelector('.storage-warning')")

    def test_corrupt_banner_without_backup_has_no_restore_button(self):
        self.p.add_init_script("""window.route={storage_status:()=>({
            error:'读取失败，已禁止覆盖：模拟错误',has_backup:false,backup_mtime_ms:null,data_dir:'C:/mock/UZLite'})}""")
        self.p.reload()
        self.p.wait_for_selector(".storage-warning")
        self.assertIn("读取失败，已禁止覆盖：模拟错误", self.p.inner_text(".storage-warning"))
        self.assertEqual(self.p.locator("#restore-backup").count(), 0)

    # ---------- 源接口智能适配 ----------
    def test_source_editor_smart_adapt_fills_best(self):
        self.nav("settings")
        self.p.wait_for_selector("#add-src")
        self.js("""window.route={probe_source_urls:(args)=>{
            window.probeArgs=args;
            return {base:'https://demo.invalid/vod',
                best:{url:'https://demo.invalid/vod/from/testm3u8/at/xml/',format:'xml',ok:true,
                    categories:5,videos:20,search_supported:true,search_note:'关键词命中',ms:120,error:''},
                candidates:[],message:'已找到支持搜索的最佳接口'};
        }}""")
        self.click("#add-src")
        self.p.wait_for_selector("dialog[open]")
        self.p.fill("dialog [name=api]", "https://demo.invalid/vod")
        self.p.select_option("dialog [name=format]", "auto")
        self.click("#probe-source")
        self.p.wait_for_function("document.querySelector('#probe-report').textContent.includes('已填入最佳接口')")
        self.assertEqual(self.js("window.probeArgs"), {"api": "https://demo.invalid/vod", "format": "auto"})
        self.assertEqual(self.p.input_value("dialog [name=api]"),
                         "https://demo.invalid/vod/from/testm3u8/at/xml/")
        self.assertEqual(self.p.input_value("dialog [name=format]"), "xml")
        report = self.p.inner_text("#probe-report")
        self.assertIn("XML", report)
        self.assertIn("支持搜索", report)
        self.assertIn("120ms", report)
        # No search-capable candidate: still fills the best listable one with a warning.
        self.js("""window.route.probe_source_urls=()=>({
            base:'https://demo.invalid/vod',
            best:{url:'https://demo.invalid/vod/at/json/',format:'json',ok:true,
                categories:3,videos:10,search_supported:false,search_note:'忽略 wd（返回全量）',ms:80,error:''},
            candidates:[],message:'该源不支持搜索，已选最佳列片接口'})""")
        self.click("#probe-source")
        self.p.wait_for_function("document.querySelector('#probe-report').textContent.includes('该源不支持搜索')")
        self.assertEqual(self.p.input_value("dialog [name=api]"), "https://demo.invalid/vod/at/json/")
        self.assertEqual(self.p.input_value("dialog [name=format]"), "json")

    def test_source_row_fit_updates_and_adapt_all_summarizes(self):
        self.js("""state.sources.push({name:'second',api:'https://second.invalid/vod',enabled:true,format:'auto'});
            STATE.sources.push({...state.sources[1]})""")
        self.nav("settings")
        self.p.wait_for_function("document.querySelectorAll('#srcs .src-item').length===2")
        self.js("""window.route={adapt_source:(args)=>{
            window.fitCalls=(window.fitCalls||[]).concat(args.sourceName);
            if(args.sourceName==='demo') return {name:'demo',url:'https://demo.invalid/vod/at/xml/',
                format:'xml',updated:true,search_supported:true,message:'已更新为支持搜索的最佳接口'};
            return {name:'second',url:'https://second.invalid/vod',format:'auto',updated:false,
                search_supported:false,message:'已是最佳列片接口（该源不支持搜索）'};
        }}""")
        self.click('[data-fit="0"]')
        self.p.wait_for_function("STATE.sources[0].api==='https://demo.invalid/vod/at/xml/'")
        self.assertEqual(self.js("STATE.sources[0].format"), "xml")
        self.assertIn("https://demo.invalid/vod/at/xml/", self.p.inner_text("#srcs"))
        self.assertIn("已更新为支持搜索的最佳接口", self.p.inner_text("#toast"))
        # One-click adapt: serial, shows progress, summarizes, updates rows.
        self.js("""()=>{ window.fitCalls=[];
            window.route.adapt_source=(args)=>{
                window.fitCalls.push(args.sourceName);
                if(args.sourceName==='demo') return new Promise(r=>{ window.releaseFit=()=>r({
                    name:'demo',url:'https://demo.invalid/vod/at/xml/',format:'xml',updated:true,
                    search_supported:true,message:'已更新为支持搜索的最佳接口'}); });
                return {name:'second',url:'https://second.invalid/vod/at/json/',format:'json',updated:false,
                    search_supported:false,message:'已是最佳列片接口（该源不支持搜索）'};
            };
        }""")
        self.click("#adapt-all")
        self.p.wait_for_function("document.querySelector('#adapt-all').textContent.includes('1/2')")
        self.assertFalse(self.js("document.querySelector('#adapt-all').disabled"))
        self.assertIn("点击停止", self.p.inner_text("#adapt-all"))
        self.js("window.releaseFit()")
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('适配完成')")
        self.assertEqual(self.js("window.fitCalls"), ["demo", "second"])
        toast = self.p.inner_text("#toast")
        self.assertEqual(toast, "适配完成：更新 1 / 已最佳 1 / 失败 0（其中不支持搜索 1）")
        self.assertEqual(self.p.inner_text("#adapt-all"), "一键适配")
        self.assertEqual(self.js("STATE.sources[1].api"), "https://second.invalid/vod/at/json/")
        # Failures are counted separately and leave the source untouched.
        self.js("""()=>{ window.route.adapt_source=(args)=>{
            if(args.sourceName==='second') throw new Error('所有候选接口都无法列出影片');
            return {name:'demo',url:'https://demo.invalid/vod/at/xml/',format:'xml',updated:false,
                search_supported:true,message:'已是最佳接口（支持搜索）'};
        }; }""")
        self.click("#adapt-all")
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('失败 1')")
        self.assertEqual(self.p.inner_text("#toast"),
                         "适配完成：更新 0 / 已最佳 1 / 失败 1（其中不支持搜索 0）")
        self.assertEqual(self.js("STATE.sources[1].api"), "https://second.invalid/vod/at/json/")
        # Row fit failure surfaces the reason from the backend error.
        self.click('[data-fit="1"]')
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('适配失败')")
        self.assertIn("适配失败：所有候选接口都无法列出影片", self.p.inner_text("#toast"))
        self.assertEqual(self.js("STATE.sources[1].api"), "https://second.invalid/vod/at/json/")
        # Clicking while running stops after the current source finishes.
        self.js("""()=>{ window.fitCalls=[];
            window.route.adapt_source=(args)=>{
                window.fitCalls.push(args.sourceName);
                if(args.sourceName==='demo') return new Promise(r=>{ window.releaseStop=()=>r({
                    name:'demo',url:'https://demo.invalid/vod/at/xml/',format:'xml',updated:false,
                    search_supported:true,message:'已是最佳接口（支持搜索）'}); });
                return {name:args.sourceName,url:'https://second.invalid/vod/at/json/',format:'json',
                    updated:false,search_supported:true,message:'已是最佳接口'};
            };
        }""")
        self.click("#adapt-all")
        self.p.wait_for_function("document.querySelector('#adapt-all').textContent.includes('1/2')")
        self.click("#adapt-all")
        self.js("window.releaseStop()")
        self.p.wait_for_function("document.querySelector('#toast').textContent.includes('已停止')")
        self.assertIn("已停止（已处理 1/2）", self.p.inner_text("#toast"))
        self.assertEqual(self.js("window.fitCalls"), ["demo"])
        self.assertEqual(self.p.inner_text("#adapt-all"), "一键适配")

    # ---------- 宽度自适应 ----------
    def assert_no_hscroll(self, ctx):
        vw = self.js("window.innerWidth")
        self.assertLessEqual(self.js("document.documentElement.scrollWidth"), vw + 1,
                             f"{ctx}: document horizontal overflow")
        self.assertTrue(self.js("""()=>{const a=document.querySelector('#content-scroll');
            return !a || a.scrollWidth <= a.clientWidth + 1}"""), f"{ctx}: content horizontal overflow")

    def assert_button_ok(self, selector, ctx):
        loc = self.p.locator(selector).first
        loc.scroll_into_view_if_needed()
        box = loc.bounding_box()
        self.assertIsNotNone(box, f"{ctx}: {selector} missing")
        vw, vh = self.js("[window.innerWidth, window.innerHeight]")
        self.assertGreaterEqual(box["x"], -1, f"{ctx}: {selector} off left")
        self.assertGreaterEqual(box["y"], -1, f"{ctx}: {selector} off top")
        self.assertLessEqual(box["x"] + box["width"], vw + 1, f"{ctx}: {selector} off right")
        self.assertLessEqual(box["y"] + box["height"], vh + 1, f"{ctx}: {selector} off bottom")
        hit = self.js("""([x,y,sel])=>{const el=document.elementFromPoint(x,y);
            const t=document.querySelector(sel);
            return !!el && !!t && (el===t || t.contains(el));}""",
            [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2, selector])
        self.assertTrue(hit, f"{ctx}: {selector} not clickable at center")
        return box

    def assert_no_overlap(self, selectors, ctx):
        boxes = []
        for sel in selectors:
            loc = self.p.locator(sel).first
            if not loc.count():
                continue
            box = loc.bounding_box()
            self.assertIsNotNone(box, f"{ctx}: {sel} missing")
            for other, b in boxes:
                overlap = not (box["x"] + box["width"] <= b["x"] + 1
                               or b["x"] + b["width"] <= box["x"] + 1
                               or box["y"] + box["height"] <= b["y"] + 1
                               or b["y"] + b["height"] <= box["y"] + 1)
                self.assertFalse(overlap, f"{ctx}: {sel} overlaps {other}")
            boxes.append((sel, box))

    def test_responsive_layout_matrix(self):
        p = self.p
        self.js("""STATE.history=[{...item,key:'demo|42|第5集',progress:.55,ts:1,line:''}];
            STATE.favorites=[{...item,key:'demo|42',progress:0,ts:1,line:''}]""")
        navs = ["home", "cat", "search", "history", "fav", "settings"]
        for w, h in [(480, 320), (640, 480), (900, 600), (1280, 800)]:
            ctx = f"{w}x{h}"
            p.set_viewport_size({"width": w, "height": h})
            # Top navigation wraps/shrinks without overlapping or leaving the viewport.
            self.assert_no_hscroll(f"{ctx} topbar")
            for t in navs:
                self.assert_button_ok(f'nav [data-nav="{t}"]', f"{ctx} nav {t}")
            self.assert_no_overlap([f'nav [data-nav="{t}"]' for t in navs], f"{ctx} nav")
            # Catalog, category, search, history, favorites.
            self.nav("home")
            p.wait_for_selector("#grid .card:not(.skeleton)")
            self.assert_no_hscroll(f"{ctx} home")
            box = p.locator("#grid .card").first.bounding_box()
            self.assertIsNotNone(box, f"{ctx}: home card missing")
            self.assertGreaterEqual(box["x"], -1, f"{ctx}: home card off left")
            self.assertLessEqual(box["x"] + box["width"], w + 1, f"{ctx}: home card off right")
            self.nav("cat")
            p.wait_for_selector("#cat-body .card:not(.skeleton)")
            self.assert_no_hscroll(f"{ctx} cat")
            self.nav("search")
            p.fill("#kw", "片")
            p.press("#kw", "Enter")
            p.wait_for_selector("#result .card:not(.skeleton)")
            self.assert_no_hscroll(f"{ctx} search")
            self.assert_button_ok("#do-search", f"{ctx} search button")
            self.nav("history")
            p.wait_for_selector("#recs .list-row")
            self.assert_no_hscroll(f"{ctx} history")
            self.assert_button_ok("#recs .del", f"{ctx} history delete")
            self.nav("fav")
            p.wait_for_selector("#view .card:not(.skeleton)")
            self.assert_no_hscroll(f"{ctx} fav")
            # Settings: data/backup buttons, source row controls, save.
            self.nav("settings")
            p.wait_for_selector("#exp-lib")
            p.wait_for_function("document.querySelector('#data-dir').textContent!=='读取中…'")
            self.assert_no_hscroll(f"{ctx} settings")
            self.assert_button_ok("#exp-lib", f"{ctx} exp-lib")
            self.assert_button_ok("#imp-lib", f"{ctx} imp-lib")
            self.assert_button_ok("#adapt-all", f"{ctx} adapt-all")
            self.assert_button_ok("#add-src", f"{ctx} add-src")
            self.assert_button_ok("#save", f"{ctx} save")
            self.assert_no_overlap(["#exp-lib", "#imp-lib"], f"{ctx} backup buttons")
            self.assert_no_overlap(["#adapt-all", "#add-src"], f"{ctx} source header buttons")
            self.assertTrue(self.js("""()=>{const el=document.querySelector('#data-dir');
                return el.scrollWidth <= el.clientWidth + 1}"""), f"{ctx}: data dir overflows")
            # Source editor dialog.
            self.click("#add-src")
            p.wait_for_selector("dialog[open]")
            self.assert_no_hscroll(f"{ctx} editor")
            self.assertTrue(self.js("""()=>{const d=document.querySelector('dialog.source-editor');
                return d.scrollWidth <= d.clientWidth + 1}"""), f"{ctx}: editor horizontal overflow")
            for sel in ["#probe-source", "#source-cancel", "dialog [type=submit]"]:
                self.assert_button_ok(sel, f"{ctx} editor {sel}")
            self.assert_no_overlap(["#source-cancel", "dialog [type=submit]"], f"{ctx} editor footer")
            self.click("#source-cancel")
            p.wait_for_selector("dialog", state="detached")
            # Detail page and player.
            self.nav("home")
            p.wait_for_selector("#grid .card:not(.skeleton)")
            self.click(".card")
            p.wait_for_selector("#play-btn")
            self.assert_no_hscroll(f"{ctx} detail")
            for sel in ["#detail-back", "#play-btn", "#fav-btn"]:
                self.assert_button_ok(sel, f"{ctx} detail {sel}")
            self.click("#play-btn")
            p.wait_for_selector("#player:not(.hidden)")
            p.wait_for_selector("#p-back")
            self.js("plShowCtrl(true)")
            self.assert_no_hscroll(f"{ctx} player")
            for sel in ["#p-back", "#p-fav", "#p-copy", "#p-reload", "#pl-play",
                        "#pl-mute", "#pl-speed-btn", "#pl-webfs", "#pl-fs"]:
                self.assert_button_ok(sel, f"{ctx} player {sel}")
            self.assert_no_overlap(["#p-fav", "#p-copy", "#p-reload"], f"{ctx} player bar")
            self.assert_no_overlap(["#pl-play", "#pl-mute", "#pl-speed-btn"], f"{ctx} player controls")
            self.click("#p-back")
            p.wait_for_selector("#player.hidden", state="attached")

    # ---------- 分类页当前源搜索 ----------
    def test_cat_source_search_scoped_and_back_restores_category(self):
        self.js("""state.sources.push({name:'second',label:'第二源',enabled:true,api:'https://two.invalid'});
            STATE.sources.push({...state.sources[1]});
            window.route={
              classes:({sourceName})=>sourceName==='second'
                ? [{type_id:'s1',type_name:'剧集'},{type_id:'s2',type_name:'电影'}]
                : [{type_id:'m1',type_name:'动作片'},{type_id:'m2',type_name:'喜剧片'}],
              browse:(args)=>({items:[{...window.item,name:'分类-'+args.sourceName+'-'+args.typeId,source:args.sourceName}],pagecount:2}),
              search:(args)=>[{...window.item,name:args.wd+'·'+args.sourceName,source:args.sourceName}],
            }""")
        self.nav("cat")
        self.p.wait_for_selector("#cat-body .card:not(.skeleton)")
        self.assertIn("测试源", self.p.get_attribute("#cat-kw", "placeholder"))
        self.assertEqual(self.p.locator("#cat-search").count(), 1)
        self.assertTrue(self.js("$('#cat-clear').hidden"))
        self.p.fill("#cat-kw", "片名")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_selector("#cat-body .card:not(.skeleton)")
        self.assertIn("片名·demo", self.p.inner_text("#cat-body"))
        self.assertEqual(self.js("calls.filter(([c])=>c==='search').at(-1)[1]"),
                         {"wd": "片名", "sourceName": "demo"})
        summary = self.p.inner_text("#cat-body")
        self.assertIn("测试源", summary)
        self.assertIn("片名", summary)
        self.assertIn("找到 1 部", summary)
        self.assertEqual(self.p.locator("#cat-back").count(), 1)
        self.assertEqual(self.p.locator("#pg-next").count(), 0)
        self.p.click("#cat-back")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('分类-demo-m1')")
        self.assertEqual(self.p.input_value("#cat-kw"), "")
        self.assertTrue(self.js("$('#cat-clear').hidden"))
        self.assertEqual(self.p.get_attribute("#cat-list button.active", "data-cid"), "m1")
        self.p.select_option("#cat-src", "second")
        self.p.wait_for_selector("#cat-list button")
        self.assertIn("第二源", self.p.get_attribute("#cat-kw", "placeholder"))
        self.p.fill("#cat-kw", "剧")
        self.p.click("#cat-search")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('剧·second')")
        self.assertEqual(self.js("calls.filter(([c])=>c==='search').at(-1)[1]"),
                         {"wd": "剧", "sourceName": "second"})
        self.assertIn("第二源", self.p.inner_text("#cat-body"))

    def test_cat_search_empty_clear_escape_enter_and_ime(self):
        self.nav("cat")
        self.p.wait_for_selector("#cat-body .card:not(.skeleton)")
        self.assertTrue(self.js("$('#cat-clear').hidden"))
        self.p.fill("#cat-kw", "拼音")
        self.assertFalse(self.js("$('#cat-clear').hidden"))
        self.p.fill("#cat-kw", "")
        self.assertTrue(self.js("$('#cat-clear').hidden"))
        # IME composition Enter must not trigger a search.
        self.p.fill("#cat-kw", "拼音")
        self.js("$('#cat-kw').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',isComposing:true,bubbles:true}))")
        self.assertFalse(self.js("calls.some(([c])=>c==='search')"))
        self.p.fill("#cat-kw", "目标")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('目标')")
        searches = self.js("calls.filter(([c])=>c==='search').length")
        self.assertFalse(self.js("$('#cat-clear').hidden"))
        self.p.click("#cat-clear")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('测试影片')")
        self.assertEqual(self.p.input_value("#cat-kw"), "")
        self.assertTrue(self.js("$('#cat-clear').hidden"))
        # Esc clears and exits search.
        self.p.fill("#cat-kw", "目标")
        self.p.click("#cat-search")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('目标')")
        self.p.press("#cat-kw", "Escape")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('测试影片')")
        self.assertEqual(self.p.input_value("#cat-kw"), "")
        self.assertTrue(self.js("$('#cat-clear').hidden"))
        # Empty keyword never calls search; in search mode it exits back to category.
        count = self.js("calls.filter(([c])=>c==='search').length")
        self.p.fill("#cat-kw", "   ")
        self.p.click("#cat-search")
        self.p.wait_for_timeout(120)
        self.assertEqual(self.js("calls.filter(([c])=>c==='search').length"), count)
        self.p.fill("#cat-kw", "目标")
        self.p.click("#cat-search")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('目标')")
        before = self.js("calls.filter(([c])=>c==='search').length")
        self.p.fill("#cat-kw", "")
        self.p.click("#cat-search")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('测试影片')")
        self.assertEqual(self.js("calls.filter(([c])=>c==='search').length"), before)

    def test_cat_search_source_and_category_switch_and_stale_guard(self):
        self.js("""state.sources.push({name:'second',label:'第二源',enabled:true,api:'https://two.invalid'});
            STATE.sources.push({...state.sources[1]});
            window.route={
              classes:({sourceName})=>sourceName==='second'
                ? [{type_id:'s1',type_name:'剧集'}]
                : [{type_id:'m1',type_name:'动作片'},{type_id:'m2',type_name:'喜剧片'}],
              browse:(args)=>({items:[{...window.item,name:'分类-'+args.sourceName+'-'+args.typeId,source:args.sourceName}],pagecount:1}),
              search:(args)=>{
                if(args.wd==='慢') return new Promise(r=>{window.releaseSlow=()=>r([{...window.item,name:'慢结果',source:args.sourceName}]);});
                if(args.wd==='旧') return new Promise(r=>{window.releaseOld=()=>r([{...window.item,name:'旧结果',source:args.sourceName}]);});
                return [{...window.item,name:args.wd+'·'+args.sourceName,source:args.sourceName}];
              },
            }""")
        self.nav("cat")
        self.p.wait_for_selector("#cat-body .card:not(.skeleton)")
        # Clicking a category while a slow search is pending exits search and ignores the old result.
        self.p.fill("#cat-kw", "慢")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_function("!!window.releaseSlow")
        self.p.locator("#cat-list button", has_text="喜剧片").click()
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('分类-demo-m2')")
        self.assertEqual(self.p.input_value("#cat-kw"), "")
        self.js("releaseSlow()")
        self.p.wait_for_timeout(150)
        self.assertIn("分类-demo-m2", self.p.inner_text("#cat-body"))
        self.assertNotIn("慢结果", self.p.inner_text("#cat-body"))
        self.assertEqual(self.p.locator(".cat-search-head").count(), 0)
        # Switching source exits search and resets placeholder/input.
        self.p.fill("#cat-kw", "目标")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('目标·demo')")
        self.p.select_option("#cat-src", "second")
        self.p.wait_for_selector("#cat-list button")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('分类-second-s1')")
        self.assertEqual(self.p.input_value("#cat-kw"), "")
        self.assertEqual(self.p.locator(".cat-search-head").count(), 0)
        self.assertIn("第二源", self.p.get_attribute("#cat-kw", "placeholder"))
        # A newer search wins over an older pending search.
        self.p.select_option("#cat-src", "demo")
        self.p.wait_for_selector("#cat-list button")
        self.p.fill("#cat-kw", "旧")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_function("!!window.releaseOld")
        self.p.fill("#cat-kw", "新")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('新·demo')")
        self.js("releaseOld()")
        self.p.wait_for_timeout(120)
        self.assertIn("新·demo", self.p.inner_text("#cat-body"))
        self.assertNotIn("旧结果", self.p.inner_text("#cat-body"))

    def test_cat_search_empty_unsupported_and_error_retry(self):
        self.nav("cat")
        self.p.wait_for_selector("#cat-body .card:not(.skeleton)")
        # Empty result state.
        self.js("window.route={search:()=>[]}")
        self.p.fill("#cat-kw", "不存在")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_selector("#cat-body .cat-search-state")
        state = self.p.inner_text("#cat-body")
        self.assertIn("没有找到", state)
        self.assertIn("不存在", state)
        self.assertIn("测试源", state)
        self.assertEqual(self.p.locator("#cat-back").count(), 1)
        self.p.click("#cat-back")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('测试影片')")
        # Source marked unsupported: notice appears and category browsing is restored.
        self.js("window.searchCalls=0; window.route={search_unsupported:()=>['demo'],search:()=>{window.searchCalls++;return [];}}")
        self.p.fill("#cat-kw", "任意")
        self.p.press("#cat-kw", "Enter")
        self.p.wait_for_selector("#cat-body .cat-notice")
        self.assertIn("该源暂不支持搜索", self.p.inner_text("#cat-body .cat-notice"))
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('测试影片')")
        self.assertEqual(self.js("window.searchCalls"), 0)
        self.assertEqual(self.p.input_value("#cat-kw"), "")
        # Rejected search shows an error with retry; retry succeeds.
        self.js("""window.retryCount=0; window.route={search:(args)=>{
            window.retryCount++;
            if(window.retryCount===1) throw new Error('网络错误：超时');
            return [{...window.item,name:'重试成功·'+args.sourceName,source:args.sourceName}];
        }}""")
        self.p.fill("#cat-kw", "重试")
        self.p.click("#cat-search")
        self.p.wait_for_selector("#cat-retry")
        err = self.p.inner_text("#cat-body")
        self.assertIn("搜索失败", err)
        self.assertIn("网络错误：超时", err)
        self.assertEqual(self.p.locator("#cat-back").count(), 1)
        self.p.click("#cat-retry")
        self.p.wait_for_function("document.querySelector('#cat-body .card')?.textContent.includes('重试成功·demo')")
        self.assertEqual(self.js("window.retryCount"), 2)

    def test_cat_search_responsive_matrix(self):
        p = self.p
        self.js("window.route={search:(args)=>args.wd==='无结果'?[]:[{...window.item,name:args.wd,source:args.sourceName}]}")
        for w, h in [(480, 320), (640, 480), (900, 600), (1280, 800)]:
            ctx = f"{w}x{h}"
            p.set_viewport_size({"width": w, "height": h})
            self.nav("cat")
            p.wait_for_selector("#cat-body .card:not(.skeleton)")
            p.wait_for_selector("#cat-list button")
            self.assert_no_hscroll(f"{ctx} cat panel")
            for sel in ["#cat-src", "#cat-kw", "#cat-search"]:
                self.assert_button_ok(sel, f"{ctx} {sel}")
            chips = p.locator("#cat-list button")
            self.assertGreaterEqual(chips.count(), 1)
            self.assert_button_ok("#cat-list button", f"{ctx} chip")
            p.fill("#cat-kw", "片")
            self.assert_button_ok("#cat-clear", f"{ctx} cat clear")
            self.assert_no_overlap(["#cat-search", "#cat-clear"], f"{ctx} search buttons")
            p.click("#cat-search")
            p.wait_for_selector("#cat-body .card:not(.skeleton)")
            self.assert_no_hscroll(f"{ctx} cat results")
            self.assert_button_ok("#cat-back", f"{ctx} cat back")
            self.assert_button_ok("#cat-search", f"{ctx} cat search result")
            box = p.locator("#cat-body .card").first.bounding_box()
            self.assertIsNotNone(box, f"{ctx}: cat result card missing")
            self.assertGreaterEqual(box["x"], -1)
            self.assertLessEqual(box["x"] + box["width"], w + 1)
            p.click("#cat-back")
            p.wait_for_selector("#cat-body .card:not(.skeleton)")
            p.fill("#cat-kw", "无结果")
            p.click("#cat-search")
            p.wait_for_selector("#cat-body .cat-search-state")
            self.assert_no_hscroll(f"{ctx} cat empty")
            self.assert_button_ok("#cat-back", f"{ctx} cat empty back")
            p.click("#cat-back")
            p.wait_for_selector("#cat-body .card:not(.skeleton)")

if __name__ == "__main__":
    unittest.main(verbosity=2)
