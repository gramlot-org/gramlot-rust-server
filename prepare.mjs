// Prepare the bootstrap and the exact public asset URLs from the selected Gramlot JS build.
import {mkdir, readdir, readFile, realpath, writeFile} from 'node:fs/promises';
import {dirname, join, resolve} from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath, pathToFileURL} from 'node:url';

const [js, output, mode, configPath] = process.argv.slice(2);
const examples = mode === '--site' ? null : mode;
if (mode === '--site' && !configPath) throw new Error('Pass a gramlot.build.json after --site');
if (!js || !output) throw new Error('Usage: node prepare.mjs <gramlot/js> <output folder>');
if (examples) {
    const require = createRequire(import.meta.url);
    const shellRuntime = await realpath(require.resolve('@gramlot/gramlot/runtime'));
    if (shellRuntime !== await realpath(resolve(js, 'dist/gramlot.js'))) {
        throw new Error('The gallery shell and Rust lessons must resolve the same Gramlot JS installation');
    }
}
const fromCore = path => import(pathToFileURL(resolve(js, path)));
const {GramlotServer, collectionAssets, runtimeAsset} = await fromCore('src/server/index.js');
const {Page} = await fromCore('src/server/page.js');

const {declaredCollections} = await fromCore('dist/declared-collections.js');
const galleryCollections = examples
    ? (await import(pathToFileURL(resolve(examples, 'src/gramlot_examples/gallery/collections.js')))).collections : [];

const site = mode === '--site'
    ? await (await import('./site-collections.mjs')).prepareSiteCollections(js, configPath)
    : {descriptors:[], files:{}};

const gallery = examples ? await import(pathToFileURL(resolve(examples, 'src/gramlot_examples/gallery/localized.js'))) : null;
class BootstrapPage extends Page {
    static title = '__GRAMLOT_PAGE_TITLE__';
}
class BootstrapServer extends GramlotServer {
    static sourceLanguage = examples ? gallery.sourceLanguage : null;
    static localizer = examples ? gallery.galleryLocalizer : null;
    get capabilities() { return ['upload','pageStoreReconnect']; }
    resolvePage(path) {
        const profile = profiles[path];
        return class extends BootstrapPage {
            static gramlots = (profile?.collections ?? []).map(name => {
                const descriptor = [...galleryCollections, ...declaredCollections].find(collection => collection.name === name);
                if (!descriptor) throw new Error('Unknown collection ' + name);
                return descriptor;
            });
            static locale = profile?.locale;
            static timeZone = profile?.timeZone;
        };
    }
    resolveResources(path) { return {css: profiles[path]?.css ?? [], js: profiles[path]?.js ?? []}; }
}
const server = new BootstrapServer({uploadUrl:'/gramlot/upload', librarySource: 'local', collections: [...galleryCollections, ...site.descriptors]});
const profiles = examples ? JSON.parse(await readFile(join(output, 'lesson-profiles.json'), 'utf8')) : {};
async function template(path) {
    const {html,pageId,nonce} = await server.openPage(path, {websocketUrl: profiles[path]?.websocketUrl});
    return html.replace(pageId,'__GRAMLOT_PAGE_ID__').replaceAll(nonce,'__GRAMLOT_NONCE__');
}
const html = await template('/');
const templates = {};
const files = {
    ...site.files,
    [server.runtimeUrl]: fileURLToPath(runtimeAsset()),
    [server.markdownUrl]: fileURLToPath(runtimeAsset('gramlot-markdown.js')),
    [server.inspectorUrl]: createRequire(resolve(js, 'package.json')).resolve('@gramlot/gramlot/tools/inspector'),
};
async function addFiles(url, folder) {
    for (const entry of await readdir(folder, {withFileTypes: true})) {
        const path = join(folder, entry.name);
        const key = url + '/' + entry.name;
        if (entry.isDirectory()) await addFiles(key, path);
        else if (entry.isFile()) files[key] = path;
    }
}
const theme = server.themeCss(BootstrapPage)[0];
const themeFile = await server.themeFile(theme);
if (!themeFile) throw new Error('Missing core theme ' + theme);
if (examples) {
    const shell = join(output, 'shell');
    files['/catalog.json'] = resolve(output, 'catalog.json');
    for (const key of ['tutorial_gallery','chart_gallery','advanced_gallery','asqueel_gallery']) {
        files['/'+key+'/catalog.json'] = resolve(output, key+'-catalog.json');
    }
    await addFiles('', shell);
    for (const [path, profile] of Object.entries(profiles)) {
        templates[path] = await template(path);
        for (const url of [...profile.css, ...profile.js.map(resource => resource.url)]) {
            if (url.startsWith('/themes/')) continue;
            files[url] = profile.resources?.[url] ?? resolve(examples, 'src/gramlot_examples', '.'+url);
        }
    }
}
await addFiles('/themes', dirname(dirname(themeFile)));
for (const {url, file} of collectionAssets()) {
    await addFiles(url.slice(0, url.lastIndexOf('/')), dirname(fileURLToPath(file)));
}
await mkdir(output, {recursive: true});
if (mode === '--site') {
    // Cargo composes the very same grammar documents selected for this bootstrap.
    await writeFile(join(output, 'site-grammars.json'), JSON.stringify(site.descriptors.map(item => item.grammar)));
}
await writeFile(join(output, 'runtime.json'), JSON.stringify({
    html, templates, files, sourceLanguage: BootstrapServer.sourceLanguage,
    forms: examples ? JSON.parse(await readFile(join(output, 'quantity-forms.json'), 'utf8')) : {},
    translations: examples ? JSON.parse(await readFile(join(output, 'translations.json'), 'utf8')) : null,
}));
