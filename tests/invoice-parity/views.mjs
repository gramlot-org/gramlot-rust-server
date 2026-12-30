import assert from 'node:assert/strict';
import {Page} from '@gramlot/gramlot/page';
import pg from 'pg';

export class Invoice extends Page {
    main() {}
    async views(params) {
        const db=new pg.Client();
        await db.connect();
        try {
            const {rows}=await db.query('select invoice_views($1,$2,$3) as result',[this.requestIdentity,'/invoice',JSON.stringify(params)]);
            return ['list','load'].includes(params.action)?rows[0].result:true;
        } finally { await db.end(); }
    }
}
Invoice.registerEndpoint('views');
function call(identity,action,attrs={}) {
    const page=new Invoice();
    Object.defineProperty(page,'requestIdentity',{value:identity});
    return page.views({action,grid:'invoice',...attrs});
}
assert.deepEqual(JSON.parse(await call('bob','load',{name:'Private'})),{cells:[],sets:[]});
assert.equal(JSON.parse(await call('alice','load',{name:'Private'})).cells[0].name,'Net');
assert.deepEqual(JSON.parse(await call('alice','list',{grid:'lines'})),[]);
assert.deepEqual(JSON.parse(await call('alice','list')),[{name:'Private',favorite:true,default:false},{name:'New',favorite:false,default:true}]);
await call('bob','delete',{name:'Private'});
await call('alice','favorite',{name:'Private',enabled:false});
assert.deepEqual(JSON.parse(await call('bob','list')),[]);
assert.equal(JSON.parse(await call('alice','list')).every(v=>!v.favorite),true);
await assert.rejects(call('bob','load',{name:'Private',user:'alice'}),/Invalid view request/);
console.log('Node cross-provider persistence, favorite and private delete passed');
