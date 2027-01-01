//! Pages for people in a room of bias (bia-agent, rooms.rs): `/r/<secret>`. The agent says what
//! a page shows (`room_page`, never offered to the model) and hears what the person did
//! (`room_web` events). The link works once: whoever first presses the button on it keeps the
//! page, by a cookie, and nobody else gets in with the same link. Only the button takes it, so
//! the preview a messenger makes of a link does not use it up.
//!
//! An answer is repeated to the agent until the page it gets back no longer asks for it, so a
//! restart loses none. Kept in `files/state/web/rooms.json`.
use crate::bus::Bus;
use bia_mcp::Ctx;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_TEXT: usize = 1500;
/// An answer the agent has not taken goes to it again after this.
const AGAIN: u64 = 20;
/// Pages that are over can be read this long.
const KEEP: u64 = 86_400;
const MAX_PAGES: usize = 200;

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct Page {
    /// the agent's name for whoever has it
    link: String,
    token: String,
    /// the browser that took it ("" = nobody yet)
    cookie: String,
    /// who it is, when signed in to this bia
    by: String,
    page: Value,
    /// what they did last and the agent has not taken yet
    answer: Value,
    told: u64,
    closed: u64,
}

pub struct Pages {
    path: PathBuf,
    bus: Arc<Bus>,
    all: Mutex<Vec<Page>>,
}

#[derive(Debug, PartialEq)]
pub enum No {
    /// unknown or over: never said which
    Closed,
    /// another browser has it
    Used,
    Bad(&'static str),
}

/// `/r/<token>[/<action>]` → (token, action).
pub fn route(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/r/")?;
    let (t, action) = rest.split_once('/').unwrap_or((rest, ""));
    crate::shares::valid_token(t).then_some((t, action))
}

pub fn set_cookie(token: &str, v: &str) -> String {
    format!("Set-Cookie: bia_r={v}; Path=/r/{token}; HttpOnly; Secure; SameSite=Strict; Max-Age=2592000")
}

pub fn cookie(header: Option<&str>) -> String {
    header
        .unwrap_or("")
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, v)| *k == "bia_r" && crate::shares::valid_token(v))
        .map(|(_, v)| v.to_string())
        .unwrap_or_default()
}

impl Page {
    fn over(&self, now: u64) -> bool {
        self.page["closed"] == true || self.page["until"].as_u64().unwrap_or(0) <= now
    }
    fn asks(&self) -> &Value {
        &self.page["ask"]["n"]
    }
    fn for_browser(&self, now: u64) -> Value {
        let mut v = self.page.clone();
        v["sent"] = json!(!self.answer.is_null());
        v["closed"] = json!(self.over(now));
        v
    }
}

impl Pages {
    pub fn load(files: &Path, bus: Arc<Bus>) -> Arc<Pages> {
        let path = files.join("state/web/rooms.json");
        Arc::new(Pages { all: Mutex::new(bia_mcp::statefile::read_or_default(&path)), path, bus })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Page>> {
        self.all.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, all: &Vec<Page>) {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = bia_mcp::statefile::write_json(&self.path, all) {
            self.bus.log(&format!("  web: room pages not saved: {e}"));
            return;
        }
        // the links' secrets are in it
        for f in [bia_mcp::statefile::backup_path(&self.path), self.path.clone()] {
            let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600));
            if let Some(s) = crate::shares::shares() {
                s.own(&f);
            }
        }
    }

    fn tell(&self, p: &Page) {
        let mut v = p.answer.clone();
        v["t"] = json!("room_web");
        v["link"] = json!(p.link);
        v["as"] = json!(p.by);
        self.bus.event(v);
    }

    /// The agent's side: what the page shows; `new` = with a new link, the old one is dead.
    /// Returns the secret of the link.
    fn put(&self, link: &str, new: bool, page: Value, now: u64) -> Result<String, String> {
        let mut all = self.lock();
        all.retain(|p| p.closed == 0 || p.closed + KEEP > now);
        if all.len() >= MAX_PAGES {
            all.remove(0);
        }
        let i = match all.iter().position(|p| p.link == link) {
            Some(i) => i,
            None => {
                all.push(Page { link: link.into(), ..Default::default() });
                all.len() - 1
            }
        };
        let p = &mut all[i];
        if new || p.token.is_empty() {
            p.token = crate::shares::token()?;
            p.cookie.clear();
            p.by.clear();
            p.answer = Value::Null;
        }
        p.page = page;
        if !p.answer.is_null() && *p.asks() != p.answer["n"] {
            p.answer = Value::Null;
        }
        p.closed = if p.over(now) { now } else { 0 };
        let t = p.token.clone();
        self.save(&all);
        Ok(t)
    }

    fn mine<'a>(all: &'a mut [Page], token: &str, cookie: &str) -> Result<&'a mut Page, No> {
        let p = all.iter_mut().find(|p| p.token == token).ok_or(No::Closed)?;
        if p.cookie.is_empty() {
            return Err(No::Closed);
        }
        if p.cookie != cookie {
            return Err(No::Used);
        }
        Ok(p)
    }

    /// What a browser sees: the whole page when it is theirs, before that only who invites.
    pub fn view(&self, token: &str, cookie: &str, now: u64) -> Result<Value, No> {
        let mut all = self.lock();
        let p = all.iter().find(|p| p.token == token).ok_or(No::Closed)?;
        if p.cookie.is_empty() {
            return if p.over(now) { Err(No::Closed) } else { Ok(json!({"new": true, "host": p.page["host"], "member": p.page["member"]})) };
        }
        Self::mine(&mut all, token, cookie).map(|p| p.for_browser(now))
    }

    /// The button: this browser takes the link. Returns its cookie.
    pub fn open(&self, token: &str, cookie: &str, by: &str, now: u64) -> Result<String, No> {
        let mut all = self.lock();
        let p = all.iter_mut().find(|p| p.token == token).ok_or(No::Closed)?;
        if !p.cookie.is_empty() {
            return if p.cookie == cookie { Ok(cookie.into()) } else { Err(No::Used) };
        }
        if p.over(now) {
            return Err(No::Closed);
        }
        p.cookie = crate::shares::token().map_err(|_| No::Bad("try again"))?;
        p.by = by.into();
        let c = p.cookie.clone();
        let ev = json!({"what": "opened", "n": 0});
        // to come in is an answer the agent must have; that an opinion's page was opened is news
        if p.page["ask"]["enter"] == true {
            p.answer = ev;
            p.told = now;
            self.tell(p);
        } else {
            let told = Page { link: p.link.clone(), by: by.into(), answer: ev, ..Default::default() };
            self.tell(&told);
        }
        self.save(&all);
        Ok(c)
    }

    pub fn say(&self, token: &str, cookie: &str, by: &str, v: &Value, now: u64) -> Result<(), No> {
        let mut all = self.lock();
        let p = Self::mine(&mut all, token, cookie)?;
        if p.over(now) {
            return Err(No::Closed);
        }
        let text: String = v["text"].as_str().unwrap_or("").trim().chars().take(MAX_TEXT).collect();
        if !p.answer.is_null() || p.asks().is_null() || v["n"] != *p.asks() || p.page["ask"]["enter"] == true {
            return Err(No::Bad("not asked now"));
        }
        let ask = &p.page["ask"];
        let proposed = |k: &str| ask[k].as_str().is_some_and(|s| !s.is_empty());
        let agree = v["agree"].as_bool();
        if (proposed("result") || proposed("join")) && agree.is_none() {
            return Err(No::Bad("yes or no is needed"));
        }
        if text.is_empty() && (agree == Some(false) || p.page["member"] != true) {
            return Err(No::Bad("text is needed"));
        }
        p.answer = json!({"what": "answer", "n": v["n"], "text": text, "agree": agree});
        // the answer stands under the name it came with
        p.by = by.into();
        p.told = now;
        self.tell(p);
        self.save(&all);
        Ok(())
    }

    fn tick(&self, now: u64) {
        for p in self.lock().iter_mut().filter(|p| !p.answer.is_null() && now >= p.told + AGAIN) {
            p.told = now;
            self.tell(p);
        }
    }
}

static PAGES: OnceLock<Arc<Pages>> = OnceLock::new();

pub fn init(files: &Path, bus: Arc<Bus>) {
    let p = Pages::load(files, bus);
    if PAGES.set(p.clone()).is_ok() {
        let _ = std::thread::Builder::new().name("web-rooms".into()).spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            p.tick(crate::shares::clock());
        });
    }
}

pub fn pages() -> Option<Arc<Pages>> {
    PAGES.get().cloned()
}

pub fn tool_page(_: &Ctx, a: Value) -> Result<String, String> {
    let p = pages().ok_or("room pages are not running")?;
    let link = a["link"].as_str().filter(|l| !l.is_empty()).ok_or("link is required")?;
    if !a["page"].is_object() {
        return Err("page is required".into());
    }
    let new = bia_mcp::arg_bool(&a, "new", false);
    // without an address there is no link to give
    let origins = crate::WEB.get().ok_or("the web server is not listening (web_status)")?.origins();
    if new && bia_mcp::apps::page_link(&origins, "/", None).is_none() {
        return Err("bia's web server has no address yet (web_status)".into());
    }
    let token = p.put(link, new, a["page"].clone(), crate::shares::clock())?;
    let url = bia_mcp::apps::page_link(&origins, &format!("/r/{token}"), None).unwrap_or_default();
    let note = if bia_mcp::apps::is_private(&url) { " (the address works only inside bia's own network, and the browser warns about its certificate)" } else { "" };
    Ok(format!("{url}{note}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(name: &str) -> Arc<Pages> {
        let d = std::env::temp_dir().join(format!("bia-roompage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("state/web")).unwrap();
        Pages::load(&d, Arc::new(Bus::new(d.clone())))
    }

    #[test]
    fn a_link_works_once() {
        let p = pages("once");
        let page = json!({"host": "Ines", "topic": "SECRET", "member": false, "until": 1000, "ask": {"n": 1}});
        let t = p.put("link:1", true, page.clone(), 10).unwrap();
        let v = p.view(&t, "", 10).unwrap();
        assert!(v["new"] == true && !v.to_string().contains("SECRET"), "before the button it says nothing");
        assert_eq!(p.say(&t, "", "ann", &json!({"n": 1, "text": "x"}), 10), Err(No::Closed));
        let c = p.open(&t, "", "ann", 10).unwrap();
        assert_eq!(p.view(&t, &c, 10).unwrap()["topic"], "SECRET");
        assert_eq!(p.open(&t, "", "ann", 10), Err(No::Used));
        assert_eq!(p.view(&t, "abcdefghijkmnpqr", 10), Err(No::Used));
        assert_eq!(p.say(&t, "abcdefghijkmnpqr", "ann", &json!({"n": 1, "text": "x"}), 10), Err(No::Used));
        assert!(p.say(&t, &c, "ann", &json!({"n": 1, "text": " "}), 10).is_err());
        p.say(&t, &c, "ann", &json!({"n": 1, "text": "April"}), 10).unwrap();
        assert!(p.say(&t, &c, "ann", &json!({"n": 1, "text": "May"}), 10).is_err(), "once");
        assert_eq!(p.view(&t, &c, 10).unwrap()["sent"], true);
        assert_eq!(p.lock()[0].by, "ann");
        // kept until the agent's page no longer asks
        p.put("link:1", false, page.clone(), 11).unwrap();
        assert_eq!(p.lock()[0].answer["text"], "April");
        let mut done = page.clone();
        done["ask"] = Value::Null;
        p.put("link:1", false, done, 12).unwrap();
        assert!(p.lock()[0].answer.is_null());
        // a new link kills the old one
        let t2 = p.put("link:1", true, page, 13).unwrap();
        assert!(t2 != t && p.view(&t, &c, 13) == Err(No::Closed));
        assert_eq!(p.view(&t2, "", 1001), Err(No::Closed), "over");
    }

    #[test]
    fn a_proposal_needs_a_yes_or_a_no() {
        let p = pages("vote");
        let page = json!({"host": "Ines", "member": true, "until": 1000, "ask": {"n": 3, "result": "two in May", "join": ""}});
        let t = p.put("link:2", true, page, 10).unwrap();
        let c = p.open(&t, "", "ann", 10).unwrap();
        assert!(p.say(&t, &c, "ann", &json!({"n": 2, "agree": true}), 10).is_err());
        assert!(p.say(&t, &c, "ann", &json!({"n": 3, "text": "hm"}), 10).is_err());
        assert!(p.say(&t, &c, "ann", &json!({"n": 3, "agree": false}), 10).is_err());
        p.say(&t, &c, "ann", &json!({"n": 3, "agree": true}), 10).unwrap();
        // it is there after a restart
        let again: Vec<Page> = bia_mcp::statefile::read_or_default(&p.path);
        assert_eq!(again[0].answer["agree"], true);
    }

    #[test]
    fn addresses() {
        assert_eq!(route("/r/abcdefghijkmnpqr/say"), Some(("abcdefghijkmnpqr", "say")));
        assert_eq!(route("/r/../x"), None);
        assert_eq!(cookie(Some("a=b; bia_r=abcdefghijkmnpqr")), "abcdefghijkmnpqr");
    }
}
