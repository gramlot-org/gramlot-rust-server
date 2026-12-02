import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const js = resolve(process.env.GRAMLOT_JS ?? resolve(root, '../gramlot/js'));
const examples = resolve(process.env.GRAMLOT_EXAMPLES ?? resolve(root, '../gramlot-examples'));
const {chromium} = createRequire(resolve(examples, 'package.json'))('playwright');
const output = execFileSync('cargo', ['run', '--quiet', '--features', 'tree', '--example', 'textarea_attrs'], {
    cwd: root, encoding: 'utf8', env: {...process.env, GRAMLOT_JS: js},
});
const xml = output.trim();
assert.equal(xml, '<gramlot><main><textBoxArea rows="3::L" live="^editing" id="notes" value="^notes"/></main></gramlot>');

const browser = await chromium.launch({executablePath: process.env.CHROME});
try {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('http://gramlot.test/', route => route.fulfill({
        contentType: 'text/html', body: '<!doctype html><main id="gramlot-root"></main>',
    }));
    await page.route('http://gramlot.test/gramlot.js', route => route.fulfill({
        contentType: 'text/javascript', path: resolve(js, 'dist/gramlot.js'),
    }));
    await page.goto('http://gramlot.test/');
    const field = await page.evaluate(async xml => {
        const {Gramlot, bundledCollections} = await import('/gramlot.js');
        const collections = bundledCollections.filter(c => c.name === 'inputs');
        const app = window.gramlot = new Gramlot({document, transport: false, collections});
        app.data.setItem('notes', 'initial');
        app.data.setItem('editing', false);
        app.src.mountMainSource(xml, null, 'xml');
        const main = app.src.source.getItem('main');
        const [node] = main.getNodes();
        return {tag: node.nodeTag, rows: node.getAttr('rows'), live: node.getAttr('live')};
    }, xml);
    assert.equal(field.tag, 'textBoxArea');
    assert.equal(field.rows, 3);
    assert.equal(field.live, '^editing');

    const textarea = page.locator('#notes textarea');
    assert.equal(await textarea.evaluate(el => el.rows), 3);
    assert.equal(await textarea.inputValue(), 'initial');
    const readNotes = () => page.evaluate(() => window.gramlot.data.getItem('notes'));
    await textarea.fill('deferred');
    assert.equal(await readNotes(), 'initial');
    await textarea.press('Tab');
    assert.equal(await readNotes(), 'deferred');
    await page.evaluate(() => window.gramlot.data.setItem('editing', true));
    await textarea.fill('immediate');
    assert.equal(await readNotes(), 'immediate');
    await page.evaluate(() => window.gramlot.data.setItem('editing', false));
    await textarea.fill('deferred again');
    assert.equal(await readNotes(), 'immediate');
    await textarea.press('Tab');
    assert.equal(await readNotes(), 'deferred again');
    assert.deepEqual(errors, []);
    console.log('Chromium verified the Rust XML, integer rows and reactive live editing.');
} finally {
    await browser.close();
}
