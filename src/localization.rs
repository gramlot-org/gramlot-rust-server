//! Request-local rendering of qualified data endpoint templates.
use crate::source::Translations;
use icu_decimal::{
    input::Decimal,
    provider::{Baked, DecimalDigitsV1, DecimalSymbolsV1},
    DecimalFormatter,
};
use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralRules};
use icu_provider::prelude::*;
use regex::Regex;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

pub(crate) type Forms = HashMap<String, HashMap<String, String>>;

#[derive(Clone, Copy)]
pub(crate) struct Request<'a> {
    pub table: Translations<'a>,
    pub language: &'a str,
    pub forms: &'a Forms,
}

// ICU4X's Always still honors the locale minimum. Keep the locale's actual
// digits, separators and group sizes and request grouping from one leading digit.
struct Grouped;
impl DataProvider<DecimalDigitsV1> for Grouped {
    fn load(&self, req: DataRequest) -> Result<DataResponse<DecimalDigitsV1>, DataError> {
        Baked.load(req)
    }
}
impl DataProvider<DecimalSymbolsV1> for Grouped {
    fn load(&self, req: DataRequest) -> Result<DataResponse<DecimalSymbolsV1>, DataError> {
        let mut data: DataResponse<DecimalSymbolsV1> = Baked.load(req)?;
        data.payload
            .with_mut(|symbols| symbols.grouping_sizes.min_grouping = 1);
        Ok(data)
    }
}

fn locale(code: &str) -> Result<Locale, String> {
    code.parse()
        .map_err(|_| format!("Invalid message language {code}"))
}

fn category(code: &str, count: u64) -> Result<&'static str, String> {
    let rules = PluralRules::try_new_cardinal(locale(code)?.into()).map_err(|e| e.to_string())?;
    Ok(match rules.category_for(count) {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    })
}

impl Request<'_> {
    pub fn render(self, marked: &str, params: &Value) -> Result<String, String> {
        static MARKER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"::\[([a-zA-Z]+(?:-[a-zA-Z0-9]+)*)(?:/[^\[\]\r\n]+)?\]\z").unwrap()
        });
        static PARAM: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\{(#|[a-zA-Z_]\w*)\}").unwrap());
        let marker = MARKER
            .captures(marked)
            .filter(|_| !marked.starts_with(['^', '=']))
            .ok_or("An RPC template requires a qualified literal")?;
        let source = &marker[1];
        let original = &marked[..marker.get(0).unwrap().start()];
        let params = params
            .as_object()
            .ok_or("RPC template values must be a mapping")?;
        let mut template = original;
        let mut number = String::new();
        if original.contains("{#}") {
            let count = params
                .get("count")
                .and_then(Value::as_u64)
                .filter(|n| *n <= 9_007_199_254_740_991)
                .ok_or("Invalid message count")?;
            let mut selected = source;
            if let Some(row) = self.forms.get(marked) {
                for language in [self.language, source] {
                    let column = format!("{}_{}", language, category(language, count)?);
                    if let Some(form) = row.get(&column).filter(|s| !s.trim().is_empty()) {
                        template = form;
                        selected = language;
                        break;
                    }
                    if language == source {
                        break;
                    }
                }
            }
            number = DecimalFormatter::try_new_unstable(
                &Grouped,
                locale(selected)?.into(),
                Default::default(),
            )
            .map_err(|e| e.to_string())?
            .format_to_string(&Decimal::from(count));
        } else if let Some(value) = self.table.1.get(marked).filter(|v| !v.trim().is_empty()) {
            template = value;
        }
        let mut result = String::new();
        let mut end = 0;
        for captures in PARAM.captures_iter(template) {
            let token = captures.get(0).unwrap();
            result.push_str(&template[end..token.start()]);
            let key = &captures[1];
            match (key, params.get(key)) {
                ("#", _) => result.push_str(&number),
                (_, Some(Value::String(text))) => result.push_str(text),
                (_, Some(Value::Number(n))) => result.push_str(&n.to_string()),
                (_, None) => result.push_str(token.as_str()),
                _ => return Err("Expected a text or numeric template argument".into()),
            }
            end = token.end();
        }
        result.push_str(&template[end..]);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bag::{Bag, BagNode, DataValue};
    use genro_bag::Value as Native;
    use serde_json::json;

    #[test]
    fn counts_match_the_host_languages() {
        let labels = HashMap::new();
        let forms = Forms::new();
        let (numbers, expected): (Vec<u64>, HashMap<String, Vec<String>>) =
            serde_json::from_str(include_str!("localization-counts.json")).unwrap();
        assert_eq!(expected.len() * numbers.len(), 153);
        for (language, outputs) in &expected {
            assert_eq!(outputs.len(), numbers.len());
            let request = Request {
                language,
                table: ("en", &labels),
                forms: &forms,
            };
            for (count, output) in numbers.iter().zip(outputs) {
                let key = format!("{{#}}::[{language}]");
                assert_eq!(
                    request.render(&key, &json!({"count":count})).unwrap(),
                    *output,
                    "{language} {count}"
                );
            }
        }
    }

    #[test]
    fn fallback_and_bag_arguments_are_literal() {
        let key = "{name} saved {#} file::[en/save]";
        let forms = HashMap::from([(
            key.to_owned(),
            HashMap::from([
                ("pl_few".into(), "".into()),
                ("pl_other".into(), "wrong".into()),
                ("pl_many".into(), "{#} plików: {name}".into()),
                ("en_other".into(), "{name} saved {#} files".into()),
            ]),
        )]);
        let labels = HashMap::from([
            ("Save::[en]".into(), "Zapisz".into()),
            ("Hello {name}::[en]".into(), "Witaj {name}".into()),
        ]);
        let req = Request {
            language: "pl",
            table: ("en", &labels),
            forms: &forms,
        };
        assert_eq!(
            req.render(key, &json!({"name":"A","count":2})).unwrap(),
            "A saved 2 files"
        );
        assert_eq!(
            req.render("Hello {name}::[en]", &json!({"name":"A"}))
                .unwrap(),
            "Witaj A"
        );
        assert!(req.render("unmarked", &json!({})).is_err());
        assert!(req.render(key, &json!({"count":"5"})).is_err());
        let result = DataValue::from(Bag::from([
            BagNode::new(
                "notice",
                DataValue::localizer(key, json!({"count":5,"name":"{#} Save::[en]"})),
            ),
            BagNode::new("label", json!("Save::[en]")),
        ]));
        let Native::Bag(bag) = result.project(Some(req)).unwrap() else {
            panic!("expected Bag")
        };
        assert_eq!(
            bag.get_node("notice").unwrap().value,
            Native::from("5 plików: {#} Save::[en]")
        );
        assert_eq!(bag.get_node("label").unwrap().value, Native::from("Zapisz"));
    }
}
