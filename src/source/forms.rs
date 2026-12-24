// Source composition only. The shared browser runtime owns the editing session.
use super::*;

fn required(options: &Attrs, name: &str) -> Result<String> {
    options
        .get(name)
        .and_then(text)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("Form requires {name}"))
}

fn take_text(options: &mut Attrs, name: &str, default: &str) -> Result<String> {
    match options.shift_remove(name) {
        None => Ok(default.to_owned()),
        Some(v) => text(&v)
            .map(str::to_owned)
            .ok_or_else(|| format!("Expected text for {name}")),
    }
}

fn store_options(mut options: Attrs) -> Result<Attrs> {
    const METHODS: [&str; 3] = ["loadMethod", "saveMethod", "deleteMethod"];
    options.retain(|_, v| !v.is_null());
    for name in options.keys() {
        if !matches!(
            name.as_str(),
            "handler"
                | "storeType"
                | "parentStore"
                | "locationpath"
                | "identifier"
                | "newPath"
                | "table"
                | "startKey"
        ) && !METHODS.contains(&name.as_str())
        {
            return Err(format!("formStore: unknown attribute '{name}'"));
        }
    }
    let kind = required(&options, "storeType")?;
    let handler = required(&options, "handler")?;
    match kind.as_str() {
        "Collection" => {
            required(&options, "parentStore")?;
        }
        "Item" => {
            if handler == "memory" {
                required(&options, "locationpath")?;
            }
        }
        _ => return Err("formStore requires Item or Collection".into()),
    }
    match handler.as_str() {
        "rpc" => {
            if kind != "Collection" || options.contains_key("table") {
                return Err("An rpc store requires a Collection without table".into());
            }
            for name in METHODS {
                let method = required(&options, name)?;
                if !method.bytes().enumerate().all(|(i, b)| {
                    b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
                }) {
                    return Err(format!("Invalid rpc method for {name}"));
                }
            }
        }
        "record" => {
            required(&options, "table")?;
        }
        "memory" | "document" => {}
        _ => return Err(format!("Unknown formStore handler {handler}")),
    }
    if handler != "rpc" && METHODS.iter().any(|k| options.contains_key(*k)) {
        return Err("RPC methods require an rpc store".into());
    }
    options
        .entry("identifier".to_owned())
        .or_insert("_pkey".into());
    let mut mount = attrs([
        ("func", "gramlot_form.formStoreMount".into()),
        ("_onBuilt", true.into()),
        ("node_label", "formStore".into()),
        ("insertedMessage", "Record created".into()),
        ("savedMessage", "Changes saved".into()),
        ("deletedMessage", "Record deleted".into()),
    ]);
    mount.extend(options);
    Ok(mount)
}

impl GramlotBuilder {
    pub fn form_store(&mut self, parent: &SourceNode, options: Attrs) -> Result<SourceNode> {
        self.call(
            Some(parent),
            "dataController",
            Value::default(),
            store_options(options)?,
        )
    }

    fn grid_parent(&mut self, grid: &SourceNode) -> Result<Option<SourceNode>> {
        if grid.tag != "grid" {
            return Err("Expected a grid".into());
        }
        let mut path = grid.path.clone();
        path.pop();
        if path.is_empty() {
            return Ok(None);
        }
        let tag = node_at(&mut self.source, &path)
            .node_tag
            .clone()
            .unwrap_or_default();
        Ok(Some(SourceNode {
            path,
            tag,
            dialect: grid.dialect.clone(),
        }))
    }

    pub fn fs_store(&mut self, grid: &SourceNode, mut options: Attrs) -> Result<SourceNode> {
        let parent = self.grid_parent(grid)?;
        let grid_attrs = &node_at(&mut self.source, &grid.path).attrs;
        if grid_attrs.get("rowMode").and_then(text) != Some("attributes") {
            return Err("fsStore requires rowMode attributes".into());
        }
        let path = required(grid_attrs, "storepath")?;
        required(&options, "folders")?;
        let label = take_text(&mut options, "childname", "store")?;
        for key in ["method", "node_label", "result_path", "reload"] {
            if options.contains_key(key) {
                return Err(format!("fsStore owns {key}"));
            }
        }
        options
            .entry("include".to_owned())
            .or_insert("*.xml".into());
        options.extend(attrs([
            ("node_label", label.into()),
            ("method", "getFileSystemSelection".into()),
            ("result_path", path.clone().into()),
            ("reload", "^.reload".into()),
        ]));
        self.call(
            parent.as_ref(),
            "dataSetter",
            Value::default(),
            attrs([
                ("destination_path", path.into()),
                ("value", Value::Object(Attrs::new())),
            ]),
        )?;
        self.call(parent.as_ref(), "dataRpc", Value::default(), options)
    }

    pub fn frame_form(
        &mut self,
        parent: Option<&SourceNode>,
        mut options: Attrs,
    ) -> Result<(SourceNode, SourceNode)> {
        let code = required(&options, "frameCode")?;
        required(&options, "datapath")?;
        options.shift_remove("frameCode");
        let store = take_text(&mut options, "store", "")?;
        if !matches!(store.as_str(), "memory" | "record") {
            return Err("frameForm requires memory or record".into());
        }
        let toolbar = take_text(&mut options, "toolbar", "*,locker,discard,save,semaphore")?;
        let location = take_text(&mut options, "store_locationpath", ".data")?;
        let mut mount = attrs([
            ("handler", store.clone().into()),
            ("storeType", "Item".into()),
        ]);
        if store == "memory" {
            mount.insert("locationpath".into(), location.into());
        }
        for (src, dst) in [("store_startKey", "startKey"), ("table", "table")] {
            if let Some(value) = options.shift_remove(src) {
                mount.insert(dst.into(), value);
            }
        }
        let mount = store_options(mount)?;
        if options
            .insert("nodeId".into(), format!("{code}_form").into())
            .is_some()
        {
            return Err("frameForm owns nodeId".into());
        }
        let frame = self.call(parent, "framePane", Value::default(), options)?;
        self.prepare_form(frame, &toolbar, mount)
    }

    // References are resolved while composing, before the Source reaches the browser.
    fn form_target(&mut self, reference: Value) -> Result<SourceNode> {
        let Value::Object(attrs) = reference else {
            return Err("Expected a Source node reference".into());
        };
        if attrs.get("kind").and_then(text) != Some("node") {
            return Err("Expected a Source node reference".into());
        }
        let id = required(&attrs, "$gramlotRef")?;
        fn find(bag: &Bag, dialect: &str, id: &str, path: &mut Vec<String>) -> Option<SourceNode> {
            for n in bag.nodes() {
                path.push(n.label.clone());
                let d = node_dialect(n, dialect);
                if n.attrs.get("__ref").and_then(text) == Some(id) {
                    return Some(SourceNode {
                        path: path.clone(),
                        tag: n.node_tag.clone()?,
                        dialect: d,
                    });
                }
                if let Value::Bag(children) = &n.value {
                    if let Some(node) = find(children, &d, id, path) {
                        return Some(node);
                    }
                }
                path.pop();
            }
            None
        }
        find(&self.source, GRAMLOT, &id, &mut Vec::new())
            .ok_or_else(|| "Form target must be declared before the grid".into())
    }

    pub fn linked_form(
        &mut self,
        grid: &SourceNode,
        mut options: Attrs,
    ) -> Result<(SourceNode, SourceNode)> {
        let parent = self.grid_parent(grid)?;
        let id = format!("{}_form", required(&options, "frameCode")?);
        options.shift_remove("frameCode");
        let datapath = required(&options, "datapath")?;
        options.shift_remove("datapath");
        let handler = take_text(&mut options, "handlerType", "dialog")?;
        let (tag, pattern) = match handler.as_str() {
            "dialog" => ("dialog", "dialog_*"),
            "palette" => ("floatingPane", "palette_*"),
            _ => return Err("linkedForm requires handlerType dialog or palette".into()),
        };
        let (event, command) = match take_text(&mut options, "loadEvent", "onRowDblClick")?.as_str()
        {
            "onRowDblClick" => ("connect_ondblclick", "gramlot_form.formStoreEditRow"),
            "onSelected" => (
                "selfsubscribe_onSelectedRow",
                "gramlot_form.formStoreSelected",
            ),
            _ => return Err("Invalid linkedForm loadEvent".into()),
        };
        let grid_attrs = &node_at(&mut self.source, &grid.path).attrs;
        if grid_attrs.contains_key(event) {
            return Err(format!("linkedForm requires a grid without {event}"));
        }
        let grid_id = grid_attrs
            .get("nodeId")
            .cloned()
            .unwrap_or_else(|| format!("{id}_grid").into());
        let toolbar = take_text(
            &mut options,
            "toolbar",
            "navigation,*,delete,add,revert,save,semaphore",
        )?;
        let childname = options.shift_remove("childname");
        let mut mount = attrs([
            ("handler", take_text(&mut options, "store", "")?.into()),
            ("storeType", "Collection".into()),
            ("parentStore", grid_id.clone()),
        ]);
        for key in [
            "table",
            "identifier",
            "newPath",
            "loadMethod",
            "saveMethod",
            "deleteMethod",
        ] {
            if let Some(v) = options.shift_remove(key) {
                mount.insert(key.into(), v);
            }
        }
        let mount = store_options(mount)?;
        let panel = options.shift_remove("formRoot");
        let attach = options.shift_remove("attachTo");
        if panel.is_some() && (handler == "palette" || attach.is_some() || !options.is_empty()) {
            return Err("formRoot excludes dialog options".into());
        }
        let mut window_attrs = object_extract(&mut options, pattern);
        if let Some(key) = options.keys().next() {
            return Err(format!("linkedForm: unknown attribute '{key}'"));
        }
        let frame = if let Some(reference) = panel {
            let target = self.form_target(reference)?;
            self.call(
                Some(&target),
                "framePane",
                Value::default(),
                attrs([("datapath", datapath.into())]),
            )?
        } else {
            for key in ["beforeClose", "datapath", "open"] {
                if window_attrs.contains_key(key) {
                    return Err(format!("linkedForm owns {handler}_{key}"));
                }
            }
            let target = match attach {
                Some(r) => Some(self.form_target(r)?),
                None => parent,
            };
            window_attrs.extend(attrs([
                ("datapath", datapath.into()),
                ("open", "^.controller.open".into()),
                ("beforeClose", "gramlot_form.formStoreBeforeClose".into()),
            ]));
            let window = self.call(target.as_ref(), tag, Value::default(), window_attrs)?;
            self.window_frame(&window)?
        };
        self.set_attr(grid, attrs([("nodeId", grid_id), (event, command.into())]));
        let mut attributes = attrs([("nodeId", id.into())]);
        if let Some(v) = childname {
            attributes.insert("childname".into(), v);
        }
        self.set_attr(&frame, attributes);
        self.prepare_form(frame, &toolbar, mount)
    }

    fn prepare_form(
        &mut self,
        frame: SourceNode,
        toolbar: &str,
        mount: Attrs,
    ) -> Result<(SourceNode, SourceNode)> {
        let controller = attrs([
            ("open", false.into()),
            ("disabled", true.into()),
            ("locked", false.into()),
            ("lockIcon", "unlock".into()),
        ]);
        for (path, value) in [
            (".record", Some(Value::Object(Attrs::new()))),
            (".controller", Some(Value::Object(controller))),
            (".pkey", None),
        ] {
            let mut a = attrs([("destination_path", path.into())]);
            if let Some(v) = value {
                a.insert("value".into(), v);
            }
            self.call(Some(&frame), "dataSetter", Value::default(), a)?;
        }
        let center = self.frame_region(&frame, "center")?;
        let body = self.call(
            Some(&center),
            "div",
            Value::default(),
            attrs([("inert", "^.controller.disabled".into())]),
        )?;
        let record = self.call(
            Some(&body),
            "div",
            Value::default(),
            attrs([
                ("form", true.into()),
                ("datapath", ".record".into()),
                ("childname", "record".into()),
            ]),
        )?;
        self.form_toolbar(&frame, toolbar)?;
        self.call(Some(&frame), "dataController", Value::default(), mount)?;
        Ok((frame, record))
    }
}

impl GramlotBuilder {
    fn form_toolbar(&mut self, frame: &SourceNode, toolbar: &str) -> Result<()> {
        let mut entries = toolbar
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .peekable();
        if entries.peek().is_none() {
            return Ok(());
        }
        let top = self.frame_region(frame, "top")?;
        let bar = self.call(
            Some(&top),
            "menu",
            Value::default(),
            attrs([
                ("presentation", "bar".into()),
                ("node_label", "bar".into()),
                ("aria_label", "Form toolbar".into()),
            ]),
        )?;
        for entry in entries {
            if entry == "*" {
                self.call(
                    Some(&bar),
                    "spacer",
                    Value::default(),
                    attrs([("flex", 1.into())]),
                )?;
                continue;
            }
            let group = self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                attrs([("group", true.into()), ("node_label", entry.into())]),
            )?;
            if entry == "semaphore" {
                self.call(
                    Some(&group),
                    "editingStatus",
                    Value::default(),
                    attrs([("childname", "semaphore".into())]),
                )?;
                continue;
            }
            let commands: &[&str] = if entry == "navigation" {
                &["first", "prev", "next", "last"]
            } else {
                std::slice::from_ref(&entry)
            };
            for &command in commands {
                let (icon, title, action, disabled) = match (entry, command) {
                    ("navigation", "first") => {
                        ("first", "First", "Navigation", Some("navigation.first"))
                    }
                    ("navigation", "prev") => (
                        "previous",
                        "Previous",
                        "Navigation",
                        Some("navigation.first"),
                    ),
                    ("navigation", "next") => {
                        ("next", "Next", "Navigation", Some("navigation.last"))
                    }
                    ("navigation", "last") => {
                        ("last", "Last", "Navigation", Some("navigation.last"))
                    }
                    ("locker", _) => (
                        "^.controller.lockIcon",
                        "Toggle edit lock",
                        "Lock",
                        Some("protect_write"),
                    ),
                    ("delete", _) => ("delete", "Delete", "Delete", Some("deleteDisabled")),
                    ("add", _) => ("new", "Add", "Add", Some("locked")),
                    ("revert", _) => ("undo", "Revert", "Revert", None),
                    ("discard", _) => ("undo", "Discard changes", "Discard", None),
                    ("save", _) => ("save", "Save", "Save", Some("disabled")),
                    _ => return Err(format!("Unknown linkedForm toolbar entry {entry}")),
                };
                let label = if entry == "navigation" {
                    command
                } else {
                    "button"
                };
                let mut options = attrs([
                    ("icon", icon.into()),
                    ("title", title.into()),
                    ("aria_label", title.into()),
                    ("class_", "button--quiet".into()),
                    ("node_label", label.into()),
                ]);
                if let Some(key) = disabled {
                    options.insert("disabled".into(), format!("^.controller.{key}").into());
                }
                let button = self.call(Some(&group), "button", Value::default(), options)?;
                let mut controller =
                    attrs([("func", format!("gramlot_form.formStore{action}").into())]);
                if entry == "navigation" {
                    controller.insert("command".into(), command.into());
                }
                if entry == "delete" {
                    controller.insert("_ask".into(), "Delete this record?".into());
                }
                self.call(
                    Some(&button),
                    "dataController",
                    Value::default(),
                    controller,
                )?;
            }
        }
        Ok(())
    }
}
