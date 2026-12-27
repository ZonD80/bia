//! bia deploy on a phone: the server path of `bia-deploy` for the Android (Kotlin) and iOS
//! (Swift) apps, through UniFFI. A phone writes no sticks; it checks bia's brain (an API key
//! or a ChatGPT sign-in), logs in to a server over SSH, takes it over with the release's
//! takeover.sh, keeps bia's key (root's certificate) and waits for the new bia.
//!
//! Every call blocks: the apps call them off the main thread (coroutines, Swift tasks).
use bia_deploy::remote::{self, ssh, Agent, Auth, Deploy, HostKey, Progress};
use bia_deploy::{chatgpt, FmmInput};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
pub enum DeployError {
    // not `message`: Kotlin exceptions have one already
    Failed {
        reason: String,
    },
    /// A server this phone knows answered with another host key (reinstalled, or someone in
    /// between). Connecting again with `accept = now` trusts the new one.
    HostKeyChanged {
        known: String,
        now: String,
    },
    /// A .biaconfig for an address that already has a different key on this phone. It may be
    /// the only copy of root's: importing with `replace` is a person's decision.
    OtherKeyHere {
        host: String,
    },
}

impl std::fmt::Display for DeployError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeployError::Failed { reason } => f.write_str(reason),
            DeployError::OtherKeyHere { host } => {
                write!(f, "another key for {host} is already on this phone")
            }
            DeployError::HostKeyChanged { known, now } => write!(
                f,
                "this server's identity changed: it was {known}, now it is {now}"
            ),
        }
    }
}

impl std::error::Error for DeployError {}

impl From<anyhow::Error> for DeployError {
    fn from(e: anyhow::Error) -> Self {
        match e.downcast_ref::<HostKey>() {
            Some(HostKey::Changed { known, now }) => DeployError::HostKeyChanged {
                known: known.clone(),
                now: now.clone(),
            },
            None => DeployError::Failed {
                reason: format!("{e:#}"),
            },
        }
    }
}

use bia_pki::biaconfig;

type R<T> = Result<T, DeployError>;

/// The app's own folder (keys, known servers, ChatGPT registration, bia's keys). Call first.
#[uniffi::export]
pub fn init(app_dir: String) {
    std::env::set_var("BIA_DEPLOY_HOME", app_dir);
}

/// How the app shows the ChatGPT sign-in page (Custom Tab, in-app Safari): the page talks
/// to this app's own listener on 127.0.0.1, so it must stay in the app.
#[uniffi::export(with_foreign)]
pub trait BrowserOpener: Send + Sync {
    // not `open`: a Swift keyword, which UniFFI 0.32 escapes into the C header too
    fn open_url(&self, url: String) -> bool;
}

#[uniffi::export]
pub fn set_browser_opener(opener: Arc<dyn BrowserOpener>) {
    chatgpt::set_browser_opener(Box::new(move |url| opener.open_url(url.to_string())));
}

// ---- bia's brain ----

#[derive(uniffi::Record)]
pub struct CloudModel {
    pub id: String,
    pub name: String,
    /// Context window in tokens, 0 when unknown.
    pub ctx: u32,
}

fn models(v: Vec<bia_deploy::CloudModel>) -> Vec<CloudModel> {
    v.into_iter()
        .map(|m| CloudModel {
            id: m.id,
            name: m.name,
            ctx: m.ctx,
        })
        .collect()
}

#[derive(uniffi::Record)]
pub struct KeyGuide {
    pub provider: String,
    pub name: String,
    pub about: String,
    pub key_url: String,
    pub pay_url: Option<String>,
}

/// Where to get an API key, per provider ("How do I get a key?").
#[uniffi::export]
pub fn key_guides() -> Vec<KeyGuide> {
    bia_deploy::KEY_GUIDES
        .iter()
        .map(|g| KeyGuide {
            provider: g.provider.into(),
            name: g.name.into(),
            about: g.about.into(),
            key_url: g.key_url.into(),
            pay_url: g.pay_url.map(Into::into),
        })
        .collect()
}

#[uniffi::export]
pub fn key_steps() -> Vec<String> {
    bia_deploy::KEY_STEPS
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[derive(uniffi::Record)]
pub struct KeyInfo {
    pub provider: String,
    pub base_url: String,
    pub models: Vec<CloudModel>,
    /// The model to start from when none is chosen yet.
    pub default_model: String,
}

fn key_info(provider: &str, base_url: String, list: Vec<bia_deploy::CloudModel>) -> KeyInfo {
    let default_model = bia_deploy::starting_model(provider, &list).map_or_else(
        || bia_deploy::default_model(provider).to_string(),
        |m| m.id.clone(),
    );
    KeyInfo {
        provider: provider.into(),
        base_url,
        models: models(list),
        default_model,
    }
}

/// The provider of a pasted key and its models (asks the APIs when the format is shared). A key
/// no provider issues comes back with an empty provider: the app asks for its API's address
/// and the model ID, and waking bia finds the API's style.
#[uniffi::export]
pub fn identify_key(key: String) -> R<KeyInfo> {
    let key = key.trim().to_string();
    if bia_deploy::needs_base_url(&key) {
        return Ok(KeyInfo { provider: String::new(), base_url: String::new(), models: vec![], default_model: String::new() });
    }
    if let Some(p) = bia_deploy::provider_for_key(&key) {
        let m = bia_deploy::list_models(p, &key, "")?;
        return Ok(key_info(p, String::new(), m));
    }
    let (p, base, m) = bia_deploy::probe_key(&key)?;
    Ok(key_info(p, base, m))
}

#[uniffi::export]
pub fn default_model(provider: String) -> String {
    bia_deploy::default_model(&provider).to_string()
}

/// bia's brain: an API key, or a ChatGPT sign-in (`chatgpt_json`, kept by the app as is).
#[derive(uniffi::Record, Clone)]
pub struct Brain {
    pub provider: String,
    pub api_key: String,
    pub model: String,
    pub base_url: String,
    pub ctx: u32,
    pub chatgpt_json: Option<String>,
}

fn fmm(b: &Brain) -> R<FmmInput> {
    let chatgpt = match &b.chatgpt_json {
        Some(j) => Some(serde_json::from_str(j).map_err(|e| DeployError::Failed {
            reason: format!("ChatGPT sign-in: {e}"),
        })?),
        None => None,
    };
    Ok(FmmInput {
        provider: b.provider.clone(),
        api_key: b.api_key.clone(),
        model: b.model.clone(),
        base_url: b.base_url.clone(),
        api: String::new(),
        ctx: if b.ctx == 0 { 131_072 } else { b.ctx },
        enabled: Some(true),
        chatgpt,
    })
}

#[derive(uniffi::Record)]
pub struct Greeting {
    /// What bia says when it wakes up on this brain.
    pub hello: String,
    pub summary: String,
    /// A ChatGPT sign-in after a refresh: the app keeps this one (the old one stops working).
    pub chatgpt_json: Option<String>,
}

/// Wake bia on this brain: one real request in which the model must answer through bia's
/// own tool. Nothing goes anywhere else.
#[uniffi::export]
pub fn wake(brain: Brain) -> R<Greeting> {
    let mut f = fmm(&brain)?.resolve()?;
    f.refresh_chatgpt()?;
    let g = bia_deploy::test_model(&f)?;
    let chatgpt_json = f
        .chatgpt
        .as_ref()
        .map(|a| serde_json::to_string(a).unwrap_or_default());
    Ok(Greeting {
        hello: g.hello,
        summary: g.summary,
        chatgpt_json,
    })
}

#[derive(uniffi::Record)]
pub struct ChatGptSignIn {
    pub email: String,
    pub chatgpt_json: String,
    pub models: Vec<CloudModel>,
    pub default_model: Option<String>,
}

/// "Continue with ChatGPT": the sign-in page opens through the BrowserOpener; this returns
/// when the person finished there (or it failed).
#[uniffi::export]
pub fn chatgpt_sign_in() -> R<ChatGptSignIn> {
    let auth = chatgpt::sign_in(None, &mut |_| {})?;
    let list = chatgpt::list_models(&auth.access_token).unwrap_or_default();
    let default_model = chatgpt::default_model(&list).map(|m| m.id.clone());
    Ok(ChatGptSignIn {
        email: auth.email.clone(),
        chatgpt_json: serde_json::to_string(&auth).map_err(anyhow::Error::from)?,
        models: models(list),
        default_model,
    })
}

#[derive(uniffi::Record)]
pub struct Language {
    pub code: String,
    pub name: String,
    pub voice: bool,
}

#[uniffi::export]
pub fn languages() -> Vec<Language> {
    bia_deploy::lang::languages()
        .into_iter()
        .map(|l| Language {
            code: l.code,
            name: l.name,
            voice: l.voice,
        })
        .collect()
}

// ---- the server ----

#[derive(uniffi::Record)]
pub struct Login {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// One of these: the server's password, or a private key (OpenSSH, PEM or .ppk).
    pub password: Option<String>,
    pub private_key: Option<String>,
    pub passphrase: Option<String>,
}

fn login(l: &Login) -> R<remote::Login> {
    let host = l
        .host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    if host.is_empty() {
        return Err(DeployError::Failed {
            reason: "type the server's address".into(),
        });
    }
    let auth = match (&l.private_key, &l.password) {
        (Some(k), _) if !k.trim().is_empty() => Auth::Key {
            pem: k.clone(),
            passphrase: l.passphrase.clone().filter(|p| !p.is_empty()),
        },
        (_, Some(p)) if !p.is_empty() => Auth::Password(p.clone()),
        _ => {
            return Err(DeployError::Failed {
                reason: "type the server's password, or give its key".into(),
            })
        }
    };
    let user = if l.user.trim().is_empty() {
        "root".to_string()
    } else {
        l.user.trim().to_string()
    };
    Ok(remote::Login {
        host,
        port: if l.port == 0 { 22 } else { l.port },
        user,
        auth,
    })
}

#[derive(uniffi::Record)]
pub struct Facts {
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub ram_mib: u64,
    pub root_login: bool,
}

#[derive(uniffi::Record)]
pub struct PlanRow {
    pub what: String,
    pub value: String,
}

#[derive(uniffi::Record)]
pub struct Plan {
    pub disk: String,
    pub land: bool,
    pub rows: Vec<PlanRow>,
}

/// What goes onto the server: a new agent with this brain and language, or (no brain) a
/// land waiting for one of the owner's bias with `land_secret`.
#[derive(uniffi::Record)]
pub struct Target {
    pub host: String,
    pub brain: Option<Brain>,
    pub lang: String,
    /// bia's name and gender (male, female or neutral); empty: bia asks on its first start.
    pub bia_name: String,
    pub gender: String,
    pub land_secret: Option<String>,
}

fn deploy(t: &Target) -> R<Deploy> {
    let agent = match (&t.brain, &t.land_secret) {
        (Some(b), _) => Agent::New {
            fmm: fmm(b)?,
            lang: t.lang.clone(),
            persona: bia_deploy::lang::Persona::new(&t.bia_name, &t.gender).map_err(|e| {
                DeployError::Failed {
                    reason: e.to_string(),
                }
            })?,
            setup: String::new(),
        },
        (None, Some(s)) => Agent::Land { secret: s.clone() },
        (None, None) => {
            return Err(DeployError::Failed {
                reason: "no brain and no land secret".into(),
            })
        }
    };
    Ok(Deploy {
        host: t
            .host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string(),
        agent,
        os: None,
    })
}

#[derive(uniffi::Record)]
pub struct Done {
    /// Folder with bia-root.p12 and ca.crt (a new agent; none for a land).
    pub folder: Option<String>,
    pub ca_pem: String,
    pub ca_sha256: String,
    pub agent_name: String,
}

/// What the takeover reports while it runs.
#[uniffi::export(with_foreign)]
pub trait RunListener: Send + Sync {
    /// A line of the takeover's own text; `== …` lines are steps, with a fraction when the
    /// step reports a percentage.
    fn step(&self, text: String, fraction: Option<f32>, detail: String);
    fn line(&self, text: String);
    /// bia's key (root's certificate) is saved on this phone.
    fn certificate(&self, path: String);
    fn rebooting(&self);
}

/// One server, from login to the reboot into bia's installer.
#[derive(uniffi::Object)]
pub struct Server {
    ssh: Mutex<Option<Arc<ssh::Ssh>>>,
}

impl Server {
    fn session(&self) -> R<Arc<ssh::Ssh>> {
        self.ssh
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| DeployError::Failed {
                reason: "not connected".into(),
            })
    }
}

#[uniffi::export]
impl Server {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Server {
            ssh: Mutex::new(None),
        })
    }

    /// Log in and look at the server. A server seen for the first time is trusted; a
    /// changed host key is HostKeyChanged (then `accept` = its new key, after the person
    /// says it was reinstalled).
    pub fn connect(&self, login_: Login, accept: Option<String>) -> R<Facts> {
        let l = login(&login_)?;
        if accept.is_some() {
            let _ = ssh::forget(&l.id());
        }
        let s = ssh::Ssh::connect(&l, accept.as_deref())?;
        let f = remote::facts(&s)?;
        *self.ssh.lock().unwrap() = Some(Arc::new(s));
        Ok(Facts {
            hostname: f.hostname,
            os: f.os,
            arch: f.arch,
            ram_mib: f.ram_mib,
            root_login: f.root_login,
        })
    }

    /// Every check on the server; nothing changes.
    pub fn plan(&self, target: Target, listener: Arc<dyn RunListener>) -> R<Plan> {
        let s = self.session()?;
        let p = remote::plan(&s, &deploy(&target)?, &mut |l| listener.line(l))?;
        Ok(Plan {
            disk: p.disk,
            land: p.land,
            rows: p
                .rows
                .into_iter()
                .filter(|r| r.0 != "staging")
                .map(|(what, value, _)| PlanRow { what, value })
                .collect(),
        })
    }

    /// Replace the server's system with bia (on the disk the plan named). Returns once it
    /// reboots into bia's installer.
    pub fn run(&self, target: Target, disk: String, listener: Arc<dyn RunListener>) -> R<Done> {
        let s = self.session()?;
        let l = listener.clone();
        let on = move |p: Progress| match p {
            Progress::Line(t) => {
                if let Some(step) = t.strip_prefix("== ") {
                    match bia_deploy::parse_progress(step) {
                        Some((what, f, detail)) => l.step(what.into(), Some(f), detail.into()),
                        None => l.step(step.into(), None, String::new()),
                    }
                } else {
                    l.line(t)
                }
            }
            Progress::Certificate(p) => l.certificate(p.display().to_string()),
            Progress::Rebooting => l.rebooting(),
        };
        let d = remote::run(&s, &deploy(&target)?, &disk, &on)?;
        *self.ssh.lock().unwrap() = None;
        Ok(Done {
            folder: d.folder.map(|f| f.display().to_string()),
            ca_pem: d.ca_pem,
            ca_sha256: d.ca_sha256,
            agent_name: d.agent_name,
        })
    }
}

#[uniffi::export(with_foreign)]
pub trait WaitListener: Send + Sync {
    fn waited(&self, seconds: u64);
}

/// Wait until the new bia answers (its web app with that CA; a land: its land port).
#[uniffi::export]
pub fn wait_up(
    host: String,
    ca_pem: Option<String>,
    minutes: u32,
    listener: Arc<dyn WaitListener>,
) -> R<()> {
    let ca = ca_pem.filter(|c| !c.is_empty());
    remote::wait_up(
        &host,
        ca.as_deref(),
        Duration::from_secs(minutes as u64 * 60),
        &mut |t| listener.waited(t.as_secs()),
    )?;
    Ok(())
}

// ---- keys ----

#[derive(uniffi::Record)]
pub struct SshKey {
    /// `ssh-ed25519 AAAA… comment`: what the hosting provider asks for.
    pub public: String,
    /// The private key file on this phone (Login.private_key takes its text).
    pub path: String,
}

/// A new SSH key for a server that is still to be ordered.
#[uniffi::export]
pub fn new_key(comment: String) -> R<SshKey> {
    let k = remote::keys::generate(&comment)?;
    Ok(SshKey {
        public: k.public,
        path: k.path.display().to_string(),
    })
}

/// The keys made earlier, newest first.
#[uniffi::export]
pub fn saved_keys() -> Vec<SshKey> {
    remote::keys::saved()
        .into_iter()
        .map(|(p, k)| SshKey {
            public: k,
            path: p.display().to_string(),
        })
        .collect()
}

#[uniffi::export]
pub fn read_key(path: String) -> R<String> {
    std::fs::read_to_string(&path).map_err(|e| DeployError::Failed {
        reason: format!("{path}: {e}"),
    })
}

/// The public line of a pasted private key (to check it reads).
#[uniffi::export]
pub fn public_key_of(private_key: String, passphrase: Option<String>) -> R<String> {
    Ok(remote::keys::public_of(
        &private_key,
        passphrase.as_deref(),
    )?)
}

/// A land secret for a land (140 bits, groups of four).
#[uniffi::export]
pub fn land_secret() -> String {
    bia_deploy::takeover::land_secret()
}

// ---- bia's key on this phone ----

/// A bia this phone deployed, whose key (bia-root.p12) and CA (ca.crt) are kept here.
#[derive(uniffi::Record, Clone, Debug)]
pub struct SavedBia {
    /// What is dialled: a host or IP, with a port if it is not 443.
    pub host: String,
    /// What a person calls it (from a .biaconfig); may be empty.
    pub name: String,
    pub folder: String,
    /// When its key was saved (unix seconds).
    pub saved_at: u64,
}

/// Delete one saved bia's folder from this phone: its key, CA, address and name. bia itself is not
/// touched. Only a folder directly in `servers` can go.
fn remove_saved(servers: &Path, folder: &Path) -> Result<(), String> {
    let servers = servers.canonicalize().map_err(|e| e.to_string())?;
    let target = folder.canonicalize().map_err(|e| e.to_string())?;
    if target.parent() != Some(servers.as_path()) {
        return Err(format!("{} is not a saved bia", folder.display()));
    }
    std::fs::remove_dir_all(&target).map_err(|e| e.to_string())
}

/// Forget a bia on this phone. See `remove_saved`.
#[uniffi::export]
pub fn forget_bia(folder: String) -> R<()> {
    let servers = bia_deploy::app_dir()
        .map(|d| d.join("servers"))
        .ok_or_else(|| failed("no app folder"))?;
    remove_saved(&servers, Path::new(&folder)).map_err(failed)
}

/// The bias whose keys are on this phone, newest first: for sharing a key again later.
#[uniffi::export]
pub fn saved_bias() -> Vec<SavedBia> {
    let Some(dir) = bia_deploy::app_dir().map(|d| d.join("servers")) else {
        return vec![];
    };
    let mut out: Vec<SavedBia> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let folder = e.path();
            let saved_at = std::fs::metadata(folder.join("bia-root.p12"))
                .and_then(|m| m.modified())
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            // a folder's name is made safe for a file system: an import says the real address
            let read = |f: &str| {
                std::fs::read_to_string(folder.join(f))
                    .ok()
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
            };
            let host =
                read(ADDRESS_FILE).unwrap_or_else(|| e.file_name().to_string_lossy().into_owned());
            let name = read(NAME_FILE).unwrap_or_default();
            Some(SavedBia {
                host,
                name,
                folder: folder.display().to_string(),
                saved_at,
            })
        })
        .collect();
    out.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
    out
}

use remote::{ADDRESS_FILE, NAME_FILE};

fn failed(e: impl std::fmt::Display) -> DeployError {
    DeployError::Failed {
        reason: e.to_string(),
    }
}

/// Whether a file is a .biaconfig at all, before asking anyone for its password.
#[uniffi::export]
pub fn is_biaconfig(path: String) -> bool {
    std::fs::read(path).is_ok_and(|b| biaconfig::is_biaconfig(&b))
}

/// A strong password for a .biaconfig.
#[uniffi::export]
pub fn biaconfig_password() -> R<String> {
    biaconfig::generate_password().map_err(|e| failed(format!("{e:#}")))
}

/// This phone's key for one bia as a .biaconfig to pass on; returns the file's path. Whoever
/// opens it holds this same certificate: it cannot be revoked apart from this phone's.
#[uniffi::export]
pub fn biaconfig_export(
    folder: String,
    host: String,
    name: String,
    password: String,
    out_dir: String,
) -> R<String> {
    let sealed = biaconfig::seal_folder(Path::new(&folder), &host, &name, &password)
        .map_err(|e| failed(format!("{e:#}")))?;
    let out = Path::new(&out_dir);
    std::fs::create_dir_all(out).map_err(failed)?;
    let path = out.join(biaconfig::file_name(&host));
    std::fs::write(&path, sealed).map_err(failed)?;
    Ok(path.display().to_string())
}

/// What a browser gets from this phone for one bia: the .biaconfig file (for its file picker),
/// the same file for the link (`#biaconfig=` + `hash`), and the password the person types on
/// bia's page. The password is made once per bia and kept in its folder, so the file in the
/// picker and the link always open with the one the app shows.
#[derive(uniffi::Record)]
pub struct BrowserKey {
    pub path: String,
    pub password: String,
    /// base64url of the file, for `https://<bia>/#biaconfig=<hash>`
    pub hash: String,
}

const BROWSER_PASSWORD: &str = "browser.password";

#[uniffi::export]
pub fn browser_key(folder: String, host: String, name: String, out_dir: String) -> R<BrowserKey> {
    use base64::Engine;
    let pw_file = Path::new(&folder).join(BROWSER_PASSWORD);
    let password = match std::fs::read_to_string(&pw_file)
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| biaconfig::check_password(p).is_ok())
    {
        Some(p) => p,
        None => {
            let p = biaconfig::generate_password().map_err(|e| failed(format!("{e:#}")))?;
            std::fs::write(&pw_file, &p).map_err(failed)?;
            p
        }
    };
    let path = biaconfig_export(folder, host, name, password.clone(), out_dir)?;
    let bytes = std::fs::read(&path).map_err(failed)?;
    Ok(BrowserKey {
        path,
        password,
        hash: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
    })
}

/// A .biaconfig kept on this phone: its key and CA, for the chat and to pass on. The CA is only
/// trusted for that address, in this app. Saved keys show the first address.
#[uniffi::export]
pub fn biaconfig_import(path: String, password: String, replace: bool) -> R<SavedBia> {
    let raw = std::fs::read(&path).map_err(|e| failed(format!("{path}: {e}")))?;
    let c = biaconfig::open(&raw, &password).map_err(|e| failed(format!("{e:#}")))?;
    let host = c
        .addresses
        .iter()
        .map(|a| a.trim())
        .find(|a| !a.is_empty())
        .ok_or_else(|| failed("no address"))?
        .to_string();
    let folder = remote::server_folder(&host)?;
    if !replace {
        if let Ok(old) = std::fs::read(folder.join("bia-root.p12")) {
            if old != c.p12 {
                return Err(DeployError::OtherKeyHere { host });
            }
        }
    }
    std::fs::create_dir_all(&folder).map_err(failed)?;
    std::fs::write(folder.join("bia-root.p12"), &c.p12).map_err(failed)?;
    std::fs::write(folder.join("ca.crt"), &c.ca).map_err(failed)?;
    std::fs::write(folder.join(ADDRESS_FILE), &host).map_err(failed)?;
    std::fs::write(folder.join(NAME_FILE), &c.name).map_err(failed)?;
    Ok(SavedBia {
        host,
        name: c.name,
        folder: folder.display().to_string(),
        saved_at: 0,
    })
}

/// `host` as the apps keep it (a port only when not 443, IPv6 bare without one), on another port.
fn host_on_port(host: &str, port: u16) -> Option<String> {
    let bare_v6 = !host.starts_with('[') && host.matches(':').count() > 1;
    let url = if bare_v6 {
        format!("https://[{host}]")
    } else {
        format!("https://{host}")
    };
    let moved = bia_pki::client::with_port(&url, port).ok()??;
    let at = moved.strip_prefix("https://")?;
    // without a port an IPv6 address is kept bare
    Some(
        match at.strip_prefix('[').and_then(|v6| v6.strip_suffix(']')) {
            Some(v6) => v6.to_string(),
            None => at.to_string(),
        },
    )
}

fn move_saved(servers: &Path, folder: &Path, port: u16) -> Result<(String, PathBuf), String> {
    let servers = servers.canonicalize().map_err(|e| e.to_string())?;
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    if folder.parent() != Some(servers.as_path()) || port == 0 {
        return Err(format!("{} is not a saved bia", folder.display()));
    }
    let read = |f: &str| {
        std::fs::read_to_string(folder.join(f))
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let old = read(ADDRESS_FILE)
        .or_else(|| folder.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let Some(host) = host_on_port(&old, port) else {
        return Ok((old, folder));
    };
    std::fs::write(folder.join(ADDRESS_FILE), &host).map_err(|e| e.to_string())?;
    // the folder is named after the address, so a later .biaconfig for the new one finds this key;
    // a folder already there is another key: then this one stays where it is
    let safe: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let to = servers.join(safe);
    if to != folder && !to.exists() && std::fs::rename(&folder, &to).is_ok() {
        return Ok((host, to));
    }
    Ok((host, folder))
}

/// bia said, on its own page in this app, that its web app answers on another port from now on:
/// its key here is kept under the new address. Only the port changes, never the host.
#[uniffi::export]
pub fn bia_moved(folder: String, port: u16) -> R<SavedBia> {
    let servers = bia_deploy::app_dir()
        .map(|d| d.join("servers"))
        .ok_or_else(|| failed("no app folder"))?;
    let (_, at) = move_saved(&servers, Path::new(&folder), port).map_err(failed)?;
    // the folder list holds canonical or plain paths alike: match by what the folder is
    saved_bias()
        .into_iter()
        .find(|b| Path::new(&b.folder).canonicalize().ok().as_deref() == Some(at.as_path()))
        .ok_or_else(|| failed("the key was not kept"))
}

#[cfg(test)]
mod moved_tests {
    use super::*;

    #[test]
    fn a_saved_address_follows_the_port() {
        assert_eq!(
            host_on_port("bia.example", 8444).as_deref(),
            Some("bia.example:8444")
        );
        assert_eq!(
            host_on_port("bia.example:8444", 443).as_deref(),
            Some("bia.example")
        );
        assert_eq!(
            host_on_port("2001:db8::1", 8444).as_deref(),
            Some("[2001:db8::1]:8444")
        );
        assert_eq!(
            host_on_port("[2001:db8::1]:8444", 443).as_deref(),
            Some("2001:db8::1")
        );
        assert_eq!(host_on_port("10.0.0.5:8444", 8444), None);
    }

    #[test]
    fn the_key_moves_with_its_address() {
        let servers = std::env::temp_dir().join(format!("bia-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&servers);
        let old = servers.join("203.0.113.7");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("bia-root.p12"), b"key").unwrap();
        let (host, at) = move_saved(&servers, &old, 8444).unwrap();
        assert_eq!(host, "203.0.113.7:8444");
        assert!(
            at.ends_with("203.0.113.7_8444") && !old.exists(),
            "{}",
            at.display()
        );
        assert_eq!(
            std::fs::read_to_string(at.join(ADDRESS_FILE)).unwrap(),
            "203.0.113.7:8444"
        );
        assert_eq!(std::fs::read(at.join("bia-root.p12")).unwrap(), b"key");
        // another key already lives under the next address: this one stays in its folder
        std::fs::create_dir_all(servers.join("203.0.113.7")).unwrap();
        let (host, kept) = move_saved(&servers, &at, 443).unwrap();
        assert_eq!(host, "203.0.113.7");
        assert_eq!(kept, at.canonicalize().unwrap());
        assert_eq!(
            std::fs::read_to_string(kept.join(ADDRESS_FILE)).unwrap(),
            "203.0.113.7"
        );
        // not a saved bia
        assert!(move_saved(&servers, &servers, 8444).is_err());
        let _ = std::fs::remove_dir_all(&servers);
    }
}

/// The password on bia-root.p12.
#[uniffi::export]
pub fn p12_password() -> String {
    remote::trust::P12_PASSWORD.into()
}

/// iOS: a configuration profile with bia's key and its CA. Safari (in the app) opens the URL
/// this returns; iOS then offers the profile in Settings. Served once, from this phone only.
#[uniffi::export]
pub fn serve_profile(folder: String, name: String) -> R<String> {
    let profile = mobileconfig(Path::new(&folder), &name)?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(anyhow::Error::from)?;
    let port = listener.local_addr().map_err(anyhow::Error::from)?.port();
    std::thread::spawn(move || {
        // a few tries: Safari may probe first
        for _ in 0..5 {
            let Ok((mut c, _)) = listener.accept() else {
                return;
            };
            use std::io::{Read, Write};
            let mut buf = [0u8; 4096];
            let _ = c.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-apple-aspen-config\r\nContent-Disposition: attachment; filename=\"bia.mobileconfig\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                profile.len()
            );
            let _ = c
                .write_all(head.as_bytes())
                .and_then(|_| c.write_all(&profile));
        }
    });
    Ok(format!("http://127.0.0.1:{port}/bia.mobileconfig"))
}

fn mobileconfig(folder: &Path, name: &str) -> R<Vec<u8>> {
    use base64::Engine;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let read = |f: &str| -> R<Vec<u8>> {
        std::fs::read(folder.join(f)).map_err(|e| DeployError::Failed {
            reason: format!("{f}: {e}"),
        })
    };
    let p12 = read("bia-root.p12")?;
    let ca_pem = String::from_utf8_lossy(&read("ca.crt")?).to_string();
    let ca_der: String = ca_pem.lines().filter(|l| !l.starts_with("-----")).collect();
    let id = uuid_like(&ca_der);
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadType</key><string>Configuration</string>
  <key>PayloadVersion</key><integer>1</integer>
  <key>PayloadIdentifier</key><string>biadeploy.{id}</string>
  <key>PayloadUUID</key><string>{id}-0000</string>
  <key>PayloadDisplayName</key><string>{name}</string>
  <key>PayloadDescription</key><string>bia's key (root's certificate) and the certificate authority of this bia.</string>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadType</key><string>com.apple.security.root</string>
      <key>PayloadVersion</key><integer>1</integer>
      <key>PayloadIdentifier</key><string>biadeploy.{id}.ca</string>
      <key>PayloadUUID</key><string>{id}-0001</string>
      <key>PayloadDisplayName</key><string>{name} certificate authority</string>
      <key>PayloadContent</key><data>{ca_der}</data>
    </dict>
    <dict>
      <key>PayloadType</key><string>com.apple.security.pkcs12</string>
      <key>PayloadVersion</key><integer>1</integer>
      <key>PayloadIdentifier</key><string>biadeploy.{id}.root</string>
      <key>PayloadUUID</key><string>{id}-0002</string>
      <key>PayloadDisplayName</key><string>{name} root</string>
      <key>Password</key><string>{pw}</string>
      <key>PayloadContent</key><data>{p12}</data>
    </dict>
  </array>
</dict>
</plist>
"#,
        name = esc(name),
        pw = remote::trust::P12_PASSWORD,
        p12 = b64(&p12),
    );
    Ok(xml.into_bytes())
}

/// A stable UUID-shaped id from the CA (the same bia gets the same profile id: a new one
/// replaces the old in Settings).
fn uuid_like(seed: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut a = std::collections::hash_map::DefaultHasher::new();
    seed.hash(&mut a);
    let x = a.finish();
    let mut b = std::collections::hash_map::DefaultHasher::new();
    (seed, x).hash(&mut b);
    let y = b.finish();
    format!(
        "{:08X}-{:04X}-{:04X}-{:04X}",
        (x >> 32) as u32,
        (x >> 16) as u16,
        x as u16,
        (y >> 48) as u16
    )
}

/// Where bia's keys for `host` are kept on this phone.
#[uniffi::export]
pub fn server_folder(host: String) -> R<String> {
    Ok(remote::server_folder(&host)?.display().to_string())
}

// ---- app links: https://ownbia.com/open#ca=<id>&at=<host>,…&go=<path> (bia_mcp::apps) ----

/// A link from a bia, read: which bia (its CA) and which of its pages. `bia` is the one this
/// phone holds the key of, or none: then the person asks bia for a .biaconfig.
#[derive(uniffi::Record, Debug)]
pub struct AppLink {
    pub ca: String,
    /// Where bia said it is (it may not be reachable from here; the saved address is dialled).
    pub at: Vec<String>,
    /// The page on bia, such as /#task/ab12cd34; / is the chat.
    pub path: String,
    pub bia: Option<SavedBia>,
    /// Without a key, the link brings one (`fetch_key`).
    pub can_fetch: bool,
}

fn unpercent(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The CA id the bia puts in its links: the first 16 hex digits of sha256 of its DER.
fn ca_id_of(pem: &str) -> Option<String> {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let body: String = pem
        .lines()
        .skip_while(|l| !l.starts_with("-----BEGIN CERTIFICATE"))
        .skip(1)
        .take_while(|l| !l.starts_with("-----END"))
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(body.trim())
        .ok()?;
    Some(
        Sha256::digest(&der)
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

struct Link {
    ca: String,
    at: Vec<String>,
    go: String,
    token: String,
}

fn read_link(url: &str) -> Option<Link> {
    let url = url.trim();
    let rest = if let Some(r) = url
        .strip_prefix("https://ownbia.com/open")
        .or_else(|| url.strip_prefix("https://www.ownbia.com/open"))
    {
        r.strip_prefix('/').unwrap_or(r)
    } else {
        url.strip_prefix("biadeploy://open")?
            .trim_start_matches('/')
    };
    let params = rest.strip_prefix('#').or_else(|| rest.strip_prefix('?'))?;
    let (mut ca, mut at, mut go, mut token) =
        (String::new(), vec![], "/".to_string(), String::new());
    for kv in params.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let v = unpercent(v)?;
        match k {
            "ca" => ca = v.to_ascii_lowercase(),
            "at" => {
                at = v
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }
            "go" => go = v,
            "t" => token = v,
            _ => {}
        }
    }
    let ca_ok = ca.len() == 32 && ca.bytes().all(|c| c.is_ascii_hexdigit());
    if !(token.len() == 32
        && token
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
    {
        token.clear();
    }
    // addresses only: a host or IP with a port, nothing that changes the request
    at.retain(|a| {
        a.len() <= 100
            && a.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c))
    });
    // a page of this bia only: no other host, scheme or control characters
    let go_ok = go.starts_with('/')
        && !go.starts_with("//")
        && !go.contains('\\')
        && !go.contains("://")
        && !go.chars().any(char::is_control);
    (ca_ok && go_ok).then_some(Link { ca, at, go, token })
}

fn same_host(saved: &str, at: &str) -> bool {
    let norm = |h: &str| h.trim().trim_end_matches(":443").to_ascii_lowercase();
    norm(saved) == norm(at)
}

/// A link from a bia (ownbia.com/open or biadeploy://open), or none if it is not one. The bia
/// is found by its CA among the saved ones; one whose address the link names comes first.
#[uniffi::export]
pub fn app_link(url: String) -> Option<AppLink> {
    let Link { ca, at, go, token } = read_link(&url)?;
    let mut matches: Vec<SavedBia> = saved_bias()
        .into_iter()
        .filter(|b| {
            std::fs::read_to_string(Path::new(&b.folder).join("ca.crt"))
                .ok()
                .and_then(|p| ca_id_of(&p))
                .as_deref()
                == Some(ca.as_str())
        })
        .collect();
    matches.sort_by_key(|b| !at.iter().any(|a| same_host(&b.host, a)));
    let can_fetch = !token.is_empty() && !at.is_empty();
    Some(AppLink {
        ca,
        at,
        path: go,
        bia: matches.into_iter().next(),
        can_fetch,
    })
}

fn https(host: &str) -> String {
    format!("https://{host}")
}

/// Keep the key a link brings: bia's CA is pinned by the link (`ca`) before the link's
/// one-time grant goes out, then bia's new certificate for this phone is kept like an
/// imported .biaconfig. Returns that bia, ready for `app_link` to find.
#[uniffi::export]
pub fn fetch_key(url: String) -> R<SavedBia> {
    use bia_pki::client::{self, ServerTrust};
    bia_pki::install_crypto_provider();
    let link = read_link(&url).ok_or_else(|| failed("this is not a link from a bia"))?;
    if link.token.is_empty() || link.at.is_empty() {
        return Err(failed("this link brings no key"));
    }
    let mut last = String::from("bia did not answer");
    for host in &link.at {
        let base = https(host);
        let ca = match client::request(&base, "GET", "/v1/pki/ca", None, ServerTrust::Any, None) {
            Ok(r) if r.status == 200 => r.text(),
            Ok(r) => {
                last = format!("{host}: HTTP {}", r.status);
                continue;
            }
            Err(e) => {
                last = format!("{host}: {e:#}");
                continue;
            }
        };
        if ca_id_of(&ca).as_deref() != Some(link.ca.as_str()) {
            last = format!("{host} is another bia (its certificate authority is not the link's)");
            continue;
        }
        let folder = remote::server_folder(host)?;
        if std::fs::read(folder.join("bia-root.p12")).is_ok() {
            return Err(failed(format!("this phone already keeps another bia's key for {host}: remove it under Your bias, then open the link again")));
        }
        let r = client::request_raw(
            &base,
            "GET",
            &format!("/v1/pki/link/{}", link.token),
            None,
            ServerTrust::Ca(&ca),
            None,
        )
        .map_err(|e| failed(format!("{host}: {e:#}")))?;
        if r.status != 200 {
            return Err(failed(String::from_utf8_lossy(&r.body).trim().to_string()));
        }
        // it must be a key this app can use, under the password every bia .p12 has
        bia_pki::read_p12(&r.body, bia_pki::P12_PASSWORD)
            .map_err(|e| failed(format!("bia's key: {e:#}")))?;
        std::fs::create_dir_all(&folder).map_err(failed)?;
        std::fs::write(folder.join("bia-root.p12"), &r.body).map_err(failed)?;
        std::fs::write(folder.join("ca.crt"), &ca).map_err(failed)?;
        std::fs::write(folder.join(ADDRESS_FILE), host).map_err(failed)?;
        return saved_bias()
            .into_iter()
            .find(|b| Path::new(&b.folder) == folder)
            .ok_or_else(|| failed("the key was not kept"));
    }
    Err(failed(last))
}

#[cfg(test)]
mod link_tests {
    use super::*;

    const CA: &str = "0123456789abcdef0123456789abcdef";
    const CA_UP: &str = "0123456789ABCDEF0123456789abcdef";

    #[test]
    fn reads_both_forms() {
        let t = "ab".repeat(16);
        let l = read_link(&format!("https://ownbia.com/open#ca={CA_UP}&at=203.0.113.5:8443,%5B2001:db8::1%5D:8443,evil/x&go=/%23task/ab12&t={t}")).unwrap();
        assert_eq!(l.ca, CA);
        assert_eq!(l.at, vec!["203.0.113.5:8443", "[2001:db8::1]:8443"]);
        assert_eq!(l.go, "/#task/ab12");
        assert_eq!(l.token, t);
        let l = read_link(&format!("biadeploy://open?ca={CA}&go=/dl/a%20b&t=short")).unwrap();
        assert!(l.at.is_empty() && l.token.is_empty());
        assert_eq!(l.go, "/dl/a b");
        assert_eq!(
            read_link(&format!("https://ownbia.com/open/#ca={CA}"))
                .unwrap()
                .go,
            "/"
        );
    }

    #[test]
    fn refuses_other_hosts_and_junk() {
        for bad in [
            format!("https://ownbia.com/open#ca={CA}&go=//evil.example/x"),
            format!("https://ownbia.com/open#ca={CA}&go=https://evil.example/"),
            format!("https://ownbia.com/open#ca={CA}&go=x"),
            format!("https://ownbia.com/open#ca={CA}&go=/a%0Ab"),
            "https://ownbia.com/open#ca=0123456789abcdef&go=/".to_string(),
            format!("https://ownbia.com/open#ca={CA}&go=/%zz"),
            format!("https://evil.example/open#ca={CA}"),
            "https://ownbia.com/download".to_string(),
        ] {
            assert!(read_link(&bad).is_none(), "{bad}");
        }
    }

    /// Against a real bia-mcp-web (tests/manual/applink-e2e.py): BIA_TEST_LINK is a link it made,
    /// BIA_DEPLOY_HOME an empty folder. The key comes once, opens the link, and only once.
    #[test]
    #[ignore]
    fn fetch_key_from_a_real_bia() {
        let link = std::env::var("BIA_TEST_LINK").expect("BIA_TEST_LINK");
        let l = app_link(link.clone()).expect("a link");
        assert!(l.bia.is_none() && l.can_fetch, "{l:?}");
        let b = fetch_key(link.clone()).unwrap_or_else(|e| panic!("{e:?}"));
        println!("KEPT {} {}", b.host, b.folder);
        let l = app_link(link.clone()).unwrap();
        assert_eq!(
            l.bia.map(|x| x.folder),
            Some(b.folder.clone()),
            "the link now finds the key"
        );
        std::fs::remove_dir_all(&b.folder).unwrap();
        let again = fetch_key(link).unwrap_err();
        println!("AGAIN {again:?}");
        assert!(format!("{again:?}").contains("already used"), "single use");
    }

    #[test]
    fn port_443_is_the_bare_host() {
        assert!(same_host("203.0.113.5", "203.0.113.5:443"));
        assert!(!same_host("203.0.113.5", "203.0.113.5:8443"));
    }
}

#[cfg(test)]
mod forget_tests {
    use super::remove_saved;

    #[test]
    fn removes_only_a_saved_bias_folder() {
        let root = std::env::temp_dir().join(format!("bia-forget-{}", std::process::id()));
        let servers = root.join("servers");
        let bia = servers.join("203.0.113.7");
        let nested = bia.join("inner");
        let outside = root.join("outside");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(bia.join("bia-root.p12"), b"key").unwrap();
        let other = servers.join("203.0.113.8");
        std::fs::create_dir_all(&other).unwrap();

        assert!(remove_saved(&servers, &servers).is_err());
        assert!(remove_saved(&servers, &outside).is_err());
        assert!(remove_saved(&servers, &nested).is_err());
        assert!(remove_saved(&servers, &servers.join("203.0.113.8/../../outside")).is_err());
        assert!(outside.exists() && nested.exists());

        remove_saved(&servers, &bia).unwrap();
        assert!(!bia.exists());
        assert!(other.exists(), "another bia stays");
        assert!(remove_saved(&servers, &bia).is_err(), "already gone");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
