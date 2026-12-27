// Source composition shared in behavior with gramlot/page/editor_options.py.
use super::*;

const SWITCHES: [(&str, &str); 9] = [
    ("lineNumbers", "Line numbers"),
    ("lineWrapping", "Wrap lines"),
    ("folding", "Code folding"),
    ("bracketMatching", "Match brackets"),
    ("autoCloseBrackets", "Close brackets and quotes"),
    ("autoIndent", "Automatic indentation"),
    ("autocompletion", "Local completion"),
    ("highlightActiveLine", "Highlight current line"),
    ("highlightSelectionMatches", "Highlight matching selections"),
];

impl GramlotBuilder {
    pub(crate) fn code_mirror_with_options(
        &mut self,
        parent: Option<&SourceNode>,
        mut editor: Attrs,
    ) -> Result<SourceNode> {
        let path = editor
            .shift_remove("datapath")
            .filter(|v| text(v).is_some_and(|s| !s.is_empty()))
            .ok_or("codeMirrorWithOptions requires datapath")?;
        if !editor.contains_key("value") {
            return Err("codeMirrorWithOptions requires value".into());
        }
        let height = editor
            .shift_remove("height")
            .unwrap_or_else(|| "420px".into());
        let pane = self.call(
            parent,
            "borderContainer",
            Value::default(),
            attrs([
                ("datapath", path),
                ("height", height),
                ("class", "gramlot-editor-options".into()),
            ]),
        )?;
        let mut setter = |destination: &str, value: Value| {
            self.call(
                Some(&pane),
                "dataSetter",
                Value::default(),
                attrs([("destination_path", destination.into()), ("value", value)]),
            )
        };
        let theme = match editor.shift_remove("theme") {
            Some(v) if text(&v).is_some_and(|s| s.starts_with('^')) => v,
            other => {
                if let Some(v) = other.filter(|v| !v.is_null()) {
                    setter(".settings.theme", v)?;
                }
                "^.settings.theme".into()
            }
        };
        let language = editor
            .shift_remove("language")
            .unwrap_or_else(|| "text".into());
        let defaults: [(&str, Value); 4] = [
            ("language", language),
            ("indentUnit", 4_i64.into()),
            ("fontSize", 14_i64.into()),
            ("fontFamily", "monospace".into()),
        ];
        for (name, value) in defaults
            .into_iter()
            .chain(SWITCHES.map(|(name, _)| (name, Value::from(true))))
        {
            setter(&format!(".settings.{name}"), value)?;
            editor.insert(name.into(), format!("^.settings.{name}").into());
        }
        setter(".optionsOpen", false.into())?;
        let top = self.call(
            Some(&pane),
            "contentPane",
            Value::default(),
            attrs([
                ("region", "top".into()),
                ("height", "34px".into()),
                ("display", "flex".into()),
                ("justify_content", "end".into()),
                ("role", "toolbar".into()),
            ]),
        )?;
        self.call(
            Some(&top),
            "toggleButton",
            Value::default(),
            attrs([
                ("icon", "settings".into()),
                ("title", "Editor options".into()),
                ("aria_label", "Editor options".into()),
                (
                    "class",
                    "button--quiet gramlot-editor-options-button".into(),
                ),
                ("value", "^.optionsOpen".into()),
            ]),
        )?;
        let center = self.call(
            Some(&pane),
            "contentPane",
            Value::default(),
            attrs([("region", "center".into()), ("min_height", 0_i64.into())]),
        )?;
        let dialog = self.call(
            Some(&center),
            "dialog",
            Value::default(),
            attrs([
                ("open", "^.optionsOpen".into()),
                ("title", "Editor options".into()),
                ("width", "410px".into()),
                ("height", "560px".into()),
                ("movable", true.into()),
                ("resizable", true.into()),
            ]),
        )?;
        let frame = self.window_frame(&dialog)?;
        let options = self.frame_region(&frame, "center")?;
        self.set_attr(
            &options,
            attrs([
                ("padding", "16px".into()),
                ("overflow", "auto".into()),
                ("class", "gramlot-editor-settings".into()),
            ]),
        );
        self.call(Some(&options),"filteringSelect",Value::default(),attrs([
            ("value",theme.clone()),("lbl","Theme".into()),("variant","search".into()),("placeholder","Follow application".into()),
            ("values","light:Light,dark:Dark,one-dark:One Dark,dracula:Dracula,monokai:Monokai,solarized:Solarized Dark".into())
        ]))?;
        self.call(Some(&options),"filteringSelect",Value::default(),attrs([
            ("value","^.settings.language".into()),("lbl","Language".into()),
            ("values","text:Plain text,python:Python,javascript:JavaScript,typescript:TypeScript,json:JSON,html:HTML,css:CSS,xml:XML,markdown:Markdown,sql:SQL,typst:Typst".into())
        ]))?;
        for (name, label, min, max) in [
            ("indentUnit", "Indent spaces", 1_i64, 16_i64),
            ("fontSize", "Font size", 8, 48),
        ] {
            self.call(
                Some(&options),
                "numberTextBox",
                Value::default(),
                attrs([
                    ("value", format!("^.settings.{name}").into()),
                    ("lbl", label.into()),
                    ("min", min.into()),
                    ("max", max.into()),
                    ("dtype", "L".into()),
                    ("validate_notnull", true.into()),
                ]),
            )?;
        }
        self.call(
            Some(&options),
            "textbox",
            Value::default(),
            attrs([
                ("value", "^.settings.fontFamily".into()),
                ("lbl", "Font family".into()),
            ]),
        )?;
        for (name, label) in SWITCHES {
            self.call(
                Some(&options),
                "checkbox",
                Value::default(),
                attrs([
                    ("value", format!("^.settings.{name}").into()),
                    ("label", label.into()),
                    ("display", "block".into()),
                    ("margin_top", "8px".into()),
                ]),
            )?;
        }
        editor
            .entry("box_height".to_owned())
            .or_insert_with(|| "100%".into());
        editor.insert("height".into(), "100%".into());
        editor.insert("theme".into(), theme);
        self.call(Some(&center), "codeMirror", Value::default(), editor)?;
        Ok(pane)
    }
}
