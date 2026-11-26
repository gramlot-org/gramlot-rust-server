# Gramlot Rust server

A local HTTP adapter for pages authored in Rust. The gallery displays the first six lessons of the common Gramlot catalog. Navigation, search, settings, Inspector, lesson tabs and explanations use the shared gallery implementation. Each preview opens a Rust page and receives its Source as a Gramlot XML Recipe. Code shows the complete Rust, Python and JavaScript declarations.

## Run the gallery

Use a Rust toolchain with Cargo, Node.js 22.12 or newer, the XML-capable Gramlot JS build and a gramlot-examples checkout containing the Rust lessons. Build the gallery browser assets in the examples checkout (`npm install`, then `npm run build`). Install the build dependencies in this repository (`npm install --package-lock=false`). The serverless directory exporter must support Gramlot’s load-on-use collection libraries. Point all three build packages at the same Gramlot JS installation when developing from local checkouts.

```sh
export GRAMLOT_JS=/path/to/gramlot/js
export GRAMLOT_EXAMPLES=/path/to/gramlot-examples
./run-gallery
```

Open [the local gallery](http://127.0.0.1:8049/). Set PORT to choose another loopback port. The default checkout paths are adjacent gramlot/js and gramlot-examples directories.

The launcher exports the shared gallery shell and its directory introductions with the serverless directory builder. At runtime Rust serves those files, while the shell uses its browser Worker for catalog navigation and explanations. Rust executes the six native lesson functions. Their original stylesheets, initial Data and frame Inspector use the same resources as the other galleries. Re-run the launcher after editing an example.

## Remote Source

The original remote-record example is available at [/pages/04-rpc/02-remote_data/01-remote](http://127.0.0.1:8049/pages/04-rpc/02-remote_data/01-remote). Rust answers source/main with the initial page and Data, and source/details with the requested record. The adapter isolates open pages by browser, expires unused sessions and releases them on close. The implemented RPC profile covers XML Source and the string parameters of this example.

## Verify

With the gallery running and Playwright installed in the examples checkout, run:

```sh
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_gallery.mjs" http://127.0.0.1:8049/
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_remote.mjs" http://127.0.0.1:8049/
```

The first check opens all six lessons and compares their code tabs with the originals. The second exercises remote updates, invalid records, session isolation and close. Set CHROME to an existing Chromium executable if needed.
