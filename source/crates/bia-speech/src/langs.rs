//! Language codes: Whisper's table (what can be heard) plus normalisation of what the
//! model passes as `lang` ("ru", "ru-RU", "ru_RU", "Russian").

pub const WHISPER: &[(&str, &str)] = &[
    ("en", "English"),
    ("zh", "Chinese"),
    ("de", "German"),
    ("es", "Spanish"),
    ("ru", "Russian"),
    ("ko", "Korean"),
    ("fr", "French"),
    ("ja", "Japanese"),
    ("pt", "Portuguese"),
    ("tr", "Turkish"),
    ("pl", "Polish"),
    ("ca", "Catalan"),
    ("nl", "Dutch"),
    ("ar", "Arabic"),
    ("sv", "Swedish"),
    ("it", "Italian"),
    ("id", "Indonesian"),
    ("hi", "Hindi"),
    ("fi", "Finnish"),
    ("vi", "Vietnamese"),
    ("he", "Hebrew"),
    ("uk", "Ukrainian"),
    ("el", "Greek"),
    ("ms", "Malay"),
    ("cs", "Czech"),
    ("ro", "Romanian"),
    ("da", "Danish"),
    ("hu", "Hungarian"),
    ("ta", "Tamil"),
    ("no", "Norwegian"),
    ("th", "Thai"),
    ("ur", "Urdu"),
    ("hr", "Croatian"),
    ("bg", "Bulgarian"),
    ("lt", "Lithuanian"),
    ("la", "Latin"),
    ("mi", "Maori"),
    ("ml", "Malayalam"),
    ("cy", "Welsh"),
    ("sk", "Slovak"),
    ("te", "Telugu"),
    ("fa", "Persian"),
    ("lv", "Latvian"),
    ("bn", "Bengali"),
    ("sr", "Serbian"),
    ("az", "Azerbaijani"),
    ("sl", "Slovenian"),
    ("kn", "Kannada"),
    ("et", "Estonian"),
    ("mk", "Macedonian"),
    ("br", "Breton"),
    ("eu", "Basque"),
    ("is", "Icelandic"),
    ("hy", "Armenian"),
    ("ne", "Nepali"),
    ("mn", "Mongolian"),
    ("bs", "Bosnian"),
    ("kk", "Kazakh"),
    ("sq", "Albanian"),
    ("sw", "Swahili"),
    ("gl", "Galician"),
    ("mr", "Marathi"),
    ("pa", "Punjabi"),
    ("si", "Sinhala"),
    ("km", "Khmer"),
    ("sn", "Shona"),
    ("yo", "Yoruba"),
    ("so", "Somali"),
    ("af", "Afrikaans"),
    ("oc", "Occitan"),
    ("ka", "Georgian"),
    ("be", "Belarusian"),
    ("tg", "Tajik"),
    ("sd", "Sindhi"),
    ("gu", "Gujarati"),
    ("am", "Amharic"),
    ("yi", "Yiddish"),
    ("lo", "Lao"),
    ("uz", "Uzbek"),
    ("fo", "Faroese"),
    ("ht", "Haitian Creole"),
    ("ps", "Pashto"),
    ("tk", "Turkmen"),
    ("nn", "Nynorsk"),
    ("mt", "Maltese"),
    ("sa", "Sanskrit"),
    ("lb", "Luxembourgish"),
    ("my", "Myanmar"),
    ("bo", "Tibetan"),
    ("tl", "Tagalog"),
    ("mg", "Malagasy"),
    ("as", "Assamese"),
    ("tt", "Tatar"),
    ("haw", "Hawaiian"),
    ("ln", "Lingala"),
    ("ha", "Hausa"),
    ("ba", "Bashkir"),
    ("jw", "Javanese"),
    ("su", "Sundanese"),
];

const EXTRA: &[(&str, &str)] = &[("ku", "Kurdish")];

pub fn name(code: &str) -> String {
    WHISPER
        .iter()
        .chain(EXTRA)
        .find(|(c, _)| *c == code)
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| code.to_string())
}

pub fn can_hear(code: &str) -> bool {
    WHISPER.iter().any(|(c, _)| *c == code)
}

/// A requested language: base code plus an optional region ("es-MX" → es, Some("MX")).
/// The region is ISO 3166-1 alpha-2 (or UN M.49 "419"); `tag()` is the BCP 47 form (es-MX)
/// used everywhere bia stores or passes a locale, `locale()` the POSIX one (es_MX).
#[derive(Clone, Debug, PartialEq)]
pub struct Lang {
    pub code: String,
    pub region: Option<String>,
}

impl Lang {
    pub fn locale(&self) -> Option<String> {
        self.region.as_ref().map(|r| format!("{}_{r}", self.code))
    }

    /// BCP 47: "es-ES", or "es" without a region.
    pub fn tag(&self) -> String {
        match &self.region {
            Some(r) => format!("{}-{r}", self.code),
            None => self.code.clone(),
        }
    }

    /// For people and the model: "Spanish (Spain)", or "Spanish".
    pub fn display(&self) -> String {
        let n = name(&self.code);
        match &self.region {
            Some(r) => format!("{n} ({})", region_name(r)),
            None => n,
        }
    }
}

/// tzdata-derived tables shared with bia deploy and the cloud (tools/lang-regions.py).
const REGIONS_JSON: &str = include_str!("../../../flash/MCPs/lang/regions.json");

fn regions() -> &'static serde_json::Value {
    static R: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(REGIONS_JSON).unwrap_or_default())
}

/// A region code as BCP 47 writes it ("es" → "ES", "419"), if it is one.
pub fn region_code(r: &str) -> Option<String> {
    let r = r.trim();
    let ok = (r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic()))
        || (r.len() == 3 && r.chars().all(|c| c.is_ascii_digit()));
    ok.then(|| r.to_ascii_uppercase())
}

/// English name of an ISO 3166 region ("ES" → "Spain"); the code when unknown.
pub fn region_name(r: &str) -> String {
    regions()["names"][r]
        .as_str()
        .map_or_else(|| r.to_string(), str::to_string)
}

/// The regions a language is commonly written differently in, the usual default first.
pub fn variants(code: &str) -> Vec<String> {
    regions()["variants"][code]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// The country of an IANA timezone ("Europe/Madrid" → "ES").
pub fn zone_region(zone: &str) -> Option<String> {
    regions()["zones"][zone.trim()].as_str().map(str::to_string)
}

/// The region to assume for `code` when none was given: the machine timezone's country,
/// only when the language is written differently there ("es" in Europe/Madrid → ES; English
/// in Madrid stays plain English).
pub fn region_from_zone(code: &str, zone: &str) -> Option<String> {
    zone_region(zone).filter(|r| variants(code).contains(r))
}

/// The machine's IANA timezone (/etc/localtime's link, else /etc/timezone), if named.
pub fn machine_zone() -> Option<String> {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|l| {
            l.to_str()
                .and_then(|s| s.split_once("zoneinfo/"))
                .map(|(_, n)| n.to_string())
        })
        .or_else(|| {
            std::fs::read_to_string("/etc/timezone")
                .ok()
                .map(|s| s.trim().to_string())
        })
        .filter(|s| !s.is_empty())
}

/// Parse "ru", "RU", "ru-RU", "ru_RU", "es_ES.UTF-8", "es-419" or an English name
/// ("Russian", "Spanish (Spain)"). A part after the region that is not one is dropped.
pub fn parse(input: &str) -> Option<Lang> {
    let s = input.trim();
    // POSIX locale extras: es_ES.UTF-8, ca_ES@valencia
    let s = s.split(['.', '@']).next().unwrap_or(s).trim();
    if s.is_empty() {
        return None;
    }
    let (base, region) = match s.split_once(['-', '_']) {
        Some((b, r)) => (b, r.split(['-', '_']).find_map(region_code)),
        _ => (s, None),
    };
    let lower = base.to_ascii_lowercase();
    let known = |c: &str| WHISPER.iter().chain(EXTRA).any(|(k, _)| *k == c);
    if known(&lower) {
        return Some(Lang {
            code: lower,
            region,
        });
    }
    // "Spanish (Spain)" / "Spanish"
    let (lname, rname) = match s.split_once('(') {
        Some((l, r)) => (l.trim(), Some(r.trim_end_matches(')').trim())),
        None => (s, None),
    };
    let code = WHISPER
        .iter()
        .chain(EXTRA)
        .find(|(_, n)| n.eq_ignore_ascii_case(lname))
        .map(|(c, _)| c.to_string())?;
    let region = rname.and_then(|rn| {
        region_code(rn).or_else(|| {
            regions()["names"].as_object().and_then(|m| {
                m.iter()
                    .find(|(_, v)| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case(rn)))
                    .map(|(k, _)| k.clone())
            })
        })
    });
    Some(Lang { code, region })
}

/// A piece of text to speak in one language.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub lang: String,
    pub text: String,
}

/// Split `text` by inline `<lang=xx>…</lang>` spans; everything else is in `base`.
/// Unknown span codes are an error, so a typo never silently falls back.
pub fn spans(text: &str, base: &str) -> Result<Vec<Span>, String> {
    let mut out: Vec<Span> = Vec::new();
    let mut push = |lang: &str, t: &str| {
        let t = t.trim();
        if t.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.lang == lang => {
                last.text.push(' ');
                last.text.push_str(t);
            }
            _ => out.push(Span {
                lang: lang.to_string(),
                text: t.to_string(),
            }),
        }
    };
    let mut rest = text;
    while let Some(i) = rest.find("<lang=") {
        push(base, &rest[..i]);
        let after = &rest[i + 6..];
        let Some(close) = after.find('>') else {
            return Err("unclosed <lang=…> tag".into());
        };
        let code = after[..close].trim().trim_matches(['"', '\'']);
        let lang = parse(code).ok_or_else(|| format!("unknown language in <lang={code}>"))?;
        let body = &after[close + 1..];
        let end = body.find("</lang>").ok_or("missing </lang>")?;
        push(&lang.code, &body[..end]);
        rest = &body[end + 7..];
    }
    push(base, rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_forms() {
        assert_eq!(parse("ru").unwrap().code, "ru");
        assert_eq!(parse("RU").unwrap().code, "ru");
        let l = parse("es-mx").unwrap();
        assert_eq!((l.code.as_str(), l.locale()), ("es", Some("es_MX".into())));
        assert_eq!(parse("pt_BR").unwrap().locale(), Some("pt_BR".into()));
        assert_eq!(parse("Russian").unwrap().code, "ru");
        assert_eq!(parse("ku").unwrap().code, "ku");
        assert!(parse("xx").is_none());
        assert!(parse("").is_none());
        // BCP 47 tags, POSIX locales and names all give the same locale
        for f in ["es-ES", "es_ES.UTF-8", "ES-es", "Spanish (Spain)", "spanish (ES)"] {
            let l = parse(f).unwrap();
            assert_eq!((l.tag(), l.display()), ("es-ES".into(), "Spanish (Spain)".into()), "{f}");
        }
        assert_eq!(parse("es-419").unwrap().display(), "Spanish (Latin America)");
        assert_eq!(parse("ca_ES@valencia").unwrap().tag(), "ca-ES");
        assert_eq!(parse("en-Latn-GB").unwrap().tag(), "en-GB");
        assert_eq!(parse("pt-xyz").unwrap().tag(), "pt");
        assert_eq!(parse("Spanish").unwrap().tag(), "es");
    }

    #[test]
    fn regions_from_zones() {
        assert_eq!(region_from_zone("es", "Europe/Madrid").as_deref(), Some("ES"));
        assert_eq!(region_from_zone("es", "America/Mexico_City").as_deref(), Some("MX"));
        assert_eq!(region_from_zone("pt", "Europe/Lisbon").as_deref(), Some("PT"));
        assert_eq!(region_from_zone("en", "Europe/Madrid"), None);
        assert_eq!(region_from_zone("ru", "Europe/Moscow"), None);
        assert_eq!(region_from_zone("es", "UTC"), None);
        assert_eq!(region_name("GB"), "United Kingdom");
        assert_eq!(variants("es")[0], "ES");
    }

    #[test]
    fn spans_split_and_merge() {
        let s = spans("Book it at <lang=fr>Le Petit Bistro</lang> tomorrow", "en").unwrap();
        assert_eq!(
            s,
            vec![
                Span {
                    lang: "en".into(),
                    text: "Book it at".into()
                },
                Span {
                    lang: "fr".into(),
                    text: "Le Petit Bistro".into()
                },
                Span {
                    lang: "en".into(),
                    text: "tomorrow".into()
                },
            ]
        );
        let s = spans("<lang=en>hello</lang> world", "en").unwrap();
        assert_eq!(
            s,
            vec![Span {
                lang: "en".into(),
                text: "hello world".into()
            }]
        );
        assert!(spans("<lang=zz>x</lang>", "en").is_err());
        assert!(spans("<lang=fr>x", "en").is_err());
    }
}
