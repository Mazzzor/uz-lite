"""Local HG protocol fixture; never fetches any external script or video."""
import base64
import json
import os
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from desktop_smoke import (Fixture, Path, ThreadingHTTPServer, launch, make_clip,
                           sync_playwright, tempfile, threading)

def encode(b):
    return base64.urlsafe_b64encode(b).decode().rstrip('=')

def decode(s):
    return base64.urlsafe_b64decode(s + '=' * (-len(s)%4))

def test(p,port):
    sessions = {}
    paths = []
    def exchange(args):
        scope, req = args['scope'], args['payload']
        if scope == 'manifest':
            return dict(network=dict(origins=['https://example.invalid']),
                        catalog=dict(shortcuts=[dict(id='newest',label='最新')],channels=[]))
        item = dict(id=123, title='测试影片', episodes=[dict(ep_num=1),dict(ep_num=2)])
        page = dict(items=[item],pagination=dict(pages=3,total=45))
        if scope == 'public':
            paths.append(req['path'])
            return dict(status=200,body=dict(status=1,data=page))
        if req['type']=='hello':
            private=ec.generate_private_key(ec.SECP256R1())
            peer=ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(),decode(req['client_pub']))
            salt=os.urandom(16)
            sid=str(len(sessions)+1)
            sessions[sid]=(private.exchange(ec.ECDH(),peer),salt)
            public=private.public_key().public_bytes(serialization.Encoding.X962,serialization.PublicFormat.UncompressedPoint)
            return dict(status=200,body=dict(type='hello',v=1,site='fixture',kid='demo',sid=sid,
                        server_pub=encode(public),salt=encode(salt),server_time=100))
        sid=req['sid']
        secret,salt=sessions[sid]
        prefix=f'dx150-edge-v1\n{scope}\nfixture\ndemo\n{sid}\n'
        def cipher(direction):
            return AESGCM(HKDF(hashes.SHA256(),32,salt,(prefix+direction).encode()).derive(secret))
        def aad(direction):
            return (prefix+direction+'\n1\n100').encode()
        nonce=(1).to_bytes(12,'big')
        msg=json.loads(cipher('req').decrypt(nonce,decode(req['ciphertext']),aad('req')))['request']
        path=msg['path']
        paths.append(path)
        data=page if path.startswith('/api/search?') else item
        if scope=='playback':
            assert msg['method']=='POST' and decode(msg['body'])==b'{}'
            ep=path.split('/')[-2]
            data=dict(streams=dict(main=f'http://127.0.0.1:{port}/clip.webm?ep={ep}'))
        body=encode(json.dumps(dict(status=1,data=data)).encode())
        raw=json.dumps(dict(status=200,body=body)).encode()
        return dict(status=200,body=dict(req,type='result',ciphertext=encode(cipher('res').encrypt(nonce,raw,aad('res')))))
    p.expose_function('fixtureHG',exchange)
    adapter = (Path(__file__).resolve().parents[1]/'frontend/js/hg.js').read_text(encoding='utf-8')
    adapter = adapter.replace("window.__TAURI_INTERNALS__.invoke(cmd,args)",
        "(cmd==='hg_request'?window.fixtureHG(args):window.__TAURI_INTERNALS__.invoke(cmd,args))")
    p.evaluate("()=>{const original=HG;{"+adapter+"\noriginal.dispatch=HG.dispatch;}}")
    p.evaluate("""async () => {
        const sources=[{name:'sample',api:'https://fastly.jsdelivr.net/npm/hghg-src@1.0.9/hg.json',enabled:true,format:'auto'}];
        await invoke('set_sources',{sources});STATE.sources=sources;
    }""")
    assert p.evaluate("invoke('classes',{sourceName:'sample'})")[0]['type_id']=='newest'
    assert p.evaluate("invoke('browse',{sourceName:'sample',typeId:'newest',page:2})")['pagecount']==3
    assert p.evaluate("invoke('search',{sourceName:'sample',wd:'测试'})")[0]['id']=='123'
    p.click('nav [data-nav=home]')
    p.click('#grid [data-src=sample]')
    p.wait_for_selector('#play-btn')
    assert not any('/playback' in path for path in paths)
    p.click('#play-btn')
    for i in [1,2]:
        if i==2:p.click('#episodes [data-i="1"]')
        p.wait_for_function(f"PL.srcURL.endsWith('?ep={i}') && PL.video.videoWidth===320 && PL.video.currentTime>0")
    assert sum('/playback' in path for path in paths)==2
    print('PASS HG: categories, paging, encrypted search/detail, two lazy episode requests and decoded clips',paths)

with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t, ThreadingHTTPServer(('127.0.0.1',0),Fixture) as server, sync_playwright() as pw:
    base=Path(t)
    server.video=make_clip(base/'clip.webm')
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try: launch(pw,base,lambda p:test(p,server.server_port),empty=True)
    finally: server.shutdown()
