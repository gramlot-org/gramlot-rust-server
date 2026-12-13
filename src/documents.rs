//! Gramlot documents: the JSONL RPC answer (GC-230 §020).
//!
//! Translation of the Gramlot core `src/gramlot/documents.py`, commit d6926de2: the writing side
//! of the RPC answer. The Rust server reads no answer and writes no `.grmlt` file.
//!
//! A Gramlot document is JSON Lines. Line 1 is the document header; the `.tytxl` Bag blocks of
//! genro-bag follow (`Bag::to_tytxl`).
//!
//! RPC answer
//!     Line 1 is `{"__envelope":{...}}`: the fields of the response envelope, TYTX-typed, and
//!     `__blocks`, the number of Bag blocks that follow. An error answer has `__blocks` 0.
use genro_bag::genro_tytx::{to_tytx_iter, Registry};
use genro_bag::tytxl_wire::encode_tytxl_line;
use genro_bag::{Attrs, Bag, Value};

pub const ENVELOPE_KEY: &str = "__envelope";
pub const BLOCKS_KEY: &str = "__blocks";

/// Return one record as a canonical line, TYTX-typed, LF included.
pub fn encode_line(registry: &Registry, record: &Value) -> Result<String, String> {
    let [typed] = to_tytx_iter(registry, [record.tytx_value(registry)?])
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "one record gives one TYTX value".to_owned())?;
    encode_tytxl_line(&typed.map_err(|e| e.to_string())?)
}

/// Whether the answer value `value` is sent as a Bag block: a Bag of TYTX suffix "X". Any other
/// value, a mapping or a list that holds Bags included, is the `value` of the envelope.
pub fn is_block_value(value: &Value) -> bool {
    matches!(value, Value::Bag(bag) if bag.wire_class().suffix() == "X")
}

/// Return the RPC answer text: the envelope line with `__blocks`, then one block for each Bag of
/// `blocks`. The whole text is built before it is returned (GC-230 §020).
///
/// Python also takes sign_key: Rust has no signing.
pub fn write_answer(
    registry: &Registry,
    envelope: Attrs,
    blocks: &[Bag],
) -> Result<String, String> {
    let mut fields = envelope;
    fields.insert(BLOCKS_KEY.into(), Value::from(blocks.len() as i64));
    let header = Value::Object(Attrs::from([(
        ENVELOPE_KEY.to_owned(),
        Value::Object(fields),
    )]));
    let mut lines = vec![encode_line(registry, &header)?];
    for block in blocks {
        lines.extend(block.to_tytxl(registry, None)?);
    }
    Ok(lines.concat())
}
