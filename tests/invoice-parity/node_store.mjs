import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {defineModel} from '@asqueel/asqueel-js';
import {openNodePostgres} from '@asqueel/asqueel-js/adapters/postgres';
import {VirtualSelectionStore} from './src/db/virtual-selection.mjs';

const model=defineModel(root=>{
    const db=root.db({name:'postgres',implementation:'postgres'});
    db.options().cachedFetch();
    const pkg=db.packages().package({name:'billing',sqlschema:'billing',sqlprefix:false});
    const row=pkg.table({name:'invoice_row',pkey:'id'});
    for (const [name,dtype] of Object.entries({id:'I',state:'T',issued:'D',qty:'I'})) row.column({name,dtype});
    const detail=pkg.table({name:'detail',pkey:'id'});
    detail.column({name:'id',dtype:'I'});
    detail.column({name:'parent_id',dtype:'I'}).relation({related_column:'billing.invoice_row.id',relation_name:'details'});
    detail.column({name:'amount',dtype:'N'});
    detail.column({name:'label',dtype:'T'});
});
class Store extends VirtualSelectionStore {
    static database='billing';
    static table='billing.invoice_row';
    static fields=['id','state','issued'];
    static columns='$id,$state,$issued';
    static orderBy='$id';
    static groupBy='state';
    static numeric=['id'];
    static limits=['500'];
}
const store=new Store();
store._application=()=>({billing:{async openCachedSelection(){
    const adapter=await openNodePostgres({database:'postgres'},{readOnly:false});
    return {adapter,queries:model.queries(adapter)};
}}});
store.start();
const request={request_id:'invoice',limit:'500',seed:'',sorted_by:'',start:0,count:200};
const qty={kind:'name',value:'qty'};
const plan=JSON.stringify([qty,{kind:'binary',operator:'*',left:qty,right:{kind:'number',value:'1.5'}}]);
const meta={_subscription_metadata:{pageId:'probe'}};
let reply;
store.publish=(topic,result)=>{assert.equal(topic,'selection_totals_result',JSON.stringify(result));reply=result;};
async function check(count){
    const frame=await store.window(request);
    assert.equal(frame.getItem('window.total'),count);
    reply=null;
    store.selection_totals(null,{request:'probe',revision:frame.getItem('window.revision'),plan,...meta});
    await store.pending;
    assert.deepEqual(reply.values.map(Number),[count*2,count*3]);
    for(const start of [0,count-50]){
        store.selection_totals(null,{request:'part',revision:frame.getItem('window.revision'),plan,subtotal:['state'],start,count:50,...meta});
        await store.pending;
        assert.ok(reply.subtotals,JSON.stringify(reply));
        if(count===250){
            if(!start)assert.deepEqual(reply.subtotals,{});
            else assert.deepEqual(reply.subtotals[249][0].values.map(Number),[500,750]);
        } else assert.deepEqual(reply.subtotals[start][0].values.map(Number),[2,3]);
    }
    console.log('Node',count,reply.values.map(Number));
}
try {
    await store.window(request);
    store.selection_column(null,{field:'qty',placement:'after',...meta});
    await store.pending;
    await check(500);
    store.selection_column(null,{field:'@details.amount',placement:'after',operations:'sum',...meta});
    await store.pending;
    const row=(await store.window(request)).getNode('rows.r0').getAttr();
    assert.equal(Number(row[Object.keys(row).find(k=>k.startsWith('agg_'))]),6);
    request.sorted_by='id:d';
    assert.equal((await store.window(request)).getNode('rows.r0').getAttr('id'),500);
    assert.equal(store.report.branches.size,2);
    store.selection_branch(null,{keys:[...store.report.branches.keys()].slice(0,1)});
    await store.pending;
    await check(250);
    store.selection_branch(null,{plan:readFileSync('groups.json','utf8'),tree:false,counter:true});
    await store.pending;
    assert.equal(store.report.window?.getItem('total'),4,store.data.getItem('selection_group_error'));
    assert.equal(store.report.rows.getNodes().reduce((sum,n)=>sum+Number(n.getAttr('m0')),0),125250);
} finally {
    store.close();
    await store.pending;
}
