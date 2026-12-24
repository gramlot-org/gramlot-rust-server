#[path="../candidate-examples/src/gramlot_examples/pages/05-containers/10-stack_buttons.rs"]
mod stack;
#[path="../candidate-examples/src/gramlot_examples/pages/05-menus/15_named_slots.rs"]
mod slots;
#[test]
fn build_lesson_sources() {
    gramlot_rust_server::recipe::source(stack::main()).unwrap();
    gramlot_rust_server::recipe::source(slots::main()).unwrap();
}
