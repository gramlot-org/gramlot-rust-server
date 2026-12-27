"""Export the schema data that the Rust Source builder reads, from the Python GramlotBuilder.

The Python builder is the reference. Run this script with a Python environment that
has the Gramlot core installed, then commit the output file:

    python tree/source_grammar.py tree/tree.json src/source_grammar.json

The page schema is the one of a GramlotServer with the standard and the declared
collections, the same collections that tree/grammar.mjs reads for the tag names.
"""

import json
import sys

from gramlot.collection import declared_collections
from gramlot.page.builder import GramlotBuilder, _intl_parameters
from gramlot.server.gramlot_server import GramlotServer


def element(info):
    """The schema data of one element that the Rust set_child and the frame composites read."""
    meta = info.get("_meta") or None
    compiled = info.get("sub_tags_compiled")
    singletons = sorted(tag for tag, bounds in compiled.items() if bounds[1] == 1) if isinstance(compiled, dict) else []
    data = {"_meta": meta, "ns": info.get("ns") or None, "node_label": info.get("node_label") or None,
            "collection_key": info.get("collection_key") or None, "singletons": singletons,
            "declared_names": sorted(info.get("declared_names") or ())}
    if meta is not None and "data_element" in meta:
        data["fields"] = list(info.get("call_args_validations") or {})
    if qualified := _intl_parameters(info):
        data["intl_parameters"] = sorted(qualified)
    return data


def schema(builder):
    """The schema data of every element of ``builder``, by schema tag."""
    return {tag: element(builder._get_schema_info(tag)) for tag in sorted(set(builder._schema_tag_names.values()))}


def main(tree_path, output_path):
    server = GramlotServer(collections=declared_collections())
    builder = server._page_builder(GramlotBuilder, server.collections)
    vocabulary = json.load(open(tree_path, encoding="utf-8"))
    # The schema tag of each Rust method name that is not the name itself (html_div -> div).
    tags, forbidden = {}, {}
    for name in vocabulary["tags"]:
        try:
            found = builder.schema_tag(name)
            tag = None if found is None else builder._authored_tag(found)
        except ValueError as error:
            forbidden[name] = str(error)
            continue
        if tag is not None and tag != name:
            tags[name] = tag
    dialects = {"gramlot": schema(builder)}
    for name in sorted({(info.get("_meta") or {}).get("subbuilder") for info in
                        map(builder._get_schema_info, dialects["gramlot"])} - {None}):
        dialects[name] = schema(builder.get_subbuilder(name))
    with open(output_path, "w", encoding="utf-8") as output:
        json.dump({"tags": tags, "forbidden": forbidden, "dialects": dialects}, output, ensure_ascii=False,
                  separators=(",", ":"), sort_keys=False)
        output.write("\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
