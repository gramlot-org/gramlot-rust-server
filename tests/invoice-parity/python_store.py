"""Use the adapter's grouped detail store against the disposable Rust invoice fixture."""
import json
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from asqueel import AsqueelDb, SqlDatabaseConfig
from gramlot_py_server.db.group_report import _BranchSelection
from gramlot_py_server.db.virtual_selection import VirtualSelectionStore


class Configuration(SqlDatabaseConfig):
    def main(self, root):
        db = root.db('postgres', implementation='postgres')
        db.options().cachedFetch()
        pkg = db.packages().package('billing', sqlschema='billing', sqlprefix=False)
        row = pkg.table('invoice_row', pkey='id')
        row.column('id', dtype='I')
        row.column('state', dtype='T')
        row.column('issued', dtype='D')
        row.column('qty', dtype='I')
        detail = pkg.table('detail', pkey='id')
        detail.column('id', dtype='I')
        detail.column('parent_id', dtype='I').relation('billing.invoice_row.id', relation_name='details')
        detail.column('amount', dtype='N')
        detail.column('label', dtype='T')


class Store(_BranchSelection, VirtualSelectionStore):
    database = 'billing'
    table = 'billing.invoice_row'
    fields = ('id', 'state', 'issued')
    columns = '$id,$state,$issued'
    order_by = '$id'
    limits = (500,)
    _column_types = dict(id='L', state='T', issued='D')
    _column_specs = [dict(field=f, caption=f, active=True, style={}) for f in fields]
    _report_limit = '500'
    _report_plan = [dict(field='state', mode='break', caption='State')]
    _report_fields = [('id', 'ID', 'L'), ('state', 'State', 'T'), ('issued', 'Date', 'D')]


def check(count):
    frame = store.data['selection_detail']
    assert frame['window.total'] == count, frame['window.total']
    with patch.object(store, 'publish') as publish:
        store.selection_totals(None, 'probe', frame['window.revision'], plan, _subscription_metadata={'pageId': 'probe'})
        reply = publish.call_args.args[1]
        assert reply['values'] == [count * 2, count * 3], reply
        for start in [0, count - 50]:
            store.selection_totals(None, 'part', frame['window.revision'], plan, subtotal=['state'], start=start, count=50,
                                   _subscription_metadata={'pageId': 'probe'})
            result = publish.call_args.args[1]
            assert 'subtotals' in result, result
            if count == 250:
                assert result['subtotals'] == ({'249': [{'field': 'state', 'values': [500, 750]}]} if start else {})
            else:
                assert result['subtotals'][str(start)][0]['values'] == [2, 3]
    print('Python', count, reply['values'])


qty = dict(kind='name', value='qty')
plan = json.dumps([qty, dict(kind='binary', operator='*', left=qty, right=dict(kind='number', value='1.5'))])
db = AsqueelDb(Configuration)
store = Store()
store._application = lambda: SimpleNamespace(billing=SimpleNamespace(cached_database=db, cache_threshold=100))
store.start()
try:
    store.selection_column(None, 'qty', 'after')
    check(500)
    store.selection_column(None, '@details.amount', 'after', operations='sum')
    row = store.data['selection_detail.rows'].nodes[0].attr
    assert row[next(k for k in row if k.startswith('agg_'))] == 6, row
    store.selection_viewport(None, order='id:d')
    assert store.data['selection_detail.rows'].nodes[0].attr['id'] == 500
    assert len(store._report.branches) == 2
    store.selection_branch(None, keys=[next(iter(store._report.branches))])
    check(250)
    store.selection_branch(None, plan=Path(__file__).with_name('groups.json').read_text(), tree=False, counter=True,
                           _subscription_metadata={'pageId': 'probe'})
    assert store.data['selection_group_window.total'] == 4
    assert sum(row.attr['m0'] for row in store.data['selection_groups'].nodes) == 125250
finally:
    store.close()
