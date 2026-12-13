# JSONL documents

These files are copies of `js/tests/fixtures/jsonl` of the Gramlot core, commit bb6c5be1, byte for byte.
They are the wire examples of GC-230 §020. Do not edit them by hand: copy them again from the core.

The tests of `src/lib.rs` write the same answers with `answer` and compare the bytes.
The Rust server sends no Data block: of `main.jsonl` the tests compare the Source block only.
