import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
const {chromium} = createRequire(resolve(process.env.GRAMLOT_EXAMPLES, 'package.json'))('playwright');
const browser = await chromium.launch({headless:true, ...(process.env.CHROME ? {executablePath:process.env.CHROME} : {})});
try {
    const page = await browser.newPage({viewport:{width:1440,height:980}});
    page.setDefaultTimeout(10000);
    const failures = [];
    page.on('pageerror', error => failures.push(error.message));
    const base = process.argv[2];
    await page.goto(base + '/database_gallery/');
    async function open(title, source, helpers) {
        await page.getByRole('searchbox').fill(title);
        await page.getByText(title, {exact:true}).click();
        const url = '/asqueel_gallery/' + source.slice(0, -3) + '?wrapper=data,gallery';
        const lesson = page.frameLocator('iframe[src="'+url+'"]');
        await lesson.getByRole('tab',{name:'Code', exact:true}).click();
        const editor = lesson.locator('pre:visible').filter({hasText:'pub fn main()'}).first();
        const expected = await readFile(resolve(process.env.GRAMLOT_EXAMPLES, 'src/gramlot_examples/asqueel_gallery/pages', source), 'utf8');
        assert.equal(await editor.textContent(), expected);
        for (const helper of helpers) await lesson.getByRole('tab',{name:helper,exact:true}).waitFor();
        await lesson.getByRole('tab',{name:'Example',exact:true}).click();
        return lesson;
    }
    function rpc(name, predicate=()=>true) {
        return page.waitForResponse(r => {
            if (!r.url().endsWith('/gramlot/rpc')) return false;
            const q=r.request().postDataJSON();
            return q.name===name && predicate(q.params);
        });
    }
    const multi = await open('Selecting multiple customers','81-asqueel/02-checkbox_customers.rs',['database.rs','db_select.rs']);
    const state = multi.getByRole('combobox',{name:'State',exact:true});
    await state.waitFor();
    const complete = rpc('dbSelect',p=>p.dbtable==='customers' && p.state==='IT' && p.limit===null);
    await state.fill('Italia');
    await multi.getByRole('option',{name:'Italia'}).click();
    assert.ok((await (await complete).json()).value.rows.length>10);
    const summary=multi.getByRole('combobox',{name:'Selected descriptions'});
    await summary.click();
    const dialog = multi.getByRole('dialog');
    const boxes=dialog.getByRole('checkbox');
    assert.ok(await boxes.count()>10);
    const chosen=[];
    for (const n of [0,1]) {
        chosen.push(await boxes.nth(n).inputValue());
        await boxes.nth(n).check();
    }
    assert.ok(await dialog.isVisible());
    await multi.locator('p').filter({hasText:chosen.join(',')}).waitFor();
    await boxes.nth(1).press('Escape');
    await dialog.waitFor({state:'hidden'});
    const empty=rpc('dbSelect',p=>p.dbtable==='customers' && p.state==='FR' && p.limit===null);
    await state.fill('France');
    await multi.getByRole('option',{name:'France'}).click();
    assert.equal((await (await empty).json()).value.rows.length,0);
    await multi.locator('p').filter({hasText:chosen.join(',')}).waitFor();
    const grid = await open('Displaying query results in a grid','82-grid-database/02-invoice_rows.rs',['database.rs']);
    const count = grid.locator('#db-grid-count');
    await count.filter({hasText:'128'}).waitFor();
    await grid.locator('#db-grid-requested').filter({hasText:'1000'}).waitFor();
    await grid.locator('#db-grid-status').filter({hasText:'Loaded'}).waitFor();
    const quantity=grid.getByRole('columnheader',{name:'Quantity'});
    const cell=grid.locator('td[data-field="quantity"]');
    await cell.first().waitFor();
    await quantity.click();
    await grid.locator('[role="columnheader"][aria-sort="ascending"]').waitFor();
    await quantity.click();
    await grid.locator('[role="columnheader"][aria-sort="descending"]').waitFor();
    const filter=grid.getByRole('searchbox',{name:'Filter rows'});
    await filter.fill('Alba');
    const view=grid.locator('#invoice-row-db-grid [aria-rowcount]');
    await view.evaluate(el=>new Promise((ok,reject)=>{
        if (+el.getAttribute('aria-rowcount') < 129) return ok();
        const timer=setTimeout(()=>{o.disconnect();reject(Error('Filter did not reduce resident rows'));},5000);
        const o=new MutationObserver(()=>{if (+el.getAttribute('aria-rowcount')<129){o.disconnect();clearTimeout(timer);ok();}});
        o.observe(el,{attributes:true,attributeFilter:['aria-rowcount']});
    }));
    await filter.fill('');
    const limit=grid.locator('#db-grid-limit');
    await limit.selectOption('100');
    await count.filter({hasText:'100'}).waitFor();
    await grid.locator('#db-grid-requested').filter({hasText:'100'}).waitFor();
    const reload=rpc('load_rows',p=>p.limit==='100');
    await grid.getByText('Reload',{exact:true}).click();
    assert.ok((await (await reload).json()).value.endsWith('::X'));
    assert.deepEqual(failures,[]);
    console.log('Chromium: Rust source, complete checkbox list and retained selections; grid count, local sort/search, limit and reload passed.');
} catch(error) { console.error(error); throw error; } finally {
    await browser.close();
}
