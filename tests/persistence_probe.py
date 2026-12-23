"""HTTP test of a Rust linkedForm with three application-owned endpoints."""
import json
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path
from urllib.request import Request, urlopen

@contextmanager
def host(folder):
    process = subprocess.Popen([str(Path(sys.argv[1]).resolve())], cwd=folder,
                               stdout=subprocess.PIPE, text=True)
    try:
        addr = process.stdout.readline().strip()
        assert addr.startswith('127.0.0.1:'), addr
        url = 'http://' + addr
        with urlopen(url+'/tickets', timeout=5) as response:
            cookie = response.headers['Set-Cookie'].split(';')[0]
            page_id = response.read().decode()
        def rpc(name, params, kind='data', error=None, owner=True):
            payload = dict(name=name, params=params, pageId=page_id, id='1', contentType=kind)
            request = Request(url+'/gramlot/rpc', (json.dumps(payload)+'::JS').encode(),
                              {'Cookie':cookie if owner else '', 'Content-Type':'application/json'})
            with urlopen(request,timeout=5) as response:
                header, *block = map(json.loads, response.read().splitlines())
            envelope = header['__envelope']
            assert envelope.get('error',{}).get('code') == error, (name,envelope)
            if error:
                assert not block
                return envelope['error']['name']
            if block:
                assert envelope['__blocks']==1 and block[-1]['__totalrows']==len(block)-2
                return block[1:-1]
            return envelope['value']
        rows = rpc('main',{},'source')
        mount, = [r[4] for r in rows if r[1]=='formStore']
        assert mount['handler']=='rpc'
        yield lambda op, **args: rpc(mount[op+'Method'], **args),rpc
    finally:
        process.terminate()
        process.wait(timeout=5)

def record(title):
    return [[[],k,None,v,{}] for k,v in [('title',title),('date','2026-12-23::D'),
             ('count',0),('done',False),('amount','12.50::N')]]

def wire(rows):
    return json.dumps({'rows':rows},ensure_ascii=False)+'::X'

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root/'runtime.json').write_text(json.dumps({'html':'__GRAMLOT_PAGE_ID__','files':{}}))
    saved = root/'ticket.tytx'
    a,b = record('Città'),record('Città · تعديل')
    with host(folder) as (call,rpc):
        for name in ['getFileSystemSelection','getSiteDocument','saveSiteDocument','deleteFileRows',
                     'getRecord','saveRecord','deleteRecord','deleteSelection']:
            assert rpc(name,{},error='not_found')=='EndpointNotFound'
            print('UNAVAILABLE on default router:',name)
        assert call('save',params=dict(pkey='*newrecord*',data=wire(a)))=={'pkey':0}
        assert saved.exists()
        assert call('load',params=dict(pkey=0))==a
        call('delete',params=dict(pkey=0),owner=False,error='page_expired')
        print('PASS insert, read, owner guard')
    with host(folder) as (call,_):
        assert call('load',params=dict(pkey=0))==a
        call('save',params=dict(pkey=1,data=wire(b)),error='application_error')
        call('save',params=dict(pkey=0,data='invalid'),error='application_error')
        assert call('load',params=dict(pkey=0))==a
        assert call('save',params=dict(pkey=0,data=wire(b)))=={'pkey':0}
        print('PASS restart, wrong key and malformed Bag rejected, update')
    with host(folder) as (call,_):
        assert call('load',params=dict(pkey=0))==b
        assert call('delete',params=dict(pkey=0))=={'deleted':1}
        assert not saved.exists()
        print('PASS restart, typed record and deletion')
    with host(folder) as (call,_):
        call('load',params=dict(pkey=0),error='application_error')
        assert not saved.exists()
        print('PASS deletion persisted after restart')
