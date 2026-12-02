// Export the installed builder's effective tag names, including collection overrides.
import {readFileSync, writeFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

const [js, output, siteGrammars] = process.argv.slice(2);
const fromCore = path => import(pathToFileURL(resolve(js, path)));
const {GramlotBuilder} = await fromCore('src/builder/gramlot-builder.js');
const require = createRequire(resolve(js, 'package.json'));
const {HtmlBuilder, SvgBuilder} = await import(pathToFileURL(require.resolve('@genrojs/builders')));
const resources = resolve(js, '../src/gramlot/collections');
const json = name => JSON.parse(readFileSync(join(resources, name), 'utf8'));
const names = [...json('standard.json'), ...json('declared.json')];
const collections = names.map(name => json(name+'/grammar.json'));
if (siteGrammars) collections.push(...JSON.parse(readFileSync(siteGrammars, 'utf8')));
const builder = new GramlotBuilder(null, {collections});

const tags = new Set([...Object.keys(builder.schema), ...Object.keys(new SvgBuilder().schema)]);
for (const name of Object.keys(new HtmlBuilder().schema)) {
    const qualified = 'html_'+name;
    if (builder.schemaTag(qualified) === qualified) tags.add(qualified);
}
writeFileSync(output, JSON.stringify({tags:[...tags].sort(), containers:GramlotBuilder.containers}));
