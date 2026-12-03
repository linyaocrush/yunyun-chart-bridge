use anyhow::{Context, Result};
use std::{collections::BTreeMap, fmt, fs, path::Path};

struct Catalog {
    name: String,
    strings: BTreeMap<String, String>,
}

impl Catalog {
    fn parse(source: &str) -> Result<Self> {
        let mut strings: BTreeMap<String, String> = serde_json::from_str(source)?;
        let name = strings
            .remove("language.name")
            .filter(|name| !name.trim().is_empty())
            .context("Missing language.name")?;
        Ok(Self { name, strings })
    }
}

pub struct I18n {
    catalogs: BTreeMap<String, Catalog>,
    current: String,
}

const FALLBACK: &str = "en";
const EMBEDDED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/locales.rs"));

impl I18n {
    pub fn load(directory: Option<&Path>) -> Self {
        Self::load_for_language(directory, system_language().as_deref())
    }

    fn load_for_language(directory: Option<&Path>, language: Option<&str>) -> Self {
        let mut catalogs: BTreeMap<String, Catalog> = EMBEDDED
            .iter()
            .map(|&(id, source)| {
                (
                    id.to_owned(),
                    Catalog::parse(source).expect("embedded locale was validated at build time"),
                )
            })
            .collect();
        if let Some(directory) = directory {
            Self::load_overrides(directory, &mut catalogs);
        }
        let current = language
            .and_then(|language| match_language(&catalogs, language))
            .unwrap_or(FALLBACK)
            .to_owned();
        Self { catalogs, current }
    }

    fn load_overrides(directory: &Path, catalogs: &mut BTreeMap<String, Catalog>) {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                eprintln!("Cannot open {}: {error}", directory.display());
                return;
            }
        };
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        for path in paths {
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let catalog = fs::read_to_string(&path)
                .map_err(anyhow::Error::from)
                .and_then(|source| Catalog::parse(&source));
            match catalog {
                Ok(override_catalog) => {
                    if let Some(existing) = catalogs
                        .keys()
                        .find(|key| key.eq_ignore_ascii_case(id))
                        .cloned()
                    {
                        let catalog = catalogs.get_mut(&existing).unwrap();
                        catalog.name = override_catalog.name;
                        catalog.strings.extend(override_catalog.strings);
                    } else {
                        catalogs.insert(id.to_owned(), override_catalog);
                    }
                }
                Err(error) => eprintln!("Cannot load {}: {error:#}", path.display()),
            }
        }
    }

    pub fn languages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.catalogs
            .iter()
            .map(|(id, catalog)| (id.as_str(), catalog.name.as_str()))
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    pub fn select(&mut self, id: String) {
        if self.catalogs.contains_key(&id) {
            self.current = id;
        }
    }

    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.find(key).unwrap_or(key)
    }

    fn find(&self, key: &str) -> Option<&str> {
        self.catalogs[&self.current]
            .strings
            .get(key)
            .or_else(|| self.catalogs[FALLBACK].strings.get(key))
            .map(String::as_str)
    }

    pub fn format(&self, key: &str, args: &[(&str, &dyn fmt::Display)]) -> String {
        interpolate(self.text(key), |name| {
            args.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    pub fn count(&self, key: &str, count: usize) -> String {
        let variant = format!("{key}.{}", if count == 1 { "one" } else { "other" });
        let template = [&self.catalogs[&self.current], &self.catalogs[FALLBACK]]
            .iter()
            .find_map(|catalog| {
                catalog
                    .strings
                    .get(&variant)
                    .or_else(|| catalog.strings.get(key))
            })
            .map_or(key, String::as_str);
        interpolate(template, |name| {
            (name == "count").then(|| count.to_string())
        })
    }

    pub fn error(&self, error: &anyhow::Error) -> String {
        error
            .chain()
            .map(|cause| {
                if let Some(message) = cause.downcast_ref::<Message>() {
                    return interpolate(self.text(message.key), |name| {
                        message.args.get(name).cloned()
                    });
                }
                cause.to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn match_language<'a>(catalogs: &'a BTreeMap<String, Catalog>, language: &str) -> Option<&'a str> {
    let language = language.split(['.', '@']).next()?.replace('_', "-");
    let lookup = |tag: &str| {
        catalogs
            .keys()
            .find(|id| id.eq_ignore_ascii_case(tag))
            .map(String::as_str)
    };
    let mut tag = language.as_str();
    loop {
        if let Some(id) = lookup(tag) {
            return Some(id);
        }
        // Simplified Chinese has a shared catalog for several regional variants.
        if matches!(
            tag.to_ascii_lowercase().as_str(),
            "zh-hans" | "zh-sg" | "zh-my"
        ) {
            return lookup("zh-CN").or_else(|| lookup("zh"));
        }
        tag = tag.rsplit_once('-')?.0;
    }
}

#[cfg(windows)]
fn system_language() -> Option<String> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

    let mut count = 0;
    let mut length = 0;
    // The first call asks Windows for the UTF-16 buffer length.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut length,
        )
    };
    if ok == 0 || length == 0 {
        return None;
    }
    let mut buffer = vec![0; length as usize];
    // `buffer` has the number of UTF-16 code units requested by Windows.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            buffer.as_mut_ptr(),
            &mut length,
        )
    };
    if ok == 0 || count == 0 {
        return None;
    }
    let first_language = buffer.split(|&unit| unit == 0).next()?;
    String::from_utf16(first_language).ok()
}

#[cfg(not(windows))]
fn system_language() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
}

fn interpolate(mut template: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut result = String::new();
    while let Some((prefix, rest)) = template.split_once('{') {
        result.push_str(prefix);
        let Some((name, remaining)) = rest.split_once('}') else {
            result.push('{');
            result.push_str(rest);
            return result;
        };
        if let Some(value) = lookup(name) {
            result.push_str(&value);
        } else {
            result.push('{');
            result.push_str(name);
            result.push('}');
        }
        template = remaining;
    }
    result.push_str(template);
    result
}

#[derive(Debug)]
pub struct Message {
    key: &'static str,
    args: BTreeMap<&'static str, String>,
    source: Option<anyhow::Error>,
}

impl Message {
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: BTreeMap::new(),
            source: None,
        }
    }

    pub fn arg(mut self, name: &'static str, value: impl fmt::Display) -> Self {
        self.args.insert(name, value.to_string());
        self
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key)
    }
}

impl std::error::Error for Message {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|error| error.as_ref() as _)
    }
}

pub trait MessageContext<T> {
    fn with_message(self, message: impl FnOnce() -> Message) -> Result<T>;

    fn message(self, key: &'static str) -> Result<T>
    where
        Self: Sized,
    {
        self.with_message(|| Message::new(key))
    }
}

impl<T, E: Into<anyhow::Error>> MessageContext<T> for Result<T, E> {
    fn with_message(self, message: impl FnOnce() -> Message) -> Result<T> {
        self.map_err(|source| {
            anyhow::Error::new(Message {
                source: Some(source.into()),
                ..message()
            })
        })
    }
}

impl<T> MessageContext<T> for Option<T> {
    fn with_message(self, message: impl FnOnce() -> Message) -> Result<T> {
        self.ok_or_else(|| anyhow::Error::new(message()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_embedded_catalogs_and_renders_existing_errors() {
        let mut i18n = I18n::load_for_language(None, Some("zh-CN"));
        let english = &i18n.catalogs["en"].strings;
        let chinese = &i18n.catalogs["zh-CN"].strings;
        assert!(english.keys().eq(chinese.keys()));
        for (key, template) in english {
            let placeholders = |template: &str| {
                let mut names = Vec::new();
                for part in template.split('{').skip(1) {
                    if let Some((name, _)) = part.split_once('}') {
                        names.push(name.to_owned());
                    }
                }
                names.sort();
                names
            };
            assert_eq!(placeholders(template), placeholders(&chinese[key]), "{key}");
        }

        let sample = "example {slot}.osz";
        let error = Err::<(), _>(Message::new("error.no_charts"))
            .with_message(|| Message::new("error.open_chart").arg("path", sample))
            .unwrap_err();
        let chinese_error = i18n.error(&error);
        assert!(chinese_error.contains(sample));
        i18n.select("en".into());
        assert_eq!(i18n.count("note_count", 1), "1 note");
        assert_eq!(i18n.count("note_count", 2), "2 notes");
        assert_eq!(
            i18n.error(&error),
            format!("Could not open {sample}\nNo osu!mania 4K charts were found.")
        );
        assert_ne!(chinese_error, i18n.error(&error));
    }

    #[test]
    fn external_catalogs_extend_embedded_translations() -> Result<()> {
        let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        fs::write(
            directory.path().join("en.json"),
            r#"{"language.name":"English","charts":"Beatmaps"}"#,
        )?;
        fs::write(
            directory.path().join("sample.json"),
            r#"{"language.name":"Sample"}"#,
        )?;
        fs::write(directory.path().join("zh-CN.json"), "invalid JSON")?;
        let mut i18n = I18n::load_for_language(Some(directory.path()), Some("sample"));
        assert_eq!(i18n.current(), "sample");
        assert_eq!(i18n.text("charts"), "Beatmaps");
        assert_eq!(i18n.count("note_count", 2), "2 notes");
        i18n.select("zh-CN".into());
        assert_eq!(i18n.text("charts"), "谱面");
        Ok(())
    }

    #[test]
    fn starts_in_the_system_language_or_english() {
        for (system, expected) in [
            (Some("zh-CN"), "zh-CN"),
            (Some("zh-Hans-SG"), "zh-CN"),
            (Some("zh-TW"), "en"),
            (Some("en_GB.UTF-8"), "en"),
            (Some("ja-JP"), "en"),
            (None, "en"),
        ] {
            assert_eq!(
                I18n::load_for_language(None, system).current(),
                expected,
                "{system:?}"
            );
        }
    }
}
