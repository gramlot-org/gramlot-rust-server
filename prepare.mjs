// Prepare the bootstrap and the exact public asset URLs from the selected Gramlot JS build.
import {mkdir, readdir, readFile, writeFile} from 'node:fs/promises';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const [js, output, examples] = process.argv.slice(2);
if (!js || !output) throw new Error('Usage: node prepare.mjs <gramlot/js> <output folder>');
const fromCore = path => import(pathToFileURL(resolve(js, path)));
const {GramlotServer, collectionAssets, runtimeAsset} = await fromCore('src/server/index.js');
const {Page} = await fromCore('src/server/page.js');

class BootstrapPage extends Page {
    static title = '__GRAMLOT_PAGE_TITLE__';
}
class BootstrapServer extends GramlotServer {
    resolvePage(path) { return class extends BootstrapPage { static devices = profiles[path]?.devices ?? []; }; }
    resolveResources(path) { return {css: profiles[path]?.css ?? [], js: []}; }
}
const server = new BootstrapServer({librarySource: 'local'});
const profiles = examples ? JSON.parse(await readFile(join(output, 'lesson-profiles.json'), 'utf8')) : {};
async function template(path) {
    const {html,pageId,nonce} = await server.openPage(path);
    return html.replace(pageId,'__GRAMLOT_PAGE_ID__').replaceAll(nonce,'__GRAMLOT_NONCE__');
}
const html = await template('/');
const templates = {};
const files = {
    [server.runtimeUrl]: fileURLToPath(runtimeAsset()),
    [server.markdownUrl]: fileURLToPath(runtimeAsset('gramlot-markdown.js')),
};
async function addFiles(url, folder) {
    for (const entry of await readdir(folder, {withFileTypes: true})) {
        const path = join(folder, entry.name);
        const key = url + '/' + entry.name;
        if (entry.isDirectory()) await addFiles(key, path);
        else if (entry.isFile()) files[key] = path;
    }
}
if (examples) {
    const shell = join(output, 'shell');
    await addFiles('', shell);
    files['/'] = join(shell, 'index.html');
    for (const key of Object.keys(files)) {
        if (key.endsWith('/index.html') && key !== '/index.html') {
            // The exported introduction pages use relative scripts from their directory.
            files[key.slice(0,-'index.html'.length)] = files[key];
        }
    }
    for (const [path, profile] of Object.entries(profiles)) {
        templates[path] = await template(path);
        for (const css of profile.css) files[css] = resolve(examples, 'src/gramlot_examples', '.'+css);
    }
}
for (const {url, file} of collectionAssets()) {
    await addFiles(url.slice(0, url.lastIndexOf('/')), dirname(fileURLToPath(file)));
}
const theme = server.themeCss(BootstrapPage)[0];
const themeFile = await server.themeFile(theme);
if (!themeFile) throw new Error('Missing core theme ' + theme);
await addFiles('/themes', dirname(dirname(themeFile)));
await mkdir(output, {recursive: true});
await writeFile(join(output, 'runtime.json'), JSON.stringify({
    html, templates, files,
}));
