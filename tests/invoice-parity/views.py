"""A fresh invocation uses the trusted identity of its page."""
import json
import psycopg
from gramlot import Page, endpoint


class Invoice(Page):
    @endpoint
    def views(self, **params):
        with psycopg.connect() as db:
            value = db.execute('select invoice_views(%s,%s,%s)', (self.request_identity, '/invoice', json.dumps(params))).fetchone()[0]
            return value if params['action'] in ('load', 'list') else True


def call(identity, action, **attrs):
    page = Invoice()
    page._request_identity = identity
    return page.views(action=action, grid='invoice', **attrs)


layout = dict(cells=[dict(field='total', name='Net')], sets=[])
assert json.loads(call('alice', 'load', name='Private')) == layout
assert json.loads(call('bob', 'list')) == []
for user, op, params in [('bob', 'delete', {}), ('bob', 'load', {}), ('bob', 'load', dict(user='alice')), (None, 'list', {})]:
    try:
        call(user, op, name='Private', **params)
    except psycopg.Error:
        continue
    raise AssertionError('Cross-user access')
call('bob', 'save', name='Private', layout=json.dumps(dict(cells=[], sets=[])))
call('alice', 'save', name='New', layout=json.dumps(layout))
call('alice', 'default', name='New', enabled=True)
assert [v['name'] for v in json.loads(call('alice', 'list')) if v['default']] == ['New']
assert json.loads(call('alice', 'load', name='Private')) == layout
print('Python cross-session isolation and default replacement passed')
