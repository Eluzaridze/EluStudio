use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

const EN_JSON: &str = include_str!("../i18n/en.json");
const RU_JSON: &str = include_str!("../i18n/ru.json");

struct Catalog {
    en: HashMap<String, String>,
    active: HashMap<String, String>,
}

static CATALOG: OnceLock<RwLock<Catalog>> = OnceLock::new();

fn parse(json: &str) -> HashMap<String, String> {
    serde_json::from_str(json).unwrap_or_default()
}

pub fn detect_system_language() -> &'static str {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(name) {
            if value.is_empty() {
                continue;
            }
            let lower = value.to_lowercase();
            if lower.starts_with("ru") {
                return "ru";
            }
            return "en";
        }
    }
    "en"
}

pub fn init(setting: &str) {
    let en = parse(EN_JSON);
    let ru = parse(RU_JSON);
    let lang = match setting {
        "en" => "en",
        "ru" => "ru",
        _ => detect_system_language(),
    };
    let active = if lang == "ru" { ru } else { en.clone() };
    let _ = CATALOG.set(RwLock::new(Catalog { en, active }));
}

pub fn t(key: &str) -> String {
    let catalog = CATALOG.get_or_init(|| {
        let en = parse(EN_JSON);
        let active = en.clone();
        RwLock::new(Catalog { en, active })
    });
    let guard = catalog.read().unwrap_or_else(|e| e.into_inner());
    guard
        .active
        .get(key)
        .or_else(|| guard.en.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

pub fn tf(key: &str, args: &[(&str, String)]) -> String {
    let mut text = t(key);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_are_complete_and_equal() {
        let en = parse(EN_JSON);
        let ru = parse(RU_JSON);
        assert!(!en.is_empty());
        let mut missing_ru: Vec<&String> = en.keys().filter(|k| !ru.contains_key(*k)).collect();
        let mut missing_en: Vec<&String> = ru.keys().filter(|k| !en.contains_key(*k)).collect();
        missing_ru.sort();
        missing_en.sort();
        assert!(missing_ru.is_empty(), "missing in ru.json: {missing_ru:?}");
        assert!(missing_en.is_empty(), "missing in en.json: {missing_en:?}");
        for (key, value) in &en {
            assert!(!value.trim().is_empty(), "empty en value for {key}");
        }
        for (key, value) in &ru {
            assert!(!value.trim().is_empty(), "empty ru value for {key}");
        }
    }

    #[test]
    fn placeholders_match() {
        let en = parse(EN_JSON);
        let ru = parse(RU_JSON);
        for (key, value) in &en {
            let Some(other) = ru.get(key) else { continue };
            let extract = |s: &str| {
                let mut out: Vec<String> = Vec::new();
                let mut rest = s;
                while let Some(start) = rest.find('{') {
                    rest = &rest[start + 1..];
                    if let Some(end) = rest.find('}') {
                        out.push(rest[..end].to_string());
                        rest = &rest[end + 1..];
                    } else {
                        break;
                    }
                }
                out.sort();
                out
            };
            assert_eq!(
                extract(value),
                extract(other),
                "placeholders differ for {key}"
            );
        }
    }
}
