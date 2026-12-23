"""HTTP test of a Rust linkedForm with a native DocumentStore."""
import hashlib
import json
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path
from urllib.request import Request, urlopen

@contextmanager
def host(folder, mode):
    process = subprocess.Popen([str(Path(sys.argv[1]).resolve()),mode], cwd=folder,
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
        assert mount['handler']=='document'
        selection, = [r[4] for r in rows if r[2]=='dataRpc']
        assert selection['method']=='getFileSystemSelection'
        yield rpc
    finally:
        process.terminate()
        process.wait(timeout=5)

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root/'runtime.json').write_text(json.dumps({'html':'__GRAMLOT_PAGE_ID__','files':{}}))
    docs = root/'docs'
    docs.mkdir()
    original = (Path(__file__).parent/'fixtures/documents/ticket.xml').read_bytes()
    path = docs/'ticket.xml'
    path.write_bytes(original)
    rev = hashlib.sha256(original).hexdigest()
    selection = dict(folders='tickets',columns='title,date',include='*.xml')
    deletion = dict(files=path.name,revision=rev)
    with host(folder,'read') as rpc:
        row, = rpc('getFileSystemSelection',selection)
        assert row[4]==dict(title='Æ & b',date='2026-12-23::D',_pkey=path.name,revision=rev,_protect_write=True,_protect_delete=True), row
        rows = rpc('getSiteDocument',dict(path=path.name))
        values = {r[1]:r[3] for r in rows if not r[0]}
        assert values==dict(content='::X',revision=rev,writable=False), values
        fields={r[1]:r[3] for r in rows if r[0]==['content']}
        assert fields['date']=='2026-12-23::D' and fields['n']==0 and fields['b'] is False,fields
        assert fields['p']=='12.50::N' and fields['v']=='::NN',fields
        rpc('deleteFileRows',deletion,error='application_error')
        rpc('getFileSystemSelection',dict(folders='other'),error='application_error')
        rpc('getSiteDocument',dict(path='../ticket.xml'),error='application_error')
        assert path.read_bytes()==original
        print('PASS Python XML, typed fields, selection, read-only and folder restrictions')
    with host(folder,'write') as rpc:
        rpc('deleteFileRows',deletion,error='page_expired',owner=False)
        path.write_bytes(original.replace(b'2026-',b'2025-'))
        rpc('deleteFileRows',deletion,error='application_error')
        new_rev=hashlib.sha256(path.read_bytes()).hexdigest()
        assert new_rev!=rev
        assert rpc('deleteFileRows',dict(files=path.name,revision=new_rev))==dict(deleted=path.name)
        assert not path.exists()
        print('PASS owner guard, stale deletion rejected, current deletion confirmed')
    with host(folder,'read') as rpc:
        assert rpc('getFileSystemSelection',selection)==[]
        print('PASS empty selection after restart')
