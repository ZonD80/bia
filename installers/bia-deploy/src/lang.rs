//! The owner's language. The stick carries it in `EFI/bia/self.json`; on first boot bia
//! makes it the default for speech, adds its keyboard, downloads its voice and speaks it
//! from the first reply on.

use serde_json::Value;

/// The owner's language (BCP 47 tag) and bia's name and gender: `{"lang": "es-ES", "name": "Fred",
/// "gender": "male"}`. bia reads it once at its first boot and deletes it.
pub const ESP_SELF_REL: &str = "EFI/bia/self.json";

/// The lang MCP's catalog: every language Whisper hears, with the voices that speak it.
const CATALOG: &str = include_str!("../../../source/flash/MCPs/lang/catalog.json");

#[derive(Debug, Clone, PartialEq)]
pub struct Language {
    /// BCP 47 tag: "es-ES", or "ru" for a language with no country variants.
    pub code: String,
    /// "Spanish (Spain)", "Russian".
    pub name: String,
    /// A voice exists: bia can speak it, not only read and write it.
    pub voice: bool,
}

/// Regions shared with bia and the cloud (tools/lang-regions.py): ISO 3166 names, timezone
/// countries, and the country variants of each language.
const REGIONS: &str = include_str!("../../../source/flash/MCPs/lang/regions.json");

fn regions() -> &'static Value {
    static R: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(REGIONS).unwrap_or_default())
}

/// The country variants of a language ("es" → ES, MX, AR, …), the usual one first.
pub fn variants(code: &str) -> Vec<String> {
    regions()["variants"][code]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn region_code(r: &str) -> Option<String> {
    let ok = (r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic()))
        || (r.len() == 3 && r.chars().all(|c| c.is_ascii_digit()));
    ok.then(|| r.to_ascii_uppercase())
}

fn region_name(r: &str) -> String {
    regions()["names"][r].as_str().unwrap_or(r).to_string()
}

fn base_languages() -> Vec<Language> {
    let cat: Value = serde_json::from_str(CATALOG).unwrap_or_default();
    let mut out: Vec<Language> = cat["languages"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(code, v)| Language {
                    code: code.clone(),
                    name: v["name"].as_str().unwrap_or(code).to_string(),
                    voice: v["voices"].as_array().is_some_and(|a| !a.is_empty()),
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| (a.code != "en", &a.name).cmp(&(b.code != "en", &b.name)));
    out
}

/// All languages to choose from, English first, the rest by name; a language written
/// differently by country comes once per country ("Spanish (Spain)", "Spanish (Mexico)", …).
pub fn languages() -> Vec<Language> {
    let mut out = vec![];
    for l in base_languages() {
        let v = variants(&l.code);
        if v.is_empty() {
            out.push(l);
            continue;
        }
        for r in v {
            out.push(Language {
                code: format!("{}-{r}", l.code),
                name: format!("{} ({})", l.name, region_name(&r)),
                voice: l.voice,
            });
        }
    }
    out
}

/// A language by BCP 47 tag or POSIX locale (`ru`, `es-ES`, `pt_BR.UTF-8`) or English name
/// (`Russian`, `Spanish (Spain)`). The region is kept as given ("es-BO" too); a plain "es"
/// stays without one (bia then takes its timezone's country).
pub fn find(input: &str) -> Option<Language> {
    let s = input.trim();
    if let Some(l) = languages().into_iter().find(|l| l.name.eq_ignore_ascii_case(s)) {
        return Some(l);
    }
    let s = s.split(['.', '@']).next().unwrap_or(s);
    let mut parts = s.split(['-', '_']);
    let base = parts.next().unwrap_or(s).to_ascii_lowercase();
    let region = parts.find_map(region_code);
    let l = base_languages()
        .into_iter()
        .find(|l| l.code == base || l.name.eq_ignore_ascii_case(s))?;
    Some(match region {
        Some(r) => Language {
            code: format!("{}-{r}", l.code),
            name: format!("{} ({})", l.name, region_name(&r)),
            voice: l.voice,
        },
        None => l,
    })
}

/// A language from a system locale (the computer's or phone's): its region is kept only
/// when the language is written differently there (es_ES → es-ES, en_ES → en).
pub fn from_system(locale: &str) -> Option<Language> {
    let l = find(locale)?;
    match l.code.split_once('-') {
        Some((b, r)) if !variants(b).iter().any(|v| v == r) => find(b),
        _ => Some(l),
    }
}

/// The host's language from its locale variables (macOS apps opened from the Finder have
/// none: the system locale then), if bia knows it; else English.
pub fn host_default() -> String {
    let env = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX" && !v.starts_with("C."));
    #[cfg(target_os = "macos")]
    let env = env.or_else(|| {
        std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    });
    env.and_then(|v| from_system(&v))
        .map_or_else(|| "en".to_string(), |l| l.code)
}

/// The name and gender the owner gives bia in the wizard, carried in `EFI/bia/self.json`;
/// bia puts them in the first line of its system prompt (empty: bia asks on its first start).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Persona {
    pub name: String,
    pub gender: String,
}

pub const GENDERS: [&str; 3] = ["male", "female", "neutral"];

impl Persona {
    /// Trimmed and checked (the agent applies the same rules, crate me.rs in bia-agent).
    pub fn new(name: &str, gender: &str) -> anyhow::Result<Persona> {
        let name = name.trim().to_string();
        let gender = gender.trim().to_lowercase();
        if name.chars().count() > 40
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '|' | '·'))
        {
            anyhow::bail!("bia's name: up to 40 characters, no | or ·");
        }
        if !gender.is_empty() && !GENDERS.contains(&gender.as_str()) {
            anyhow::bail!("bia's gender: male, female or neutral");
        }
        Ok(Persona { name, gender })
    }
}

/// `EFI/bia/self.json`: the language (catalog code, if any) and what of name and gender was
/// given; None when there is nothing to say.
pub fn self_json(lang: Option<&str>, p: &Persona) -> Option<Vec<u8>> {
    let mut v = serde_json::json!({});
    if let Some(l) = lang.filter(|l| !l.is_empty()) {
        v["lang"] = l.into();
    }
    if !p.name.is_empty() {
        v["name"] = p.name.clone().into();
    }
    if !p.gender.is_empty() {
        v["gender"] = p.gender.clone().into();
    }
    (v != serde_json::json!({})).then(|| format!("{v}\n").into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_languages() {
        let all = languages();
        assert!(all.len() > 90);
        assert_eq!(all[0].code, "en-US");
        assert!(all.iter().find(|l| l.code == "ru").unwrap().voice);
        let es = all.iter().find(|l| l.code == "es-ES").unwrap();
        assert_eq!(es.name, "Spanish (Spain)");
        assert!(!all.iter().any(|l| l.code == "es"));
        assert_eq!(find("Russian").unwrap().code, "ru");
        assert_eq!(find("pt-BR").unwrap().code, "pt-BR");
        assert_eq!(find("Spanish (Spain)").unwrap().code, "es-ES");
        assert_eq!(find("es_ES.UTF-8").unwrap().name, "Spanish (Spain)");
        assert_eq!(find("es").unwrap().code, "es");
        assert_eq!(find("es-bo").unwrap().code, "es-BO");
        assert_eq!(find("ru_RU.UTF-8").unwrap().code, "ru-RU");
        assert!(find("xx").is_none());
        // a computer's locale keeps only a region the language has a variety for
        assert_eq!(from_system("es_ES.UTF-8").unwrap().code, "es-ES");
        assert_eq!(from_system("en_ES").unwrap().code, "en");
        assert_eq!(from_system("en-GB").unwrap().code, "en-GB");
        assert_eq!(from_system("ru_RU").unwrap().code, "ru");
        let j: Value =
            serde_json::from_slice(&self_json(Some("es-ES"), &Persona::default()).unwrap()).unwrap();
        assert_eq!(j, serde_json::json!({"lang": "es-ES"}));
        assert!(self_json(None, &Persona::default()).is_none());
        let p = Persona::new(" Фред ", "Male").unwrap();
        let j: Value = serde_json::from_slice(&self_json(Some("ru"), &p).unwrap()).unwrap();
        assert_eq!(
            j,
            serde_json::json!({"lang": "ru", "name": "Фред", "gender": "male"})
        );
        let j: Value =
            serde_json::from_slice(&self_json(None, &Persona::new("", "female").unwrap()).unwrap())
                .unwrap();
        assert_eq!(j, serde_json::json!({"gender": "female"}));
        assert!(Persona::new("a|b", "").is_err());
        assert!(Persona::new("Fred", "robot").is_err());
        assert_eq!(Persona::new("", "").unwrap(), Persona::default());
    }
}
