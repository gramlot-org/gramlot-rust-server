import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {build} from 'esbuild';
import {chromium,webkit} from 'playwright';
import {GramlotServer} from '@gramlot/gramlot/server';
import {Invoice} from './views.mjs';

const core=process.cwd()+'/../build/source-dependencies/gramlot';
const source=readFileSync('personal.tytx','utf8').trim();
const server=new (class extends GramlotServer {
    async resolvePage(){return Invoice;}
    async resolveResources(){return {css:[],js:[]};}
})();
const script=(await build({bundle:true,format:'esm',write:false,loader:{'.css':'text'},stdin:{
    resolveDir:core+'/js/src',contents:`
import {Gramlot} from './index.js';
import inputs from './components/inputs.js';
import layout from './components/layout.js';
import grid from './components/grid.js';
const app=new Gramlot({document,pageId:document.documentElement.dataset.page,collections:[inputs,layout,grid],locale:'en-US'});
grid.registerCommands(app);
app.src.startSource(${JSON.stringify(source)});`}})).outputFiles[0].text;

for(const engine of [chromium,webkit]){
    const browser=await engine.launch();
    try {
        const owner=engine.name();
        const page=await browser.newPage({viewport:{width:1280,height:800}});
        page.setDefaultTimeout(9000);
        const errors=[];
        page.on('pageerror',err=>errors.push(err.message));
        let identity, pageId;
        await page.route('https://invoice.test/**',async route=>{
            const url=new URL(route.request().url());
            if(url.pathname==='/gramlot/rpc'){
                const result=await server.call(route.request().postData(),{owner,identity});
                if(result.includes('"__error"'))console.log(result.slice(0,240));
                return route.fulfill({contentType:'application/json',body:result});
            }
            if(url.pathname==='/gramlot/close')return route.fulfill({status:204});
            return route.fulfill({contentType:'text/html',body:'<!doctype html><html lang="en" data-page="'+pageId+'"><main id="gramlot-root"></main></html>'});
        });
        const rpc=()=>page.waitForResponse('https://invoice.test/gramlot/rpc');
        const grid=page.locator('gramlot-grid').first();
        const heading=name=>grid.getByRole('columnheader',{name,exact:true});
        async function open(who,expected){
            identity=owner+'-'+who;
            ({pageId}=await server.openPage('/',{owner,identity}));
            await page.goto('https://invoice.test/');
            await page.addStyleTag({path:core+'/themes/gramlot-base/theme.css'});
            const listed=rpc();
            await page.addScriptTag({type:'module',content:script});
            const response=await listed;
            if(who==='bob')assert.ok(!(await response.text()).includes('Net view'));
            await heading(expected).waitFor();
            await grid.getByText('27,502.36',{exact:true}).waitFor();
            assert.equal(await page.evaluate(()=>Object.keys(localStorage).filter(k=>k.startsWith('gramlot.grid.views.')).length),0);
        }
        await open('alice','Total');
        const button=name=>page.getByRole('button',{name,exact:true});
        const ask=page.locator('dialog.gramlot-ask');
        await heading('Total').click({modifiers:['Shift'],delay:700});
        await ask.locator('input').first().fill('Net');
        await button('Confirm').click();
        await heading('Net').waitFor();
        for(const op of ['save','favorite','default']){
            await button('Grid configurator').click();
            await button(op==='save'?'Save view':'Load view').click();
            if(op==='save')await ask.locator('input').first().fill('Net view');
            else {
                if(op==='default')assert.match(await ask.locator('select').first().innerText(),/★/);
                await ask.locator('select').last().selectOption(op);
            }
            await Promise.all([rpc(),button('Confirm').click()]);
        }
        await open('bob','Total');
        await page.setViewportSize({width:390,height:820});
        await open('alice','Net');
        assert.deepEqual(errors,[]);
        console.log(engine.name(),'same browser, two host identities, desktop to mobile default passed');
    } finally {await browser.close();}
}
