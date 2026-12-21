import {strict as assert} from 'node:assert';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
const require = createRequire(resolve(process.env.GRAMLOT_EXAMPLES, 'package.json'));
const {chromium} = require('playwright');
const base = process.argv[2];
const route = '/asqueel_gallery/81-asqueel/01-state_customers';
const browser = await chromium.launch({headless:true, ...(process.env.CHROME ? {executablePath:process.env.CHROME} : {})});
try {
    const page = await browser.newPage();
    page.setDefaultTimeout(6500);
    const failures = [];
    const results = [];
    page.on('pageerror', error => failures.push(error.message));
    page.on('response', async response => {
        if (!response.url().endsWith('/gramlot/rpc')) return;
        const params = response.request().postDataJSON();
        if (params.name !== 'dbSelect') return;
        const body = await response.json();
        if (body.error) failures.push(body.error.message);
        results.push({params:params.params, value:body.value});
    });
    await page.goto(base + '/database_gallery/');
    const title = 'Linked state and customer selectors';
    await page.getByRole('searchbox').fill(title);
    await page.getByText(title, {exact:true}).click();
    const preview = page.frameLocator('iframe[src="'+route+'?wrapper=data,gallery"]');
    await preview.getByRole('tab',{name:'Code',exact:true}).click();
    await preview.locator('pre:visible').filter({hasText:'pub fn main()'}).first().waitFor();
    await preview.getByRole('tab',{name:'Example',exact:true}).click();
    await preview.locator('#state').waitFor();
    const frame = page.frames().find(frame => new URL(frame.url()).pathname === route);
    assert.ok(frame);

    const input = id => frame.locator('#'+id).getByRole('combobox');
    const option = (id, text) => frame.locator('#'+id).getByRole('option').filter({hasText:text}).first();
    async function choose(id, text) {
        await input(id).fill(text);
        await option(id,text).click();
    }
    // Drive the actual combobox. The seeded customers include duplicates and wildcard lookalikes.
    async function searchSuggestions(text, ids) {
        const response = page.waitForResponse(r => {
            if (!r.url().endsWith('/gramlot/rpc')) return false;
            const {name, params} = r.request().postDataJSON();
            return name === 'dbSelect' && params.dbtable === 'customers' && params._querystring === text;
        });
        await input('suggestion').fill(text);
        const {value} = await (await response).json();
        assert.deepEqual(value.rows.map(row => row.id), ids);
        const options = frame.locator('#suggestion').getByRole('option');
        await options.first().filter({hasText:value.rows[0].account_name}).waitFor();
        assert.equal(await options.count(), ids.length);
    }
    await searchSuggestions('AL', ['1','2','3']);
    await searchSuggestions('lba', ['1','2','4','3']);
    await searchSuggestions('%', ['5']);
    await searchSuggestions('_', ['5']);
    await input('suggestion').press('Escape');
    await choose('state','Italia');
    await choose('customer','Alba');
    const details = frame.locator('.card.stack').last();
    await details.getByText('Alba',{exact:true}).waitFor();
    await details.getByText('IT',{exact:true}).waitFor();
    await choose('state','France');
    await frame.waitForFunction(() => document.querySelector('#customer')?.control?.getAttribute('aria-invalid') === 'true' || document.querySelector('#customer')?.hasAttribute('invalid'));
    await frame.getByRole('checkbox').check();
    await frame.waitForFunction(() => document.querySelector('#customer')?.control?.getAttribute('aria-invalid') === 'false');
    await input('customer').fill('Zeta');
    await option('customer','Zeta Alba').click();
    await details.getByText('Zeta Alba',{exact:true}).waitFor();
    await choose('suggestion','100%_vero');
    await details.getByText('Roma',{exact:true}).waitFor();
    await input('suggestion').fill('New free name');
    await input('suggestion').press('Enter');
    await details.getByText('New free name',{exact:true}).waitFor();
    await frame.locator('#state-caption').getByRole('button',{name:'Show options'}).click();
    await option('state-caption','Code').click();
    await frame.waitForFunction(() => document.querySelector('#state')?.shadowRoot.querySelector('input')?.value === 'FR');
    assert.ok(results.some(r => r.params.dbtable === 'customers' && r.value?.errors === 'Current value does not fit condition.'));
    assert.ok(results.some(r => r.params.weakCondition && r.params.state === 'FR' && r.value?.rows.some(row => row.account_name === 'Zeta Alba')));
    assert.deepEqual(failures,[]);
    console.log('Chromium: dependent choices, invalid previous customer, weak fallback, auxiliary locality, free text and reactive state caption passed.');
} finally {
    await browser.close();
}
