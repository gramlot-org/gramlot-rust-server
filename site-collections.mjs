// Prepare site-owned collections with the generator used by the Gramlot JS build.
import {mkdir, mkdtemp, readFile, realpath, rename, rm} from 'node:fs/promises';
import {createRequire} from 'node:module';
import {dirname, join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

export async function prepareSiteCollections(js, filename) {
    const configPath = resolve(filename);
    const projectRoot = dirname(configPath);
    const require = createRequire(join(projectRoot, 'package.json'));
    if (await realpath(require.resolve('@gramlot/gramlot/runtime')) !== await realpath(join(js, 'dist/gramlot.js'))) {
        throw new Error('The site collections and bootstrap must use the same Gramlot JS installation');
    }
    const config = JSON.parse(await readFile(configPath, 'utf8'));
    if (config.externals?.length) throw new Error('Rust site preparation currently supports collections built together');
    const output = resolve(projectRoot, config.output);
    await mkdir(output, {recursive:true});
    const stagingDirectory = await mkdtemp(join(output, '.build-'));
    try {
        const {generate} = await import(pathToFileURL(resolve(js, '../tools/gramlot-builder/src/generate.js')));
        const result = await generate({protocolVersion:1, operation:'build', configPath, projectRoot,
            stagingDirectory, config, externals:[]});
        return await collectArtifacts(result.collections, stagingDirectory, output);
    } finally {
        await rm(stagingDirectory, {recursive:true, force:true});
    }
}

async function collectArtifacts(records, stagingDirectory, output) {
    const descriptors = [], files = {};
    for (const record of records) {
        const hash = record.buildId.slice(7);
        const directory = join(output, hash);
        const prepared = join(stagingDirectory, ...record.pythonPackage.split('.'));
        try {
            await rename(prepared, directory);
        } catch (error) {
            // Another preparation may already have published these exact bytes.
            if (error.code !== 'ENOTEMPTY' && error.code !== 'EEXIST') throw error;
        }
        const root = `/gramlot/collections/${encodeURIComponent(record.name)}/${hash}/`;
        const grammar = JSON.parse(await readFile(join(directory, record.grammar), 'utf8'));
        const libraries = {};
        for (const file of record.files) {
            if (!file.startsWith('assets/')) continue;
            files[root + file] = join(directory, file);
            const library = /^assets\/libraries\/([A-Za-z]\w*)\.js$/.exec(file);
            if (library) libraries[library[1]] = root + file;
        }
        descriptors.push({name:record.name, grammar, buildId:record.buildId, dependencies:record.dependencies,
            module:root + record.module, css:record.css.map(file => root + file), libraries});
    }
    return {descriptors, files};
}
