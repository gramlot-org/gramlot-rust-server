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
// The Source block: the header line, one row with native attribute values, the closing line.
const block = output.split('\n').filter(line => line);
assert.equal(block.length, 3);
assert.equal(block[0], '{"__cls":"GramlotBuilderBag"}');
const [parentPath, label, tag, value, attrs] = JSON.parse(block[1]);
assert.deepEqual([parentPath, label, tag, value], [[], 'textBoxArea_0', 'textBoxArea', '::NN']);
assert.deepEqual({...attrs, _meta: undefined}, {rows: 3, live: '^editing', id: 'notes', value: '^notes', _meta: undefined});
assert.equal(block[2], '{"__totalrows":1}');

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
    // The answer of source/main (GC-230 §020): the envelope line, then the Source block of the Rust example.
    await page.route('http://gramlot.test/gramlot/rpc', route => {
        const {id} = JSON.parse(route.request().postData());
        const envelope = JSON.stringify({__envelope: {id, contentType: 'source', __blocks: 1}});
        route.fulfill({contentType: 'application/jsonl', body: envelope + '\n' + output});
    });
    await page.goto('http://gramlot.test/');
    const field = await page.evaluate(async () => {
        const {Gramlot, HttpTransport, bundledCollections} = await import('/gramlot.js');
        const collections = bundledCollections.filter(c => c.name === 'inputs');
        const transport = new HttpTransport('/gramlot/rpc');
        const app = window.gramlot = new Gramlot({document, transport, collections});
        app.data.setItem('notes', 'initial');
        app.data.setItem('editing', false);
        await app.start();
        const main = app.src.source.getItem('main');
        const [node] = main.getNodes();
        return {tag: node.nodeTag, rows: node.getAttr('rows'), live: node.getAttr('live')};
    });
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
    console.log('Chromium verified the Rust .tytxl Source, integer rows and reactive live editing.');
} finally {
    await browser.close();
}
