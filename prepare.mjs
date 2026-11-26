// Prepare the bootstrap and the exact public asset URLs from the selected Gramlot JS build.
import {mkdir, readdir, writeFile} from 'node:fs/promises';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const [js, output] = process.argv.slice(2);
if (!js || !output) throw new Error('Usage: node prepare.mjs <gramlot/js> <output folder>');
const fromCore = path => import(pathToFileURL(resolve(js, path)));
const {GramlotServer, collectionAssets, runtimeAsset} = await fromCore('src/server/index.js');
const {Page} = await fromCore('src/server/page.js');

class BootstrapPage extends Page {
    static title = '__GRAMLOT_PAGE_TITLE__';
}
class BootstrapServer extends GramlotServer {
    resolvePage() { return BootstrapPage; }
    resolveResources() { return {css: [], js: []}; }
}
const server = new BootstrapServer({librarySource: 'local'});
const {html, pageId, nonce} = await server.openPage('/');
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
for (const {url, file} of collectionAssets()) {
    await addFiles(url.slice(0, url.lastIndexOf('/')), dirname(fileURLToPath(file)));
}
const theme = server.themeCss(BootstrapPage)[0];
const themeFile = await server.themeFile(theme);
if (!themeFile) throw new Error('Missing core theme ' + theme);
await addFiles('/themes', dirname(dirname(themeFile)));
await mkdir(output, {recursive: true});
await writeFile(join(output, 'runtime.json'), JSON.stringify({
    html: html.replace(pageId, '__GRAMLOT_PAGE_ID__').replaceAll(nonce, '__GRAMLOT_NONCE__'), files,
}));
