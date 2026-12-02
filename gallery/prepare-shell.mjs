// Build the shared gallery chrome once. Its preview URLs point to the Rust HTTP pages.
import {copyFile, mkdir, mkdtemp, readdir, readFile, rm, symlink, writeFile} from 'node:fs/promises';
import {existsSync} from 'node:fs';
import {basename, dirname, join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {createRequire} from 'node:module';
import {GramlotServer} from '@gramlot/gramlot/server';
import {buildDirectory} from '@gramlot/gramlot-serverless/directory';

const [examplesRoot, output] = process.argv.slice(2).map(p => resolve(p));
const pkg = join(examplesRoot, 'src/gramlot_examples');
const gallery = join(pkg, 'gallery');
const {buildGallery, navigationDirectory, availableFilters, readFilters, resolveSourceFiles} = await import(pathToFileURL(join(pkg, 'index.js')));
const {otherSourceVersions} = await import(pathToFileURL(join(gallery, 'source-versions.js')));
const {assets} = buildGallery();
const mobileRoot=join(examplesRoot,'deploy/galleries/public-module/mobile_application');
const mobileCatalog=JSON.parse(await readFile(join(mobileRoot,'catalog.json'),'utf8'));
const mobileMount='/gallery/mobile-application';
const mobileRegistration={catalog:mobileCatalog,mount:mobileMount,integration:mobileMount+'/device-provider.js',prerequisites:[]};
const read = path => readFile(path, 'utf8');

const stage = await mkdtemp(join(dirname(output), 'gallery-stage-'));
try {
    const require = createRequire(import.meta.url);
    await mkdir(join(stage,'node_modules/@gramlot'),{recursive:true});
    await symlink(dirname(dirname(require.resolve('@gramlot/gramlot/runtime'))), join(stage,'node_modules/@gramlot/gramlot'));
    await symlink(examplesRoot, join(stage,'node_modules/@gramlot/gramlot-examples'));
    const indexPages = {};
    const profiles = {};
    const routes = [];
    async function prepareCatalogue(key, title, catalogRoot, sources) {
        // Every catalogue has its own mount, as on the Python and Node hosts: Base is /gallery/.
        const mount = key + '/';
        const directory = join(stage, key);
        const pages = join(directory, 'pages');
        await mkdir(pages, {recursive:true});
        const subset = [];
        const lessonUrls = new Map();
        const content = [];
        const introPath = join(catalogRoot, 'pages/00-index.js');
        indexPages[key + '/pages/00-index'] = introPath;
        const families = [];
        for (const [catalogFile, sourcePages] of sources) {
            const catalog = JSON.parse(await read(join(pkg, catalogFile)));
            for (const family of catalog.families) {
                families.push({family, sourcePages:join(pkg,sourcePages), sourceRoot:dirname(join(pkg,catalogFile))});
            }
        }
        for (const {family, sourcePages, sourceRoot} of families) {
            const store = family.key === 'pagestore-lessons';
            const chat = ['chat-lessons','ai-lessons'].includes(family.key);
            const database = ['invoice-model', 'base-asqueel', 'database-selection', 'database-record', 'base-db-grid'].includes(family.key);
            const folder = join(sourcePages, family.folder);
            const examples = family.examples.filter(lesson => existsSync(join(folder, lesson.folder + (lesson.requires?.includes('python') ? '.py' : '.rs'))));
            if (examples.length !== family.examples.length) {
                const missing = family.examples.filter(lesson => !examples.includes(lesson));
                throw new Error('Missing Rust lesson in ' + key + ': ' + missing.map(lesson => lesson.key).join(', '));
            }
            if (!examples.length) continue;
            subset.push({...family, examples});
            const group = {key:family.key, group:family.group, folder:family.folder, title:family.title, readme:await read(store ? join(sourceRoot,'README.md') : join(folder, key === 'chart_gallery' || key === 'tutorial_gallery' || key === 'asqueel_gallery' || database || chat ? '00-index.md' : 'README.md')), examples:[]};
            for (const lesson of examples) {
                const base = join(folder, lesson.folder);
                const route = 'pages/' + family.folder + '/' + lesson.folder;
                const dest = join(directory, route);
                const pythonOnly = lesson.requires?.includes('python');
                const url = '/' + mount + route + (pythonOnly ? '/index.html' : '');
                lessonUrls.set(route, url);
                await mkdir(dirname(dest), {recursive:true});
                for (const ext of pythonOnly ? ['.py'] : ['.rs','.json']) await copyFile(base + ext, dest + ext);
                for (let dir = dirname(route); dir !== '.'; dir = dirname(dir)) {
                    const markdown = join(sourceRoot, dir, "00-index.md");
                    if (existsSync(markdown)) await copyFile(markdown, join(directory,dir,"00-index.md"));
                    const metadata = join(sourceRoot, dir, "00-index.json");
                    if (existsSync(metadata)) await copyFile(metadata, join(directory,dir,"00-index.json"));
                    const intro = join(sourceRoot, dir, '00-index.js');
                    if (dir !== 'pages' && existsSync(intro)) {
                        indexPages[mount + dir + '/00-index'] = intro;
                        await copyFile(intro, join(directory, dir, '00-index.js'));
                    }
                }
                if (pythonOnly) {
                    indexPages[mount + route] = join(gallery, 'python-lesson.js');
                    group.examples.push({...lesson, frameUrl:url, readme:await read(base + '.md'), source:null,
                        otherSources:otherSourceVersions(base, 'Rust')});
                    continue;
                }
                const data = existsSync(base+'_data.tytx') ? 'Some(include_str!('+JSON.stringify(base+'_data.tytx')+'))' : 'None';
                const args = [url, lesson.title, base+'.rs'].map(arg => JSON.stringify(arg));
                routes.push('lesson!('+[...args, data, lesson.presentation === 'content'].join(', ')+')');
                const helpers = lesson.sourceFiles ? resolveSourceFiles(sourceRoot, lesson.sourceFiles) : [];
                for (const [index, helper] of helpers.entries()) {
                    const staged = join(directory, lesson.sourceFiles[index]);
                    await mkdir(dirname(staged), {recursive:true});
                    await copyFile(helper, staged);
                }
                const entry = {...lesson,
                    otherSources:otherSourceVersions(base, 'Rust', helpers),
                    sourceFiles:await Promise.all(helpers.filter(file => file.endsWith('.rs')).map(async file => ({
                        name:basename(file), content:await read(file)}))), frameUrl:url, readme:await read(base+'.md'), source:await read(base+'.rs')};
                group.examples.push(entry);
                if (store || ['system-analysis','asqueel-cached'].includes(family.key)) {
                    profiles[url] = {websocketUrl:'/gramlot/store', collections:family.key === 'asqueel-cached' ? ['selection_trial'] : [], css:[], js:[]};
                    continue;
                }
                if (database) {
                    const aux = base + '_aux.js';
                    const js = existsSync(aux) ? [{url:url + '_aux.js', group:null}] : [];
                    if (js.length) entry.logic = await read(aux);
                    profiles[url] = {
                        css:lesson.folder === '01-state_customers' ? ['/themes/gramlot-base/theme.css'] : [],
                        js, resources:Object.fromEntries(js.map(item => [item.url, aux])),
                    };
                    continue;
                }
                const module = chat ? {} : await import(pathToFileURL(base+'.js'));
                const js = [];
                if ('Logic' in module) js.push({url:url+'.js', group:null});
                if (existsSync(base+'_aux.js')) js.push({url:url+'_aux.js', group:null});
                if (js.length > 1) throw new Error('Two logic modules for ' + route);
                if (js.length) entry.logic = await read(base + ('Logic' in module ? '.js' : '_aux.js'));
                if (chat) {
                    const shared = join(pkg, 'trials/chat');
                    const assistant = join(pkg, 'trials/visual_editor_chat');
                    const files = [join(shared, 'chat_ui.rs'), join(shared, 'conversation.rs')];
                    if (lesson.key === 'chat-01') files.push(join(folder, 'order.grmt.xml'));
                    else {
                        files.push(join(shared, 'providers.rs'));
                        if (lesson.key === 'ai-01') files.push(join(shared, 'base_prompt.txt'), join(shared, 'anthropic_chat.tools.json'));
                        else files.push(join(assistant, 'documentation.rs'), join(assistant, 'documentation.json'), join(assistant, 'assistant.tools.json'));
                    }
                    const languages = {rs:'Rust', xml:'XML', txt:'Text', json:'JSON'};
                    for (const file of files) entry.sourceFiles.push({name:basename(file), language:languages[file.split('.').at(-1)], content:await read(file)});
                    const resources = Object.fromEntries([...(existsSync(base+'.css') ? [[url+'.css',base+'.css']] : []), ...js.map(r => [r.url,base + r.url.slice(url.length)])]);
                    profiles[url] = {websocketUrl:'/gramlot/store', devices:lesson.key === 'ai-02' ? ['desktop','tablet'] : [], css:Object.keys(resources).filter(k=>k.endsWith('.css')), js, resources};
                    continue;
                }
                // The URL mount and the source folder differ for Base: map each companion to its file.
                const resources = Object.fromEntries([...(existsSync(base+'.css') ? [[url+'.css',base+'.css']] : []), ...js.map(r => [r.url,base + r.url.slice(url.length)])]);
                profiles[url] = {devices:module.Page.devices, locale:module.Page.locale,
                    timeZone:module.Page.timeZone, collections:(module.Page.gramlots ?? []).map(c=>c.name),
                    css:[...(module.Page.css ?? []), ...(existsSync(base+'.css') ? [url+'.css'] : [])], js, resources};
            }
            if (store) {
                // Nested family pages have their own routes, outside the lesson navigation.
                for (const file of await readdir(folder)) {
                    if (!file.endsWith('.rs') || examples.some(e => e.folder + '.rs' === file)) continue;
                    const stem = file.slice(0, -3);
                    const info = JSON.parse(await read(join(folder, stem + '.json')));
                    if (info.catalogued !== false) continue;
                    await copyFile(join(folder, stem + '.json'), join(pages, family.folder, stem + '.json'));
                    const route = '/' + mount + 'pages/' + family.folder + '/' + stem;
                    routes.push('lesson!(' + [route, info.title, join(folder, file)].map(v=>JSON.stringify(v)).join(', ') + ', None, false)');
                    profiles[route] = {websocketUrl:'/gramlot/store', css:[], js:[]};
                }
            }
            content.push(group);
        }
        await copyFile(join(catalogRoot,'filters.json'), join(directory,'filters.json'));
        const subsetFile = join(directory,'catalog.json');
        await writeFile(subsetFile, JSON.stringify({common:true, families:subset}));
        await copyFile(subsetFile, join(dirname(output), key === 'gallery' ? 'catalog.json' : key + '-catalog.json'));
        // Base uses the same complete lesson catalogue as the Python and Node hosts.
        const catalogs = key === 'gallery' ? [] : [[subsetFile, pages]];
        const rules = availableFilters({families:subset, filters:readFilters(subsetFile)});
        const directories = {};
        function collect(dir, filter) {
            const bag = navigationDirectory(dir, catalogs, filter, '.rs');
            for (const node of bag.getNodes()) {
                if (node.attr.directory != null) collect(node.attr.directory, filter);
                const url = node.attr.url;
                if (url) {
                    const index = mount + url;
                    node.setAttr({url:lessonUrls.get(url) ?? '/' + index + (indexPages[index] ? '/index.html' : '')});
                }
            }
            directories[JSON.stringify([dir,filter])] = bag.toTytx();
        }
        for (const rule of [null, ...rules.map(r=>r.label)]) collect('',rule);
        await writeFile(join(directory,'catalog-data.json'),JSON.stringify({content, directories, rules}));
        const catalogue = join(directory, 'catalogue.js');
        await writeFile(catalogue, [
            "import {RustGallery} from '@gramlot/gramlot-examples/gallery/rust-index.js';",
            "import catalog from './catalog-data.json' with {type:'json'};",
            `export class Page extends RustGallery {
                static catalog = catalog;
                static galleryModules = ${JSON.stringify(key === 'gallery' ? [mobileRegistration] : [])};
                static title = ${JSON.stringify(title)};
                static workspaceGallery = ${JSON.stringify(key)};
                static introductionUrl = ${JSON.stringify('/'+key+'/pages/00-index/index.html')};
                static logoUrl = '/assets/branding/svg/gramlot-horizontal-primary.svg';
            }`,
        ].join('\n'));
        await writeFile(join(directory,'catalogue_aux.js'), 'export {Logic} from '+JSON.stringify(join(gallery,'dist/gallery.js'))+';');
        indexPages[key + '/catalogue'] = catalogue;
        const workspace = join(directory, 'workspace.js');
        await writeFile(workspace, [
            "import {GalleryWorkspace} from '@gramlot/gramlot-examples/gallery/workspace.js';",
            `export class Page extends GalleryWorkspace { static initialGallery = ${JSON.stringify(key)}; }`,
        ].join('\n'));
        await writeFile(join(directory,'workspace_aux.js'), "export {Logic} from '@gramlot/gramlot-examples/gallery/workspace.js';");
        indexPages[key] = workspace;
        if (key === 'tutorial_gallery') indexPages.index = workspace;
    }
    const tutorial = JSON.parse(await read(join(pkg, 'tutorial_gallery/catalogs.json')));
    await prepareCatalogue('tutorial_gallery', 'Tutorial', join(pkg, 'tutorial_gallery'), tutorial);
    const charts = JSON.parse(await read(join(pkg,'chart_gallery/catalogs.json')));
    await prepareCatalogue('gallery', 'Base', pkg, [['catalog.json', 'pages']]);
    await prepareCatalogue('chart_gallery', 'Chart', join(pkg, 'chart_gallery'), charts);
    const asqueel = JSON.parse(await read(join(pkg,'asqueel_gallery/catalogs.json')));
    await prepareCatalogue('asqueel_gallery', 'Asqueel', join(pkg, 'asqueel_gallery'), asqueel);
    const advanced = JSON.parse(await read(join(pkg, 'advanced_gallery/catalogs.json')));
    await prepareCatalogue('advanced_gallery', 'Advanced', join(pkg, 'advanced_gallery'), advanced);
    // The compiler requires index routes under an absolute page path; lesson previews stay on Rust.
    const copied = Object.entries(assets).filter(([url])=>url === '/gallery/gallery.css' || url === '/trials/menu/theme_preview.js' || url.startsWith('/assets/branding/')
        || url.startsWith('/gallery/dist/') || url.startsWith('/gramlot/collections/'))
        .map(([url,{file}])=>({source:file, target:url.slice(1)}));
    copied.push({source:join(gallery, 'asqueel.svg'), target:'gallery/gallery/asqueel.svg'});
    for(const entry of mobileCatalog.entries.filter(e=>!e.requires.length)) {
        const url=mobileMount+'/'+entry.path;
        routes.push('lesson!('+[url,entry.title,join(mobileRoot,'native',entry.id+'.rs')].map(JSON.stringify).join(', ')+', None, false)');
        profiles[url]={css:['/themes/gramlot-base/theme.css','/themes/gramlot-compact/theme.css','/themes/mela/theme.css',mobileMount+'/index.css'],js:[{url:mobileMount+'/'+entry.id+'.js',group:null}],resources:{[mobileMount+'/'+entry.id+'.js']:join(mobileRoot,'pages',entry.id+'.js'),[mobileMount+'/index.js']:join(mobileRoot,'pages/index.js'),[mobileMount+'/index.css']:join(mobileRoot,'pages/index.css')}};
    }
    for(const [name,type] of [['device-provider.js','assets'],['barcode-test.png','assets'],['barcode-test-code128.png','assets'],['index.css','pages'],['index.js','pages']])copied.push({source:join(mobileRoot,type,name),target:mobileMount.slice(1)+'/'+name});
    const {runtimeUrl, markdownUrl} = new GramlotServer();
    await buildDirectory({pages:indexPages, output, assets:copied, hostedRuntime: {runtimeUrl, markdownUrl}});
    await writeFile(join(dirname(output),'routes.rs'), 'vec![\n'+routes.join(',\n')+'\n]\n');
    await writeFile(join(dirname(output),'lesson-profiles.json'), JSON.stringify(profiles));
} finally {
    await rm(stage,{recursive:true,force:true});
}
