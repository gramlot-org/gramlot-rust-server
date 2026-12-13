# Gramlot Rust server

A local HTTP adapter for pages authored in Rust. The gallery displays the common catalog lessons with a native Rust implementation. Navigation, search, settings, Inspector, lesson tabs and explanations use the shared gallery implementation. Each preview opens a Rust page and receives its Source as a `.tytxl` block in the JSONL answer of `main`. The Code tab shows the complete `.rs` file that implements the selected lesson, with Rust syntax highlighting.

Each page can register its own named Source functions and data endpoints. The reusable Rust Bag preserves node order, attributes and nested Bags in TYTX responses. Every RPC answer is one JSON Lines document (`application/jsonl`): an envelope line, then one `.tytxl` block for each Bag. In a recipe, pass a native Bag or a JSON object or array directly to `kw!`. The adapter encodes it once for the JS TYTX reader.

Enable the `tree` feature and import `Pane`. A component method appends a child and returns a handle for adding its descendants. The method names come from the Gramlot, HTML and SVG vocabularies. The `gramlot-tree` crate carries them in `tree/tree.json`, from the Gramlot core release with the same MAJOR.MINOR, so the build needs no Node.js. Set `GRAMLOT_JS` to read the vocabularies from a Gramlot core checkout instead.

```rust
use gramlot_rust_server::{kw, recipe::{El, Pane}};

pub fn main() -> Vec<El> {
    let mut page = Vec::new();
    let mut form = page.formlet(kw! { datapath: "editor" });
    form.textBoxArea(kw! { id: "notes", rows: 3, live: "^.editing", value: "^.notes" });
    page
}
```

The shared `genro-toolbox` macro preserves keyword order and rejects duplicate names. Rust checks component method names. The Rust builder translates the Python `GramlotBuilder`: labels, singletons, menu slots, `_meta`, `ns`, frame accessors, `htmlEditor`, `markdownEditor` and `auth`. It sends the Source as a `.tytxl` block with native attribute values. It reads the element schema from `src/source_grammar.json`. It does not translate the validation of the Python builder. It does not statically check individual attribute names or their types against each component signature. To exercise integer rows and the live binding in Chromium, set the paths below and run `node tests/textarea_attrs.mjs`.

`child.set_attrs(kw! { id: "updated" })` replaces only the named attributes and preserves
existing descendants. A `frameGrid` accessor supports the same operation:
`frame.grid().set_attrs(kw! { columnFilters: true })`. The builder applies accessor
attributes to the composed node before it appends its children. Pass a native
`genro_bag::Bag` using `AttrValue::try_from(bag)?` when it contains typed dates,
decimals or nested Bags; their TYTX types survive the recipe boundary.

## Run the gallery

Use a Rust toolchain with Cargo, Node.js 22.12 or newer, a Gramlot JS build that reads `.tytxl` answers and a gramlot-examples checkout containing the Rust lessons. Build the gallery browser assets in the examples checkout (`npm install`, then `npm run build`). Install the build dependencies in this repository (`npm install --package-lock=false`). The directory exporter uses hosted runtime mode. Both the index and native lessons import the browser bundle and load themes from the same installed Gramlot core. It renders the `.tytxl` Source of the native Rust lessons. The launcher resolves that installation from the build dependencies and rejects a different GRAMLOT_JS checkout.

```sh
export GRAMLOT_EXAMPLES=/path/to/gramlot-examples
./run-gallery
```

Open [Base](http://127.0.0.1:8049/gallery/), [Chart](http://127.0.0.1:8049/chart_gallery/) or [Advanced](http://127.0.0.1:8049/advanced_gallery/). The side rail switches catalogues and keeps open lessons in place. Chart uses the same catalogue and initial data as Python and JavaScript. Code lists the available languages in Python, JavaScript, Rust order and opens Rust on this host. Set PORT to choose another loopback port. The default examples checkout is the adjacent gramlot-examples directory.

The launcher exports the shared gallery shell and its directory introductions with the serverless directory builder. At runtime Rust serves those files, while the shell uses its browser Worker for catalog navigation and explanations. Rust executes each native lesson function, including its named remote sources and data endpoints. Their original stylesheets, initial Data and frame Inspector use the same resources as the other galleries. Re-run the launcher after editing an example.

## Remote Source

The original remote-record example is available at [/gallery/pages/04-rpc/02-remote_data/01-remote](http://127.0.0.1:8049/gallery/pages/04-rpc/02-remote_data/01-remote). Rust answers source/main with the Source block only (`__blocks` 1), and source/details with the requested record. The adapter isolates open pages by browser, expires unused sessions and releases them on close. The adapter also dispatches page-scoped data endpoints and the standard upload controls. Each upload requires a transfer-scoped grant for that page and owner. The HTTP receiver checks the target limit and declared size. Blocks are written to a temporary file on the server. Existing application upload targets receive the completed content within their declared limit. Closing the page releases its grants, records and attachments.

## PageStore

The **PageStore and WebSocket** gallery family contains four Rust lessons. Start with [Bidirectional Bag binding](http://127.0.0.1:8049/gallery/pages/90-page_store/01_bidirectional). Edit either quantity and leave the field to update both copies and the server total.

Each open page gets its own server Bag. A Rust lesson declares a `PAGE_STORE` factory, initializes its Bag and registers controllers for data paths or subscriptions for named topics. The host mounts these factories with `router_with_stores`. The bootstrap passes `websocketUrl` to the standard browser runtime. Snapshots, changes, publications and the JSONL answer to `main` travel through that connection. Connected frames and windows share their primary page’s socket. Publications to a different page require the same owner. The customer lesson returns its result to the originating browser page.

The adapter uses the `genro-bag` crate from crates.io. Use a Gramlot JS checkout that reads `.tytxl` answers and the per-page `openPage` option `websocketUrl`. `main` sends no Data block; ordinary HTTP pages keep application state in `PageState`.

## Verify

With the gallery running and Playwright installed in the examples checkout, run:

```sh
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_gallery.mjs" http://127.0.0.1:8049/
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_remote.mjs" http://127.0.0.1:8049/
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_upload.mjs" http://127.0.0.1:8049/
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_page_store.mjs" http://127.0.0.1:8049/
```

To verify the shared Chart index, run `node "$GRAMLOT_EXAMPLES/scripts/verify_chart_gallery_parity.mjs" PYTHON_ORIGIN NODE_ORIGIN RUST_ORIGIN` with all three local servers running. It opens every lesson through the index, renders its chart, checks the language tabs and tests switching catalogues.

The first check opens each native lesson and compares their code tabs with the originals. The second exercises remote updates, invalid records, session isolation and close. The third checks ownership, cancellation, size and page-owned upload grants. The fourth opens all four PageStore lessons and checks their Rust code and interactive behavior. Set CHROME to an existing Chromium executable if needed.

## Database lessons in the Rust gallery

In Advanced, open **State and customer**. The Rust page registers a page-local `dbSelect` endpoint for states and customers. Each request opens a read-only PostgreSQL transaction. Asqueel compiles the relation projection, bound search, ordering and limit. The gallery crate expects the local Asqueel checkout at `../../asqueel/asqueel-rs` relative to this server repository. The page uses the Base copy on the local PostgreSQL socket by default. Set `ASQUEEL_PG_DSN` when the database uses another connection.

The regression test starts a private PostgreSQL cluster, seeds synthetic customers, runs the compiled gallery, and compares complete HTTP responses with the Python gallery provider. It needs PostgreSQL tools on PATH and a Python environment with Asqueel, psycopg and gramlot-py-server. Pass the built binary and its matching runtime manifest. The optional final command exercises the gallery controls in Chromium through Playwright from the examples checkout.

```sh
python tests/db_select_parity.py "$GALLERY_BIN" "$GALLERY_RUNTIME" node tests/db_select_browser.mjs
```

Set `GRAMLOT_EXAMPLES` to the examples checkout for the browser test and optionally `CHROME` to a Chromium executable.

**Multiple customers** uses the same page-local selector and retrieves all eligible customers for the selected state. **Grid on a database query** follows invoice, customer and product relations and returns a resident Bag. Its row attributes retain invoice dates and decimal amounts. The nine available limits range from 100 to 100,000 rows.

To check both lessons, use the same Python environment and a Gramlot checkout that provides the Python lessons. The fixture run compares the complete endpoint responses and opens the Rust Code and Example tabs in Chromium. To compare every limit on an existing gallery, set the Python PostgreSQL connection to the same Base database as the Rust server.

```sh
python tests/db_lessons.py --binary "$GALLERY_BIN" --runtime "$GALLERY_RUNTIME" --browser tests/db_lessons_browser.mjs
python tests/db_lessons.py --live http://127.0.0.1:8049
```


## Advanced chat lessons

The Advanced gallery includes Echo and interactive replies, AI chat with images, and the VisualEditor assistant. Echo runs without credentials. Each open page has its own PageStore execution queue. The socket writer sends Bag changes while a controller runs, including when several pages share one connection. Chat accepts up to five files per message. Each travels in ordered 256 KiB blocks. The client checks the confirmed offset after losing a response. Only completed references enter the conversation. Image reads require the page owner, including images generated by a provider.

The AI chat reads `ANTHROPIC_API_KEY` and `OPENAI_API_KEY` on the server. The editor assistant uses `ANTHROPIC_API_KEY` and `GRAMLOT_DOCS_ROOT` pointing to the core `docs_llm` directory. Both lessons honor the Python gallery's `GRAMLOT_AI_MODELS` and per-session message limit. The image limit applies to both explicit and assistant-requested images. The editor continues each edit after the browser acknowledges the operation.

The browser test starts a temporary Rust gallery and loopback providers. It covers both image paths, session quota across reset, a documentation read, an acknowledged editor change and a lost upload acknowledgement while sending two images larger than 5 MiB each. The WebSocket test runs against a running Rust gallery and checks concurrent page processing and server-side rejection of an unknown attachment reference.

```sh
GRAMLOT_EXAMPLES="$EXAMPLES" GRAMLOT_DOCS_ROOT="$CORE/docs_llm" node tests/advanced_chat_browser.mjs "$GALLERY_BIN" "$GALLERY_RUNTIME"
python tests/pagestore_stream.py http://127.0.0.1:8049
```

## Release

The MAJOR and MINOR of the version are those of the Gramlot core. Before a release, write `tree/tree.json` again from that core, with its `js` dependencies installed and its runtime built:

```sh
node tree/grammar.mjs /path/to/gramlot/js tree/tree.json
```

Write `src/source_grammar.json` again from the Python builder of the same core. Use a Python environment with that core and its declared collections installed:

```sh
python tree/source_grammar.py tree/tree.json src/source_grammar.json
```

Set the same version in `Cargo.toml`, `tree/Cargo.toml` and `gallery/Cargo.toml`, add its section to `CHANGELOG.md`, and push the tag `vX.Y.Z` on `main`. The `Publish to crates.io` workflow publishes `gramlot-tree`, then `gramlot-rust-server`.
