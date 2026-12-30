"""Small native invoice source for authenticated view persistence."""
import json
from datetime import date
from importlib.resources import files
from genro_bag import Bag
from gramlot import GramlotBuilder

builder = GramlotBuilder(collections=[
    json.loads(files("gramlot").joinpath(f"collections/{key}.json").read_text())
    for key in ("layout", "grid", "inputs")
])
rows = Bag()
for index, amount in enumerate([999, 1000, 5502.36, 10000, 10001]):
    rows.set_item(f"r{index}", None, inv_number=f"INV-{index+1:03}", date=date(2026, 12, index+1), total=amount)
builder.root.dataSetter("model.rows", rows)
frame = builder.root.frameGrid(node_label="invoice", datapath="model", rowMode="attributes",
                               storepath=".rows", footer=True, configuratorPalette=True, height="80vh",
                               viewStore="views")
frame.grid.set_attr(dict(id="invoice"))
struct = frame.grid.struct()
struct.column("inv_number", name="Invoice", dtype="T")
struct.column("date", name="Date", dtype="D")
struct.column("total", name="Total", dtype="N", format="#,###.00", totalize=True)
print(builder.to_tytx())
