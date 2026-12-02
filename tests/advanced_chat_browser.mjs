// Usage: GRAMLOT_EXAMPLES=... GRAMLOT_DOCS_ROOT=... node tests/advanced_chat_browser.mjs <gallery binary> <runtime.json>
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';

const [binary, runtime] = process.argv.slice(2);
if (!runtime || !process.env.GRAMLOT_DOCS_ROOT) throw Error('Pass the binary, prepared runtime and GRAMLOT_DOCS_ROOT');
const require = createRequire(resolve(process.env.GRAMLOT_EXAMPLES, 'package.json'));
const {chromium} = require('playwright');
const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a6ioAAAAASUVORK5CYII=';
const stages = [];
function tool(id, name, input) { return [{type:'tool_use', id, name, input}]; }
function answer(request) {
    const names = request.tools.map(t => t.name);
    const last = request.messages.at(-1).content;
    if (names.includes('assess_request')) return tool('assess','assess_request',{decision:'edit',message:'Add a heading'});
    if (names.includes('edit_source')) {
        const ack = last[0];
        stages.push(ack.tool_use_id);
        if (ack.tool_use_id === 'assess') return tool('docs','read_gramlot_doc',{document:'writing-pages'});
        if (ack.tool_use_id === 'docs') return tool('edit','edit_source',{operation:'insert',path:'pageRoot',tag:'h2',label:'heading',text:'Fixture heading'});
        if (ack.tool_use_id === 'edit' && !ack.is_error && JSON.parse(ack.content).applied) return [{type:'text',text:'Browser confirmed the edit'}];
        throw Error('Unexpected editor acknowledgement');
    }
    if (last === 'draw a circle') return tool('draw','generate_image',{prompt:'green circle'});
    return [{type:'text',text:'Local assistant reply'}];
}
const provider = createServer(async (req,res) => {
    let result;
    try {
        if (req.method === 'GET') {
            const effort = Object.fromEntries(['low','medium','high','xhigh','max'].map(k=>[k,{supported:true}]));
            result = req.headers['anthropic-version']
                ? {data:[{id:'claude-fixture',display_name:'Claude Local',lifecycle:'active',capabilities:{effort:{supported:true,...effort}}}],has_more:false}
                : {data:[{id:'gpt-image-2.5-flare'}]};
        } else {
            const chunks = []; for await (const chunk of req) chunks.push(chunk);
            const body = JSON.parse(Buffer.concat(chunks));
            if (req.url.endsWith('/images/generations')) {
                assert.equal(body.model,'gpt-image-2.5-flare');
                result = {data:[{b64_json:png}]};
            } else {
                const blocks = answer(body);
                result = {content:blocks,stop_reason:blocks[0].type==='tool_use'?'tool_use':'end_turn'};
            }
        }
        res.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify(result));
    } catch (error) { res.writeHead(500).end(error.message); }
});
const listen = async server => {server.listen(0,'127.0.0.1'); await once(server,'listening'); return server.address().port;};
const providerPort = await listen(provider);
const reservation = createServer();
const port = await listen(reservation);
await new Promise(done=>reservation.close(done));
const local = 'http://127.0.0.1:' + providerPort, origin = 'http://127.0.0.1:' + port;
const host = spawn(resolve(binary),[resolve(runtime)],{stdio:'ignore',env:{...process.env,PORT:String(port),
    ANTHROPIC_BASE_URL:local,OPENAI_BASE_URL:local+'/v1',ANTHROPIC_API_KEY:'fixture',OPENAI_API_KEY:'fixture',
    GRAMLOT_AI_MODELS:'claude-fixture',GRAMLOT_AI_MAX_MESSAGES:'4',GRAMLOT_AI_MAX_IMAGES:'2',NO_PROXY:'127.0.0.1'}});
let browser;
try {
    for(let i=0;i<80;i++){
        if(host.exitCode!==null) throw Error('Gallery terminated during startup');
        if(await fetch(origin).then(r=>r.ok).catch(()=>false)) break;
        await delay(100);
    }
    browser = await chromium.launch({executablePath:process.env.CHROME});
    const page = await browser.newPage();
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    page.setDefaultTimeout(10000);
    const url = stem => origin+'/advanced_gallery/pages/'+stem;
    const editor=page.getByRole('textbox',{name:'Message',exact:true});
    const send=async text=>{await editor.fill(text);await page.getByRole('button',{name:'Send',exact:true}).click();};
    const replies=page.locator('article[data-role="assistant"]');
    await page.goto(url('93-ai/01-chat'));
    await send('hello');await replies.getByText('Local assistant reply',{exact:true}).waitFor();
    await send('/image blue line');await replies.getByRole('img',{name:'Generated image'}).waitFor();
    await send('draw a circle');await replies.getByRole('img',{name:'Generated image'}).nth(1).waitFor();
    assert.equal(await replies.getByRole('img').last().evaluate(img=>img.complete&&img.naturalWidth>0),true);
    await page.getByRole('button',{name:'Chat settings'}).click();await page.locator('#turn-count').filter({hasText:/^3$/}).waitFor();
    await page.getByRole('button',{name:'New conversation'}).click();await replies.first().waitFor({state:'detached'});
    await send('/image another');await page.getByRole('alert').waitFor();assert.equal(await editor.inputValue(),'/image another');
    await page.goto(url('93-ai/02-visual_editor'));await send('Add a heading');
    await replies.getByText('Browser confirmed the edit',{exact:true}).waitFor();
    assert.deepEqual(stages,['assess','docs','edit']);
    assert.match(await page.evaluate(()=>gramlot.data.getItem('__editor.assistant.ack.source')),/Fixture heading/);
    await page.goto(url('92-chat/01-echo'));
    const payload=Buffer.alloc((5<<20)+17);Buffer.from(png,'base64').copy(payload);
    async function pick(files) {
        const next=page.waitForEvent('filechooser');
        await page.getByRole('button',{name:'Add files or images'}).click();
        await(await next).setFiles(files);
    }
    const offsets=new Map();
    let discarded=false;
    await page.route('**/gramlot/upload',async route=>{
        const req=route.request(), headers=req.headers(), offset=Number(headers['x-gramlot-upload-offset']);
        assert.ok(req.postDataBuffer().length <= 256*1024);
        const id=headers['x-gramlot-transfer-id'];
        const seen=offsets.get(id) || [];
        seen.push(offset); offsets.set(id,seen);
        if(!discarded && offset===256*1024) {
            const response=await route.fetch();
            assert.equal(response.status(),200);
            discarded=true;
            await page.evaluate(()=>gramlot._pageStore.socket.close());
            await page.waitForFunction(()=>gramlot._pageStore.reconnecting);
            await route.abort();
        } else await route.continue();
    });
    await pick(['one','two'].map(n=>({name:n+'.png',mimeType:'image/png',buffer:payload})));
    await page.getByRole('button',{name:'Send',exact:true}).click();
    await page.locator('article[data-role="user"] img[alt="two.png"]').waitFor();
    assert.equal(await page.locator('article[data-role="user"] img').count(),2);
    assert.equal(discarded,true);
    assert.equal(offsets.size,2);
    for(const seen of offsets.values()) assert.deepEqual(seen,Array.from({length:Math.ceil(payload.length/262144)},(_,i)=>i*262144));
    const urlOfImage=await page.locator('article[data-role="user"] img').first().getAttribute('src');
    assert.match(urlOfImage,/^\/gramlot\/attachment\//);
    const download=await page.request.get(origin+urlOfImage);
    assert.deepEqual(await download.body(),payload);
    assert.equal((await fetch(origin+urlOfImage)).status,404);
    await pick([{name:'large.txt',mimeType:'text/plain',buffer:Buffer.alloc((1<<20)+1,65)}]);
    await page.getByRole('button',{name:'Send',exact:true}).click();
    await page.locator('article[data-role="user"]').getByText('large.txt',{exact:true}).waitFor();
    assert.deepEqual(errors,[]);
    console.log('Passed AI text, explicit and tool-selected PNG, quota across reset, editor documentation and ACK, attachment boundaries.');
} finally {
    if(browser) await browser.close();
    host.kill();
    await new Promise(done=>provider.close(done));
}
