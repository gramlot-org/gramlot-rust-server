// Build the shared gallery chrome once. Its preview URLs point to the Rust HTTP pages.
import {copyFile, mkdir, mkdtemp, readFile, rm, symlink, writeFile} from 'node:fs/promises';
import {existsSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {createRequire} from 'node:module';
import {buildDirectory} from '@gramlot/gramlot-serverless/directory';

const [examplesRoot, output] = process.argv.slice(2).map(p => resolve(p));
const pkg = join(examplesRoot, 'src/gramlot_examples');
const gallery = join(pkg, 'gallery');
const {buildGallery, navigationDirectory, availableFilters} = await import(pathToFileURL(join(pkg, 'index.js')));
const {assets} = buildGallery();
const read = path => readFile(path, 'utf8');
const catalog = JSON.parse(await read(join(pkg, 'catalog.json')));
const stage = await mkdtemp(join(dirname(output), 'gallery-stage-'));
try {
    const pages = join(stage, 'pages');
    const filters = join(pkg, 'filters.json');
    const subset = [];
    const content = [];
    const indexPages = {};
    const profiles = {};
    const routes = [];
    let remaining = 6;
    for (const family of catalog.families) {
        if (!remaining) break;
        const examples = family.examples.slice(0, remaining);
        remaining -= examples.length;
        subset.push({...family, examples});
        const folder = join(pkg, 'pages', family.folder);
        const group = {key:family.key, title:family.title, readme:await read(join(folder,'README.md')), examples:[]};
        for (const lesson of examples) {
            const base = join(folder, lesson.folder);
            const route = 'pages/' + family.folder + '/' + lesson.folder;
            const dest = join(stage, route);
            await mkdir(dirname(dest), {recursive:true});
            for (const ext of ['.js','.json']) await copyFile(base + ext, dest + ext);
            for (let dir = dirname(route); dir !== '.'; dir = dirname(dir)) {
                const markdown = join(pkg, dir, "00-index.md");
                if (existsSync(markdown)) await copyFile(markdown, join(stage,dir,"00-index.md"));
                const metadata = join(pkg, dir, "00-index.json");
                if (existsSync(metadata)) await copyFile(metadata, join(stage,dir,"00-index.json"));
                const intro = join(pkg, dir, '00-index.js');
                if (existsSync(intro)) {
                    indexPages[dir + '/00-index'] = intro;
                    await copyFile(intro, join(stage, dir, '00-index.js'));
                }
            }
            const data = existsSync(base+'_data.tytx') ? 'Some(include_str!('+JSON.stringify(base+'_data.tytx')+'))' : 'None';
            const args = ['/'+route, lesson.title, base+'.rs'].map(arg => JSON.stringify(arg));
            routes.push('lesson!('+[...args, data].join(', ')+')');
            const sources = {};
            for (const [lang, ext] of [['Rust','rs'], ['Python','py'], ['JavaScript','js']]) sources[lang] = await read(base+'.'+ext);
            group.examples.push({...lesson, frameUrl:'/'+route, readme:await read(base+'.md'), sources});
            const {Page} = await import(pathToFileURL(base+'.js'));
            profiles['/'+route] = {devices:Page.devices, css:existsSync(base+'.css') ? ['/'+route+'.css'] : []};
        }
        content.push(group);
    }
    await copyFile(filters, join(stage,'filters.json'));
    const subsetFile = join(stage,'catalog.json');
    await writeFile(subsetFile, JSON.stringify({common:true, families:subset}));
    const catalogs = [[subsetFile, pages]];
    const rules = availableFilters(buildGallery({catalogs}));
    const directories = {};
    function collect(dir, filter) {
        const bag = navigationDirectory(dir, catalogs, filter);
        for (const node of bag.getNodes()) {
            if (node.attr.directory != null) collect(node.attr.directory, filter);
            if (node.attr.url) node.setAttr({url:'/'+node.attr.url+(indexPages[node.attr.url] ? '/index.html' : '')});
        }
        directories[JSON.stringify([dir,filter])] = bag.toTytx();
    }
    for (const rule of [null, ...rules.map(r=>r.label)]) collect('',rule);
    await writeFile(join(stage,'catalog-data.json'),JSON.stringify({content, directories, rules}));
    await writeFile(join(stage,'index.js'), [
        "import {RustGallery} from '@gramlot/gramlot-examples/gallery/rust-index.js';",
        "import catalog from './catalog-data.json' with {type:'json'};",
        "export class Page extends RustGallery { static catalog = catalog; }",
    ].join('\n'));
    await writeFile(join(stage,'index_aux.js'), 'export {Logic} from '+JSON.stringify(join(gallery,'dist/gallery.js'))+';');
    const require = createRequire(import.meta.url);
    await mkdir(join(stage,'node_modules/@gramlot'),{recursive:true});
    await symlink(dirname(dirname(require.resolve('@gramlot/gramlot/runtime'))), join(stage,'node_modules/@gramlot/gramlot'));
    await symlink(examplesRoot, join(stage,'node_modules/@gramlot/gramlot-examples'));
    // The compiler requires index routes under an absolute page path; lesson previews stay on Rust.
    const copied = Object.entries(assets).filter(([url])=>url === '/gallery/gallery.css' || url.startsWith('/assets/branding/')
        || url.startsWith('/gallery/dist/') || url.startsWith('/gramlot/collections/'))
        .map(([url,{file}])=>({source:file, target:url.slice(1)}));
    await buildDirectory({pages:{index:join(stage,'index.js'), ...indexPages}, output, assets:copied});
    await writeFile(join(dirname(output),'routes.rs'), 'vec![\n'+routes.join(',\n')+'\n]\n');
    await writeFile(join(dirname(output),'lesson-profiles.json'), JSON.stringify(profiles));
} finally {
    await rm(stage,{recursive:true,force:true});
}
