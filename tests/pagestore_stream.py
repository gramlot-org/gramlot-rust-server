"""Exercise two pages sharing a WebSocket and page-scoped chat attachment references."""
import argparse
import asyncio
import json
import re
from http.cookiejar import CookieJar
from urllib.parse import urlsplit
from urllib.request import HTTPCookieProcessor, build_opener

from genro_bag import Bag
from genro_tytx import from_tytx, to_tytx
from websockets.asyncio.client import connect


async def verify(base):
    cookies = CookieJar()
    http = build_opener(HTTPCookieProcessor(cookies))

    def open_page(path):
        with http.open(base + path) as response:
            config = re.search(r'new PageBootstrap\((.+)\)\.run', response.read().decode())[1]
        page_id = json.loads(config)['config']['pageId']
        assert re.fullmatch(r'Z[0-9A-Za-z]{21}', page_id), page_id
        return page_id

    chat = open_page('/advanced_gallery/pages/92-chat/01-echo')
    order = open_page('/gallery/pages/90-page_store/01_bidirectional')
    cookie = '; '.join(f'{c.name}={c.value}' for c in cookies)
    url = f'ws://{urlsplit(base).netloc}/gramlot/store?pageId={chat}'
    async with connect(url, origin=base, additional_headers={'Cookie': cookie}, max_size=16 << 20) as socket:
        async def send(page, **fields):
            await socket.send(to_tytx(dict(pageId=page, **fields)))

        async def receive():
            return from_tytx(await asyncio.wait_for(socket.recv(), 15))

        async def submit(identifier, files):
            request = Bag(dict(id=identifier, action='send', text='hello', attachments=files))
            await send(chat, op='change', binderId='chat', path='request', evt='upd_value',
                       fired=False, attr={}, value=request)

        await send(chat, op='subscribe', binderId='chat', path='chats.main')
        assert (await receive())['op'] == 'snapshot'
        await send(order, op='attach')
        await send(order, op='subscribe', binderId='order', path='order')
        assert (await receive())['op'] == 'snapshot'
        await submit('progress', Bag())
        assert (await receive())['value'] == 'Processing your 5 character message…'
        await send(order, op='subscribe', binderId='mirror', path='order')
        mirror = False
        feedback = []
        while True:
            event = await receive()
            if event.get('binderId') == 'mirror':
                assert event['op'] == 'snapshot' and event['pageId'] == order
                mirror = True
            elif event.get('path') == 'feedback':
                feedback.append(event['value'])
            elif event.get('path') == 'response':
                assert mirror and event['value'].get_item('accepted') is True
                break
        assert feedback == ['Working on it…', 'Finishing…', '']

        files = Bag()
        files.set_item('f0', Bag(dict(ref='unknown-on-this-page')))
        await submit('unknown-file', files)
        while True:
            event = await receive()
            if event.get('path') == 'response':
                result = event['value']
                assert result.get_item('id') == 'unknown-file' and result.get_item('accepted') is False
                break
    print('Concurrent pages on one WebSocket, incremental feedback and rejection of an unknown chat file passed.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('base')
    asyncio.run(verify(parser.parse_args().base.rstrip('/')))
