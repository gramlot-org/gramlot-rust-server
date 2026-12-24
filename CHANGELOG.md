# Changelog

All notable changes to gramlot-rust-server are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/). The MAJOR and MINOR numbers are those
of the Gramlot core.

## [Unreleased]

## [0.7.1] — 2026-12-24

### Fixed

- Resolve the selected language on each Gallery Source request and translate marked literals and qualified component labels from the shared catalogues.
- Keep identifiers, bindings, data and executable expressions unchanged when the language changes.

## [0.7.0] — 2026-12-24

### Added

- Share virtual selections across grids and compute related aggregates and totals with Asqueel.

- Provide an opt-in XML DocumentStore for linked forms. Page endpoints select
  the allowed folder and write policy. Saves and deletions check revisions.

### Changed

- Align the Rust server, its optional gramlot-tree macro and the internal
  Gallery executable with the Gramlot 0.7 release line.
- Serve native frame and index pages with canonical Gallery routes and
  per-page Source wrappers. Search declared Gallery tags through the Rust
  index tree and display bookmark and information actions on relation trees.
- Allow the Gallery build to use the 0.7 browser runtime.
- Refresh the embedded Pane and Source grammars from the coordinated core.
- Compose native frameForm, linkedForm, fsStore and formStore recipes for
  the shared browser editing session.

## [0.6.0] — 2026-12-13

### Breaking changes

- The crate follows Gramlot core 0.6.0. The crates `gramlot-rust-server` and
  `gramlot-tree` are 0.6.0, and `gramlot-tree` carries the vocabulary of core
  v0.6.0.
- An RPC answer is one JSON Lines document, as in the core servers: one
  envelope line, then the `.tytxl` Bag blocks. The Source is sent as `.tytxl`.
- `DataValue::to_wire` is removed. The server writes the values in the JSONL answer.
- The XML Recipe is removed from the gallery build. The crate requires
  `genro-bag` 0.2 and no longer depends on `quick-xml`.
- `SourceReference::dom` and `SourceReference::dom_attr` are removed. A
  reference has only the kind `node`, as in Gramlot core 0.6.0
  (gramlot-org/gramlot#229). Pass `node_attr()` to the controller and get the
  DOM element in the page with `gramlot.dom.getDomNode(node)`.

### Added

- `page_module_name`: the module name of a page file, with the same algorithm as
  the core Python and JavaScript servers.
- Collection grammars come from `grammar.jsonl`.

### Changed

- The page ID is the uuid of `genro_toolbox::get_uuid`. When the uuid cannot be
  created, the page open answers 500.

### Fixed

- A page with a call in progress does not expire. The page expires `PAGE_TTL`
  after its last call ends. An explicit close still closes it.

### Removed

- The reads of `Page.devices` in the gallery build.

## [0.5.0] — 2026-12-03

First release on crates.io, with the crate `gramlot-tree`.

### Added

- `router` and `router_with_stores`: an axum router that serves Gramlot pages,
  their remote Source and their WebSocket endpoint.
- `Page`, `Source`, `Endpoint` and `PageState` to declare a page in Rust.
- `recipe`: page recipes in Rust with `el`, `El`, `Pane`, `Child` and `FrameGrid`.
- Feature `tree`: one `Pane` method for each tag of the Gramlot, HTML and SVG
  vocabularies. The crate `gramlot-tree` carries the vocabulary of Gramlot core
  0.5, so the build needs no Node.js. With `GRAMLOT_JS`, the build reads the
  vocabulary from a Gramlot core checkout. `GRAMLOT_SITE_GRAMMARS` adds the
  grammars of a site.
- `bag`: Data Bags on the `genro-bag` crate.
- `page_store`: the PageStore of a page on the server.
- `upload` and `attachments`: file uploads and the attachments of a record.
- `tree_store`: the server store of a tree.
- `asqueel_relations`: the relation tree of an asqueel model.
