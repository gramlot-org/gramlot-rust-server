"""Run against a built Rust gallery and a private PostgreSQL cluster. See the database selector section in the server README."""
from contextlib import contextmanager
from http.cookiejar import CookieJar
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
from urllib.request import build_opener, HTTPCookieProcessor, Request

import psycopg
from gramlot.documents import read_answer
from gramlot_py_server.gallery.base.service import create_database

ROUTE = "/advanced_gallery/pages/81-asqueel/01-state_customers"
NAMES = ["00 Sola", "Alba", "Alba", "alBA", "Zeta Alba", "100%_vero", "100XXvero", "O'Neil", r"Via\Nord"]


def compare(url):
    http = build_opener(HTTPCookieProcessor(CookieJar()))
    html = http.open(url + ROUTE).read().decode()
    config = json.loads(re.search(r'new PageBootstrap\((\{.*?\})\)\.run\(', html)[1])["config"]
    provider = create_database("asqueel")
    total = 0

    def check(table, ids, **args):
        nonlocal total
        params = dict(dbtable=table, **args)
        expected = provider.select(**params)
        assert [row[expected["identifier"]] for row in expected["rows"]] == ids, params
        request = dict(id=str(total), pageId=config["pageId"], name="dbSelect", contentType="data", params=params)
        # The JSONL answer: the envelope line, and no block for a value that is not a Bag.
        response, blocks = read_answer(http.open(Request(url + config["rpcUrl"], data=json.dumps(request).encode(),
                                                         headers={"Content-Type": "application/json"})).read().decode())
        assert blocks == [], (params, blocks)
        assert response == dict(id=str(total), contentType="data", value=expected), (params, response, expected)
        total += 1
        return expected

    def customers(ids, **args):
        return check("customers", [str(i) for i in ids], columns="suburb", auxColumns="@state.name", **args)

    for key in (0, 1, 999):
        result = customers([] if key == 999 else [key], _id=str(key))
        if result["rows"]:
            assert result["rows"][0]["_state_name"] == ("Italia" if key else None)
    for query, ignore, limit, ids in [
        ("", True, 2, [0, 5]), ("Al", True, 2, [1, 2]), ("al", False, 5, [3]),
        ("AL", True, 9, [1, 2, 3]), ("AL", False, 9, []), ("lba", True, 9, [1, 2, 4, 3]),
        ("lba", False, 9, [1, 2, 4]), ("%", True, 2, [5]), ("_", True, 2, [5]),
        ("100%_", True, 2, [5]), ("'Ne", True, 3, [7]), (r"\N", False, 2, [8]), ("nessuno", True, 2, []),
    ]:
        customers(ids, _querystring=query, ignoreCase=ignore, limit=limit)
    state = dict(condition="$state=:state", state="IT", hiddenColumns="state")
    customers([1, 3], _querystring="AL", **state)
    customers([], _querystring="Zeta", **state)
    customers([4], _querystring="Zeta", weakCondition=True, **state)
    assert "errors" in customers([4], _id="4", **state)
    assert "errors" not in customers([4], _id="4", weakCondition=True, **state)
    customers([], _querystring="", condition="$state=:state", state=None)
    customers([0, 5], _querystring="", condition="$state=:state", state=None, weakCondition=True, limit=2)
    check("states", ["FR","IT"], _querystring="", limit=None)
    check("states", ["IT"], caption_field="code", _querystring="it")
    print(f"{total} HTTP dbSelect responses matched Python, including ordered rows and display metadata.", flush=True)


@contextmanager
def private_cluster():
    with TemporaryDirectory(prefix="gramlot-db-") as tmp:
        pg = str(Path(tmp) / "data")
        subprocess.run(["initdb","-D",pg,"-U","gallery","--auth-local=trust","--auth-host=reject","--no-locale","--encoding=UTF8"], check=True, stdout=subprocess.DEVNULL)
        subprocess.run(["pg_ctl","-D",pg,"-l",tmp+"/log","-o",f"-k {tmp} -c listen_addresses='' -p 54931","-w","start"], check=True, stdout=subprocess.DEVNULL)
        try:
            os.environ.update(PGHOST=tmp, PGUSER="gallery", PGPORT="54931")
            with psycopg.connect("dbname=postgres",autocommit=True) as db:
                db.execute("CREATE DATABASE gramlot_base_asqueel")
            with psycopg.connect("dbname=gramlot_base_asqueel") as db:
                db.execute("CREATE SCHEMA invc")
                db.execute("CREATE TABLE invc.invc_state(code varchar PRIMARY KEY, name varchar)")
                db.execute('CREATE TABLE invc.invc_customer(id text PRIMARY KEY, account_name text COLLATE "C", suburb text, state varchar REFERENCES invc.invc_state(code))')
                db.execute("INSERT INTO invc.invc_state VALUES ('IT','Italia'),('FR','France')")
                with db.cursor() as cursor:
                    cursor.executemany("INSERT INTO invc.invc_customer VALUES (%s,%s,%s,%s)", [
                        (str(i), name, "Roma" if i else None, "IT" if i % 2 else None) for i,name in enumerate(NAMES)])
            yield f"host={tmp} port=54931 user=gallery dbname=gramlot_base_asqueel"
        finally:
            subprocess.run(["pg_ctl","-D",pg,"-m","fast","-w","stop"], check=True, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    binary, runtime, *browser_check = sys.argv[1:]
    with private_cluster() as dsn:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        url = f"http://127.0.0.1:{port}"
        server = subprocess.Popen([binary,runtime],env=dict(os.environ, PORT=str(port), ASQUEEL_PG_DSN=dsn))
        try:
            for _ in range(100):
                try:
                    socket.create_connection(("127.0.0.1",port),timeout=0.2).close()
                    break
                except OSError:
                    if server.poll() is not None: raise RuntimeError("Gallery exited")
                    time.sleep(0.05)
            compare(url)
            if browser_check:
                subprocess.run([*browser_check, url], check=True)
        finally:
            server.terminate()
            server.wait()
