//! Contacts: people linked to channels, with a trust level and a preferred language.
//! Persisted under /home/bia/files/state. A channel belongs to one contact (hard link);
//! web and console chats belong to the contact named like the client identity.
//! The channel → language map is mirrored to /home/bia/files/speech/contacts.json for
//! the speech MCPs (calls and voice notes start in the person's language).
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub identifier: String,
    #[serde(default = "normal_trust")]
    pub trust: String,
    #[serde(default)]
    pub channels: Vec<String>,
    /// Free text from before 2.13; it moves into their profile once ([`Contacts::take_notes`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Had notes: made on purpose, never merged away like an auto-created contact.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noted: bool,
    /// A group chat, not a person: it has a name, its channel and a profile like anyone, but
    /// never trust, and nobody is taken for it (its members are in groups.json).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
    /// Preferred language (en, ru, …): set explicitly, or learned from their speech.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    /// `lang` was set explicitly (never overridden by what is heard).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lang_set: bool,
    /// A different language heard once; it replaces `lang` when heard again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang_pending: String,
    /// The person's own ids on the platforms (channel form, `instagram:<user id>`) where their
    /// direct chat has a different id: learned from their direct messages, so they are found
    /// as members and senders in groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// What they belong to, in bia's own words: customer, strategic, supplier, staff, sales.
    /// It gives them no right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
}

/// Channels that name the person by their identity (console: root; web: the client certificate)
/// rather than by a stored link (telegram:<id>, whatsapp:<phone>).
pub fn identity_channel(channel: &str) -> bool {
    channel == "console" || channel == "web" || channel.starts_with("web:")
}

fn normal_trust() -> String {
    "normal".into()
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    contacts: Vec<Contact>,
}

pub struct Contacts {
    path: PathBuf,
    contacts: Vec<Contact>,
}

/// A phone number is a credential like a Telegram or WhatsApp id: linked to a contact, it is
/// them, root too. Only a whole number is: a sender name, a short code or a hidden number is
/// whatever the sender chose.
fn proves_sender(channel: &str) -> bool {
    channel.strip_prefix("phone:").is_none_or(|n| {
        n.strip_prefix('+').is_some_and(|d| (8..=15).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl Contacts {
    pub fn load(path: &Path) -> Contacts {
        // before 2.13 the file was addressbook.json: it moves once, with its copy
        let old = path.with_file_name("addressbook.json");
        if !path.exists() && old.exists() {
            use bia_mcp::statefile::backup_path;
            let _ = std::fs::rename(backup_path(&old), backup_path(path));
            if let Err(e) = std::fs::rename(&old, path) {
                eprintln!("contacts: {} did not move: {e}", old.display());
            }
        }
        let contacts = bia_mcp::statefile::read::<File>(path)
            .map(|f| f.contacts)
            .unwrap_or_default();
        Contacts {
            path: path.to_path_buf(),
            contacts,
        }
    }

    fn save(&self) -> Result<()> {
        bia_mcp::statefile::write_json(
            &self.path,
            &File {
                contacts: self.contacts.clone(),
            },
        )?;
        self.export_langs();
        unsafe { libc::sync() };
        Ok(())
    }

    /// files/speech/contacts.json: {"channels": {channel: lang}, "identities": {id: lang}}.
    fn export_langs(&self) {
        let Some(files) = self.path.parent().and_then(|p| p.parent()) else {
            return;
        };
        let mut channels = serde_json::Map::new();
        let mut identities = serde_json::Map::new();
        for c in self.contacts.iter().filter(|c| !c.lang.is_empty()) {
            identities.insert(c.id.clone(), c.lang.clone().into());
            for ch in &c.channels {
                channels.insert(ch.clone(), c.lang.clone().into());
            }
        }
        let dir = files.join("speech");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("contacts.json");
        let tmp = out.with_extension("json.tmp");
        let body = serde_json::json!({"channels": channels, "identities": identities});
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&body).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &out);
        }
    }

    /// The contact behind an envelope: web/console by identity, others by channel.
    pub fn find_for(&self, identity: &str, channel: &str) -> Option<&Contact> {
        if identity_channel(channel) {
            return self.contacts.iter().find(|c| c.id == identity);
        }
        self.contacts
            .iter()
            .find(|c| !c.group && c.channels.iter().any(|ch| ch == channel))
    }

    /// Someone known only from a group spoke to bia: their entry, by their own platform id (a
    /// later direct chat joins it). A name someone else has already is not taken for them.
    pub fn ensure_member(&mut self, sender: &str, label: &str) -> bool {
        if sender.is_empty() || self.find_by_id(sender).is_some() || self.find_group(sender).is_some() {
            return false;
        }
        let taken = |x: &str| self.contacts.iter().any(|c| c.id == x || c.identifier == x);
        let id = if label.is_empty() || taken(label) {
            sender.replace(':', "-")
        } else {
            label.to_string()
        };
        if taken(&id) {
            return false;
        }
        self.contacts.push(Contact {
            name: if label.is_empty() { id.clone() } else { label.into() },
            identifier: id.clone(),
            id,
            trust: "normal".into(),
            channels: vec![],
            notes: String::new(),
            noted: false,
            group: false,
            lang: String::new(),
            lang_set: false,
            lang_pending: String::new(),
            ids: vec![sender.into()],
            groups: vec![],
        });
        let _ = self.save();
        true
    }

    /// A direct chat opened by someone known by their platform id: it is theirs.
    pub fn join_direct(&mut self, channel: &str, sender: &str) {
        if self.contacts.iter().any(|c| c.channels.iter().any(|ch| ch == channel)) {
            return;
        }
        let id = [sender, channel].iter().find_map(|x| self.find_by_id(x)).map(|c| c.id.clone());
        if let Some(c) = id.and_then(|id| self.contacts.iter_mut().find(|c| c.id == id)) {
            c.channels.push(channel.into());
            let _ = self.save();
        }
    }

    /// The entry of the group chat on `channel`.
    pub fn find_group(&self, channel: &str) -> Option<&Contact> {
        self.contacts
            .iter()
            .find(|c| c.group && c.channels.iter().any(|ch| ch == channel))
    }

    /// A message came from this group: its entry (made the first time), named after its title
    /// until someone names it otherwise. A person the group's channel was linked to loses it:
    /// everyone in the group would count as them. Returns the id, and whether it is new.
    pub fn ensure_group(&mut self, channel: &str, title: &str) -> (String, bool) {
        let mut dirty = false;
        for c in self.contacts.iter_mut().filter(|c| !c.group) {
            let n = c.channels.len();
            c.channels.retain(|ch| ch != channel);
            dirty |= c.channels.len() != n;
        }
        let found = self
            .contacts
            .iter_mut()
            .find(|c| c.group && c.channels.iter().any(|ch| ch == channel));
        let out = if let Some(c) = found {
            if !title.is_empty() && c.identifier != title {
                if c.name == c.identifier || c.name == c.id {
                    c.name = title.into();
                }
                c.identifier = title.into();
                dirty = true;
            }
            (c.id.clone(), false)
        } else {
            let id = format!("group-{}", channel.replace(":-", "-").replace(':', "-"));
            self.contacts.push(Contact {
                id: id.clone(),
                name: if title.is_empty() { id.clone() } else { title.into() },
                identifier: title.into(),
                trust: "normal".into(),
                channels: vec![channel.into()],
                notes: String::new(),
                noted: false,
                group: true,
                lang: String::new(),
                lang_set: false,
                lang_pending: String::new(),
                ids: vec![],
                groups: vec![],
            });
            dirty = true;
            (id, true)
        };
        if dirty {
            let _ = self.save();
        }
        out
    }

    /// A group is nobody: no trust, and its chat never belongs to a person.
    fn check_group(&self, id: &str, trust: Option<&str>, channels: &[String]) -> Result<()> {
        let group = self.contacts.iter().any(|c| c.id == id && c.group);
        if group && trust == Some("root") {
            bail!("{id} is a group: only people have trust (chat_level ranks a chat)");
        }
        for ch in channels {
            if self.find_group(ch).is_some_and(|g| g.id != id) {
                bail!("{ch} is a group chat with its own entry: linked to a person, everyone in it would count as them");
            }
            if group && !self.find_group(ch).is_some_and(|g| g.id == id) {
                bail!("{id} is a group: its only channel is its chat");
            }
        }
        Ok(())
    }

    /// A person wrote on web for the first time: their contact (id = identity), so they have a
    /// profile. Returns whether it is new.
    pub fn ensure_identity(&mut self, identity: &str) -> bool {
        if identity.is_empty() || self.contacts.iter().any(|c| c.id == identity) {
            return false;
        }
        self.contacts.push(Contact {
            id: identity.to_string(),
            name: identity.to_string(),
            identifier: String::new(),
            trust: if identity == crate::tools::ID_ROOT {
                "root".into()
            } else {
                "normal".into()
            },
            channels: vec![],
            notes: String::new(),
            noted: false,
            group: false,
            lang: String::new(),
            lang_set: false,
            lang_pending: String::new(),
            ids: vec![],
            groups: vec![],
        });
        let _ = self.save();
        true
    }

    /// The contact a platform user id (channel form) belongs to: their direct chat has that
    /// id, or it was learned from their direct messages (`ids`).
    pub fn find_by_id(&self, id: &str) -> Option<&Contact> {
        if id.is_empty() {
            return None;
        }
        self.contacts
            .iter()
            .find(|c| !c.group && (c.channels.iter().any(|ch| ch == id) || c.ids.iter().any(|x| x == id)))
    }

    /// A person with root trust: root, or a contact with trust root.
    pub fn is_root_id(&self, id: &str) -> bool {
        id == crate::tools::ID_ROOT
            || (proves_sender(id) && self.find_by_id(id).is_some_and(|c| c.trust == "root"))
    }

    /// Whether a message there is surely from whom the channel names.
    pub fn sure(channel: &str) -> bool {
        proves_sender(channel)
    }

    /// Root itself, or a contact with root trust writing where the sender is certain.
    pub fn is_root_at(&self, identity: &str, channel: &str) -> bool {
        proves_sender(channel)
            && ((identity == crate::tools::ID_ROOT && !channel.starts_with("phone:"))
                || self.find_for(identity, channel).is_some_and(|c| c.trust == "root"))
    }

    /// A direct chat's sender id differs from the chat's id (Instagram, MAX): keep it with the
    /// chat's contact. Returns whether it was new.
    pub fn note_sender(&mut self, channel: &str, sender: &str) -> bool {
        if sender.is_empty() || sender == channel {
            return false;
        }
        let Some(c) = self
            .contacts
            .iter_mut()
            .find(|c| c.channels.iter().any(|ch| ch == channel))
        else {
            return false;
        };
        if c.ids.iter().any(|x| x == sender) {
            return false;
        }
        c.ids.push(sender.to_string());
        let _ = self.save();
        true
    }

    /// Speech in `code` was heard from this person. The first language heard is
    /// adopted; a different one replaces it when heard twice in a row. An explicitly
    /// set language is kept. Returns the new language when it changed.
    pub fn observe_lang(
        &mut self,
        identity: &str,
        channel: &str,
        code: &str,
    ) -> Result<Option<String>> {
        let code = code.trim().trim_end_matches('?');
        if code.is_empty() {
            return Ok(None);
        }
        let idx = if identity_channel(channel) {
            match self.contacts.iter().position(|c| c.id == identity) {
                Some(i) => i,
                None => {
                    self.contacts.push(Contact {
                        id: identity.to_string(),
                        name: identity.to_string(),
                        identifier: String::new(),
                        trust: if identity == crate::tools::ID_ROOT {
                            "root".into()
                        } else {
                            "normal".into()
                        },
                        channels: vec![],
                        notes: String::new(),
                        noted: false,
                        group: false,
                        lang: String::new(),
                        lang_set: false,
                        lang_pending: String::new(),
                        ids: vec![],
                        groups: vec![],
                    });
                    self.contacts.len() - 1
                }
            }
        } else {
            match self
                .contacts
                .iter()
                .position(|c| !c.group && c.channels.iter().any(|ch| ch == channel))
            {
                Some(i) => i,
                None => return Ok(None),
            }
        };
        let c = &mut self.contacts[idx];
        let changed = if c.lang_set || c.lang == code {
            c.lang_pending.clear();
            None
        } else if c.lang.is_empty() || c.lang_pending == code {
            c.lang = code.to_string();
            c.lang_pending.clear();
            Some(code.to_string())
        } else {
            c.lang_pending = code.to_string();
            None
        };
        self.save()?;
        Ok(changed)
    }

    /// Hard-link `channel` to contact `id`: it leaves any other contact (an auto-created
    /// one left without channels is merged away: its language carries over).
    pub fn link(&mut self, id: &str, channel: &str) -> Result<Contact> {
        if identity_channel(channel) {
            bail!("{channel} belongs to the client identity already (contact id = identity)");
        }
        if !self.contacts.iter().any(|c| c.id == id) {
            bail!("no contact {id}; create it with contact_set first");
        }
        self.check_group(id, None, &[channel.to_string()])?;
        let mut carried = String::new();
        let mut emptied = Vec::new();
        let mut groups: Vec<String> = Vec::new();
        for c in self.contacts.iter_mut().filter(|c| c.id != id) {
            if c.channels.iter().any(|ch| ch == channel) {
                c.channels.retain(|ch| ch != channel);
                if carried.is_empty() {
                    carried = c.lang.clone();
                }
                if c.channels.is_empty() {
                    groups.append(&mut c.groups.clone());
                }
                // auto-created for this channel (no notes, nothing set by hand)
                if c.channels.is_empty() && c.notes.is_empty() && !c.noted && !c.lang_set && c.trust == "normal"
                {
                    emptied.push(c.id.clone());
                }
            }
        }
        self.contacts.retain(|c| !emptied.contains(&c.id));
        let c = self
            .contacts
            .iter_mut()
            .find(|c| c.id == id)
            .expect("checked");
        if !c.channels.iter().any(|ch| ch == channel) {
            c.channels.push(channel.to_string());
        }
        if c.lang.is_empty() && !carried.is_empty() {
            c.lang = carried;
        }
        for g in groups {
            if !c.groups.contains(&g) {
                c.groups.push(g);
            }
        }
        let out = c.clone();
        self.save()?;
        Ok(out)
    }

    /// Remove `channel` from whichever contact has it.
    pub fn unlink(&mut self, channel: &str) -> Result<bool> {
        let mut hit = false;
        for c in &mut self.contacts {
            let n = c.channels.len();
            c.channels.retain(|ch| ch != channel);
            hit |= c.channels.len() != n;
        }
        if hit {
            self.save()?;
        }
        Ok(hit)
    }

    /// The contacts' old notes, taken out for their profiles: (contact id, text).
    pub fn take_notes(&mut self) -> Vec<(String, String)> {
        let mut out = vec![];
        for c in self.contacts.iter_mut().filter(|c| !c.notes.trim().is_empty()) {
            out.push((c.id.clone(), std::mem::take(&mut c.notes)));
            c.noted = true;
        }
        out
    }

    /// Write the book after [`Contacts::take_notes`] (once the profiles hold them).
    pub fn notes_moved(&self) {
        let _ = self.save();
    }

    pub fn list(&self) -> &[Contact] {
        &self.contacts
    }

    pub fn remember_channel(
        &mut self,
        channel: &str,
        name: &str,
        identifier: &str,
    ) -> Result<Contact> {
        if let Some(c) = self.contacts.iter_mut().find(|c| {
            c.channels.iter().any(|ch| ch == channel)
                || (!identifier.is_empty() && c.identifier == identifier)
        }) {
            if !c.channels.iter().any(|ch| ch == channel) {
                c.channels.push(channel.to_string());
            }
            if c.name.is_empty() && !name.is_empty() {
                c.name = name.to_string();
            }
            let out = c.clone();
            self.save()?;
            return Ok(out);
        }
        let id = if identifier.is_empty() {
            channel.replace(':', "-")
        } else {
            identifier.trim_start_matches('@').to_string()
        };
        let c = Contact {
            id: id.clone(),
            name: if name.is_empty() {
                id.clone()
            } else {
                name.to_string()
            },
            identifier: identifier.to_string(),
            trust: "normal".into(),
            channels: vec![channel.to_string()],
            notes: String::new(),
            noted: false,
            group: false,
            lang: String::new(),
            lang_set: false,
            lang_pending: String::new(),
            ids: vec![],
            groups: vec![],
        };
        self.contacts.push(c.clone());
        self.save()?;
        Ok(c)
    }

    pub fn upsert(
        &mut self,
        id: &str,
        name: Option<&str>,
        identifier: Option<&str>,
        trust: Option<&str>,
        channels: Option<Vec<String>>,
        lang: Option<&str>,
    ) -> Result<Contact> {
        let lang = lang.map(|l| l.trim().to_ascii_lowercase());
        self.check_group(id, trust, channels.as_deref().unwrap_or(&[]))?;
        if let Some(c) = self.contacts.iter_mut().find(|c| c.id == id) {
            if let Some(l) = &lang {
                c.lang = l.clone();
                c.lang_set = !l.is_empty();
                c.lang_pending.clear();
            }
            if let Some(n) = name {
                c.name = n.to_string();
            }
            if let Some(i) = identifier {
                c.identifier = i.to_string();
            }
            if let Some(t) = trust {
                if t != "normal" && t != "root" {
                    bail!("trust must be normal or root");
                }
                c.trust = t.to_string();
            }
            if let Some(ch) = channels {
                c.channels = ch;
            }
            let out = c.clone();
            self.save()?;
            return Ok(out);
        }
        let trust = trust.unwrap_or("normal");
        if trust != "normal" && trust != "root" {
            bail!("trust must be normal or root");
        }
        let c = Contact {
            id: id.to_string(),
            name: name.unwrap_or(id).to_string(),
            identifier: identifier.unwrap_or("").to_string(),
            trust: trust.to_string(),
            channels: channels.unwrap_or_default(),
            notes: String::new(),
            noted: false,
            group: false,
            lang_set: lang.as_deref().is_some_and(|l| !l.is_empty()),
            lang: lang.unwrap_or_default(),
            lang_pending: String::new(),
            ids: vec![],
            groups: vec![],
        };
        self.contacts.push(c.clone());
        self.save()?;
        Ok(c)
    }

    /// The groups they belong to, all of them; [] = none.
    pub fn set_groups(&mut self, id: &str, groups: &[String]) -> Result<()> {
        let Some(c) = self.contacts.iter_mut().find(|c| c.id == id) else {
            bail!("no contact {id}");
        };
        let mut v: Vec<String> = vec![];
        for g in groups {
            let g = g.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            if !g.is_empty() && g.chars().count() <= 40 && !v.contains(&g) && v.len() < 20 {
                v.push(g);
            }
        }
        c.groups = v;
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> Result<bool> {
        let n = self.contacts.len();
        self.contacts.retain(|c| c.id != id);
        if self.contacts.len() == n {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> (Contacts, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "bia-ab-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("state/contacts.json");
        (Contacts::load(&path), dir)
    }

    #[test]
    fn a_linked_phone_number_is_its_contact_and_a_name_on_an_sms_is_not() {
        let (mut b, _) = book();
        b.upsert("zond", Some("ZonD"), None, Some("root"), None, None).unwrap();
        b.link("zond", "phone:+34600000000").unwrap();
        b.link("zond", "telegram:5").unwrap();
        assert_eq!(b.find_for("+34600000000", "phone:+34600000000").unwrap().id, "zond");
        assert!(b.is_root_at("+34600000000", "phone:+34600000000"));
        assert!(b.is_root_id("phone:+34600000000"));
        // another number, a chosen name, a hidden one: nobody's
        assert!(!b.is_root_at("+34600000001", "phone:+34600000001"));
        assert!(!b.is_root_at("root", "phone:root") && !b.is_root_at("root", "phone:+34600000001"));
        for ch in ["phone:Movistar", "phone:hidden", "phone:600000000"] {
            b.link("zond", ch).unwrap();
            assert!(!b.is_root_at("x", ch) && !b.is_root_id(ch), "{ch}");
        }
        assert!(b.is_root_at("x", "telegram:5") && b.is_root_id("telegram:5"));
        assert!(b.is_root_at("root", "web"));
    }

    #[test]
    fn language_is_learned_and_explicit_wins() {
        let (mut b, dir) = book();
        b.remember_channel("telegram:5", "user:5", "user:5")
            .unwrap();
        assert_eq!(
            b.observe_lang("user:5", "telegram:5", "ru").unwrap(),
            Some("ru".into()),
            "first heard is adopted"
        );
        assert_eq!(
            b.observe_lang("user:5", "telegram:5", "en?").unwrap(),
            None,
            "one other utterance is not enough"
        );
        assert_eq!(
            b.observe_lang("user:5", "telegram:5", "ru").unwrap(),
            None,
            "back to ru resets"
        );
        assert_eq!(b.observe_lang("user:5", "telegram:5", "en").unwrap(), None);
        assert_eq!(
            b.observe_lang("user:5", "telegram:5", "en").unwrap(),
            Some("en".into()),
            "twice in a row switches"
        );
        let id = b.find_for("x", "telegram:5").unwrap().id.clone();
        b.upsert(&id, None, None, None, None, Some("de"))
            .unwrap();
        assert_eq!(b.observe_lang("user:5", "telegram:5", "fr").unwrap(), None);
        assert_eq!(
            b.observe_lang("user:5", "telegram:5", "fr").unwrap(),
            None,
            "explicit language is kept"
        );
        // web chats belong to the identity's contact
        assert_eq!(
            b.observe_lang("root", "web:c1", "ru").unwrap(),
            Some("ru".into())
        );
        assert_eq!(b.find_for("root", "web").unwrap().lang, "ru");
        let m: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("speech/contacts.json")).unwrap())
                .unwrap();
        assert_eq!(m["channels"]["telegram:5"], "de");
        assert_eq!(m["identities"]["root"], "ru");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn link_moves_channel_and_merges_stub() {
        let (mut b, dir) = book();
        b.remember_channel("telegram:31362240", "user:31362240", "user:31362240")
            .unwrap();
        b.observe_lang("user:31362240", "telegram:31362240", "ru")
            .unwrap();
        b.upsert("root", Some("ZonD"), None, Some("root"), None, None)
            .unwrap();
        let c = b.link("root", "telegram:31362240").unwrap();
        assert_eq!(c.channels, ["telegram:31362240"]);
        assert_eq!(c.lang, "ru", "language carried from the stub");
        assert_eq!(b.list().len(), 1, "the auto-created stub is merged away");
        assert!(b.link("nobody", "telegram:1").is_err());
        assert!(
            b.link("root", "web:x").is_err(),
            "web chats are linked by identity"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A group has an entry like anyone, but no one is ever taken for it, nor it for root.
    #[test]
    fn a_group_is_an_entry_but_nobody() {
        let dir = std::env::temp_dir().join(format!("bia-book-group-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let mut b = Contacts::load(&dir.join("state/contacts.json"));
        // an old book with the group's chat linked to root
        b.upsert("zond", None, None, Some("root"), Some(vec!["telegram:1".into(), "telegram:-5".into()]), None)
            .unwrap();
        assert_eq!(b.ensure_group("telegram:-5", ""), ("group-telegram-5".into(), true));
        assert!(!b.is_root_at("Ben", "telegram:-5") && !b.is_root_id("telegram:-5"));
        assert!(b.is_root_id("telegram:1"));
        assert!(b.find_for("Ben", "telegram:-5").is_none() && b.find_by_id("telegram:-5").is_none());
        assert_eq!(b.ensure_group("telegram:-5", "Trip"), ("group-telegram-5".into(), false));
        assert_eq!(b.find_group("telegram:-5").unwrap().name, "Trip");
        assert!(b.link("zond", "telegram:-5").is_err());
        assert!(b.upsert("zond", None, None, None, Some(vec!["telegram:-5".into()]), None).is_err());
        assert!(b.upsert("group-telegram-5", None, None, Some("root"), None, None).is_err());
        b.upsert("group-telegram-5", Some("Our trip"), None, None, None, None).unwrap();
        b.ensure_group("telegram:-5", "Trip 2");
        assert_eq!(b.find_group("telegram:-5").unwrap().name, "Our trip", "a name given stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Met in a group, then in a direct chat: one entry; a namesake never gets another's.
    #[test]
    fn met_in_a_group_first() {
        let dir = std::env::temp_dir().join(format!("bia-book-member-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let mut b = Contacts::load(&dir.join("state/contacts.json"));
        b.upsert("Anna", None, None, Some("root"), Some(vec!["max:1".into()]), None).unwrap();
        assert!(b.ensure_member("max:77", "Anna"));
        assert!(!b.ensure_member("max:77", "Anna"));
        assert!(!b.is_root_id("max:77"), "the root Anna is someone else");
        // her direct chat has another id than she has
        b.join_direct("max:900", "max:77");
        b.remember_channel("max:900", "Anna", "Anna").unwrap();
        assert_eq!(b.find_for("", "max:900").unwrap().id, "max-77");
        assert_eq!(b.list().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The file of before 2.13 moves once, with everyone's trust, even when only its copy is good.
    #[test]
    fn the_old_file_moves() {
        for broken in [false, true] {
            let dir = std::env::temp_dir().join(format!("bia-book-old-{broken}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let st = dir.join("state");
            std::fs::create_dir_all(&st).unwrap();
            let body = r#"{"contacts":[{"id":"zond","name":"Zond","trust":"root","channels":["telegram:1"]}]}"#;
            std::fs::write(st.join("addressbook.json"), if broken { "{\"cont" } else { body }).unwrap();
            std::fs::write(st.join("addressbook.json.bak"), body).unwrap();
            let b = Contacts::load(&st.join("contacts.json"));
            assert!(b.is_root_id("telegram:1"), "broken={broken}");
            assert!(!st.join("addressbook.json").exists() && !st.join("addressbook.json.bak").exists());
            // a stray old file never comes back over the new one
            std::fs::write(st.join("addressbook.json"), r#"{"contacts":[]}"#).unwrap();
            assert!(Contacts::load(&st.join("contacts.json")).is_root_id("telegram:1"));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
