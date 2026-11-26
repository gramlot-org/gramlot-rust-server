# Gramlot Rust server

A local HTTP adapter for Gramlot pages written in Rust. This development gallery runs the same remote Source lesson as the Python and JavaScript galleries. Rust builds both the initial page and the selected record. The Gramlot JS runtime mounts both XML responses.

## Run the gallery

Use a current Rust toolchain with Cargo, Node.js 22 or later, the Gramlot JS development build that reads XML Recipes, and the development checkout of gramlot-examples that contains the Rust lesson. Set the two checkout paths and start the gallery from this repository.

```sh
export GRAMLOT_JS=/path/to/gramlot/js
export GRAMLOT_EXAMPLES=/path/to/gramlot-examples
./run-gallery
```

The launcher prepares the bootstrap and public asset map from the selected JS build. Cargo compiles the gallery directly from the examples checkout. The running server only needs the compiled binary, prepared runtime.json and the assets listed there. Re-run the launcher after editing a lesson or rebuilding the JS distribution. Its defaults use adjacent gramlot/js and gramlot-examples checkouts. Set PORT to change the loopback port (8049 by default).

Open [the gallery](http://127.0.0.1:8049/) and choose **Load a remote Source fragment**. Lamp shows 3 in stock, Desk shows 0, and Chair shows 12. The Code tab displays the complete .rs, .py and .js files. This first Rust gallery contains one lesson.

## How the lesson runs

1. A GET opens a page with its own ID and the browser's Gramlot owner cookie.
2. The browser posts a source/main envelope to /gramlot/rpc. Rust calls the page's main function, serializes its elements with quick-xml and returns the initial Data companion from gramlot-examples.
3. The select writes catalog.record_id. The remote declaration on the details section sends source/details with that record ID. The page registers the handler in its sources list. Both successful responses carry the request ID, sourceFormat set to xml, and the XML document in value.
4. Closing the page releases its registration. An unknown fragment returns not_found and an invalid record returns application_error. An unknown, closed, expired or unowned page returns page_expired.

The first adapter covers XML Source and the string parameters used by this lesson. Data endpoints and general decoding of typed TYTX parameters are outside this increment. The gallery is a separate Cargo binary. Applications can mount their own pages with the library's router.

## Repeat the browser check

With the gallery running and Playwright available in the examples checkout, run the following command. Set CHROME to a Chromium executable to use an existing browser installation.

```sh
node "$GRAMLOT_EXAMPLES/scripts/verify_rust_gallery.mjs" http://127.0.0.1:8049/
```

The check opens the gallery, compares each Code tab with the original file and follows the requests while switching records. It also exercises an invalid record, a missing Source, a malformed parameter object, page closure and isolation between two browser sessions.
