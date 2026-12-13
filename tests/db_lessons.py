"""Compare the Rust gallery endpoints with the original Python lessons on the same database."""
import argparse
from datetime import date
from decimal import Decimal
from http.cookiejar import CookieJar
import importlib.util
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import time
from unittest.mock import patch
from urllib.request import build_opener, HTTPCookieProcessor, Request

from gramlot.documents import read_answer
from gramlot_py_server.gallery.base.service import create_database
import psycopg
from db_select_parity import private_cluster

CHECKBOX = "81-asqueel/02-checkbox_customers"
GRID = "82-grid-database/02-invoice_rows"

def endpoint(url, lesson):
    http = build_opener(HTTPCookieProcessor(CookieJar()))
    page = http.open(url + "/advanced_gallery/pages/" + lesson).read().decode()
    config = json.loads(re.search(r'new PageBootstrap\((\{.*?\})\)\.run\(', page)[1])["config"]

    def call(name, **params):
        body = dict(id="test", pageId=config["pageId"], contentType="data", name=name, params=params)
        request = Request(url + config["rpcUrl"], data=json.dumps(body).encode(),
                          headers={"Content-Type": "application/json"})
        # The JSONL answer: the envelope line, then one .tytxl block for each Bag.
        return read_answer(http.open(request, timeout=300).read().decode())
    return call

def seed_invoices(dsn):
    # Only called on the database returned by private_cluster.
    with psycopg.connect(dsn) as db:
        db.execute("CREATE TABLE invc.invc_invoice(id text PRIMARY KEY, customer_id text, inv_number text, date date)")
        db.execute("CREATE TABLE invc.invc_product(id text PRIMARY KEY, code text, description text)")
        db.execute("CREATE TABLE invc.invc_invoice_row(id text PRIMARY KEY, invoice_id text, product_id text, quantity int, unit_price numeric(14,2), tot_price numeric(14,2))")
        db.execute("INSERT INTO invc.invc_invoice VALUES ('i','1','INV-1','2024-02-29'),('j',null,'INV-2',null)")
        db.execute("INSERT INTO invc.invc_product VALUES ('p','SKU','Item::D')")
        db.execute("""INSERT INTO invc.invc_invoice_row
            SELECT lpad(k::text, 4,'0'), CASE WHEN k%4=0 THEN NULL WHEN k%3=0 THEN 'j' ELSE 'i' END,
                   CASE WHEN k%3=0 THEN NULL ELSE 'p' END, CASE WHEN k%4=0 THEN NULL ELSE k END,
                   CASE WHEN k%3=0 THEN NULL ELSE -10.50 END, CASE WHEN k%4=0 THEN NULL ELSE 100.00 END
            FROM generate_series(1,128) k ORDER BY k DESC""")
        db.execute("""INSERT INTO invc.invc_customer(id,account_name,state)
                       SELECT 'm'||k,'Extra '||k,'IT' FROM generate_series(1,15) k""")

def check(url, fixture):
    database = create_database("asqueel")
    choices = endpoint(url, CHECKBOX)
    def match(**params):
        expected = database.select(**params)
        response = choices("dbSelect", **params)
        assert "error" not in response, response.get("error")
        assert response["value"] == expected, "dbSelect rows or metadata differ"
        return expected["rows"]
    states = match(dbtable="states", _querystring="", limit=None)
    selected_states = ["IT", "FR", None] if fixture else [s["code"] for s in states[:2]] + [None]
    for state in selected_states:
        rows = match(dbtable="customers", _querystring="", limit=None, condition="$state=:state", state=state)
        if fixture and state=="IT": assert len(rows)>10
        if state is None: assert rows == []
    call = endpoint(url,GRID)
    path = Path(os.environ["GRAMLOT_EXAMPLES"]) / "src/gramlot_examples/base/pages" / (GRID+".py")
    spec = importlib.util.spec_from_file_location("python_invoice_rows", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    page = module.Page()
    def invoice_rows(limit):
        with database.database.session() as session, patch.object(page, "db", {"invoices": session}.__getitem__):
            return page.load_rows(limit)
    for limit in module.ROW_LIMITS:
        expected = invoice_rows(str(limit))
        reply, blocks = call("load_rows",limit=str(limit))
        assert "error" not in reply, reply.get("error")
        actual, = blocks
        assert list(actual.keys()) == list(expected.keys()) == ["rows","count","requested"]
        assert actual["count"] == expected["count"] and actual["requested"] == expected["requested"] == limit
        expected_rows = expected["rows"].get_nodes()
        actual_rows = actual["rows"].get_nodes()
        assert len(actual_rows) == len(expected_rows) == actual["count"]
        for i,(rust,python) in enumerate(zip(actual_rows,expected_rows)):
            assert rust.label == python.label == f"r{i}" and rust.value is python.value is None
            assert rust.attr.keys() == python.attr.keys(), (i,list(rust.attr),list(python.attr))
            for k,v in python.attr.items():
                other = rust.attr[k]
                assert type(other) is type(v) and other == v, (i,k,type(v),type(other))
                if isinstance(v,Decimal):
                    assert other.as_tuple() == v.as_tuple(), (i,k,"decimal scale")
        if fixture and limit==100:
            assert actual_rows[0].attr["invoice_date"] == date(2024,2,29)
            assert actual_rows[0].attr["description"] == "Item::D"
            assert "customer_name" not in actual_rows[3].attr
        print(f"HTTP/Python invoice rows: limit {limit}, {actual['count']} ordered and typed rows matched.",flush=True)
        del actual, expected, actual_rows, expected_rows, reply
    for invalid in ("0","101","0100",100,None):
        try: invoice_rows(invalid)
        except ValueError as err: expected_message = str(err)
        else: raise AssertionError("Python accepted an invalid row limit")
        assert call("load_rows",limit=invalid)[0]["error"]["message"] == expected_message
    print("Complete customer options for three conditions and all five rejected limits matched Python.", flush=True)

if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", metavar="URL")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--runtime", type=Path)
    parser.add_argument("--browser", type=Path)
    args=parser.parse_args()
    if args.live:
        check(args.live,False)
    elif args.binary and args.runtime:
        with private_cluster() as dsn:
            seed_invoices(dsn)
            with socket.socket() as sock:
                sock.bind(("127.0.0.1",0)); port=sock.getsockname()[1]
            url=f"http://127.0.0.1:{port}"
            server=subprocess.Popen([args.binary,args.runtime],env=dict(os.environ,PORT=str(port),ASQUEEL_PG_DSN=dsn))
            try:
                for _ in range(100):
                    try:
                        with socket.create_connection(("127.0.0.1",port),timeout=.2): break
                    except OSError:
                        if server.poll() is not None: raise RuntimeError("Rust gallery exited")
                        time.sleep(.05)
                check(url,True)
                if args.browser: subprocess.run(["node",args.browser,url],check=True)
            finally:
                server.terminate()
                server.wait()
    else: parser.error("Pass --live URL or --binary and --runtime")
