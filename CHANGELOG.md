# Changelog

All notable changes to gramlot-rust-server are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/). The MAJOR and MINOR numbers are those
of the Gramlot core.

## [Unreleased]

### Breaking changes

- `SourceReference::dom` and `SourceReference::dom_attr` are removed. A
  reference has only the kind `node`, as in Gramlot core 0.6.0
  (gramlot-org/gramlot#229). Pass `node_attr()` to the controller and get the
  DOM element in the page with `gramlot.dom.getDomNode(node)`.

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
