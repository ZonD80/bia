import SwiftUI

enum Page { case brain, server, keys }
struct IncomingConfig: Identifiable {
    let path: String
    var id: String { path }
}
enum Step { case login, connecting, hostKey, checking, confirm, running, installed }
enum How: String, CaseIterable { case password = "Password", key = "Key", newKey = "New key" }

/// The saved bias first; "Start new bia" opens the wizard: bia's brain, then the server. Every
/// core call runs off the main thread.
@MainActor
final class DeployModel: ObservableObject {
    @Published var page = Page.keys
    /// The bia whose chat is open, over everything else.
    @Published var chat: ChatTarget?

    // ---- brain ----
    @Published var provider = ""
    @Published var apiKey = ""
    @Published var baseUrl = ""
    /// The key is no known provider's: its API's address and the model ID come from the person.
    @Published var customKey = false
    @Published var model = ""
    @Published var ctx: UInt32 = 131_072
    @Published var chatgptJson: String?
    @Published var chatgptEmail: String?
    @Published var models: [CloudModel] = []
    @Published var lang = defaultLang()
    /// bia's name and gender (male, female, neutral); empty: bia asks on its first start.
    @Published var biaName = ""
    @Published var gender = ""
    @Published var busy: String?
    @Published var error: String?
    @Published var hello: String?
    @Published private var wokeFor: String?
    private var keyChecked = ""

    private var brainSig: String { [provider, apiKey, model, baseUrl, chatgptEmail ?? ""].joined(separator: "|") }
    var brainOk: Bool { wokeFor == brainSig }
    /// The demo scenes (debug builds): the brain counts as woken, and the key as checked (no
    /// network: the made-up key is never sent to a provider).
    func markWoken() {
        keyChecked = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        wokeFor = brainSig
    }
    var brain: Brain { Brain(provider: provider, apiKey: apiKey, model: model, baseUrl: baseUrl, ctx: ctx, chatgptJson: chatgptJson) }

    private func message(_ e: Error) -> String {
        switch e as? DeployError {
        case .Failed(let m)?: return m
        case .HostKeyChanged?: return "this server's identity changed"
        case .OtherKeyHere(let host)?: return "another key for \(host) is already on this phone"
        case nil: return e.localizedDescription
        }
    }

    private func work(_ label: String, _ block: @escaping () async throws -> Void) {
        guard busy == nil else { return }
        busy = label
        error = nil
        Task {
            do { try await block() } catch { self.error = message(error) }
            busy = nil
        }
    }

    func keyChanged() {
        let key = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard key != keyChecked else { return }
        if key.count < 20 {
            // too short for any provider's key: another API's (or none yet)
            customKey = !key.isEmpty
            if customKey && !provider.isEmpty { provider = ""; models = [] }
            return
        }
        keyChecked = key
        work("checking the key…") {
            let info = try await Task.detached { try identifyKey(key: key) }.value
            self.customKey = info.provider.isEmpty
            if self.customKey && !self.provider.isEmpty { self.model = "" }
            self.provider = info.provider
            if !self.customKey { self.baseUrl = info.baseUrl }
            self.models = info.models
            if self.model.isEmpty {
                self.model = info.defaultModel
                if let c = info.models.first(where: { $0.id == self.model })?.ctx, c > 0 { self.ctx = c }
            }
        }
    }

    func signInChatGpt() {
        work("finish signing in on the ChatGPT page…") {
            let s = try await Task.detached { try chatgptSignIn() }.value
            dismissSafari()
            self.provider = "chatgpt"
            self.chatgptJson = s.chatgptJson
            self.chatgptEmail = s.email
            self.apiKey = ""
            self.models = s.models
            self.model = s.defaultModel ?? s.models.first?.id ?? ""
            if let c = s.models.first(where: { $0.id == self.model })?.ctx, c > 0 { self.ctx = c }
        }
    }

    func signOutChatGpt() {
        chatgptJson = nil; chatgptEmail = nil; provider = ""; model = ""; models = []
    }

    func wakeBia() {
        work("waking bia…") {
            self.hello = nil
            let b = self.brain
            let g = try await Task.detached { try wake(brain: b) }.value
            if let j = g.chatgptJson { self.chatgptJson = j }
            self.hello = g.hello
            self.wokeFor = self.brainSig
        }
    }

    // ---- server ----
    @Published var land = false
    @Published var secret = landSecret()
    @Published var host = ""
    @Published var user = "root"
    @Published var port = "22"
    @Published var how = How.password
    @Published var password = ""
    @Published var privateKey = ""
    @Published var passphrase = ""
    @Published var generated: SshKey? = savedKeys().first
    @Published var step = Step.login
    @Published var facts: Facts?
    @Published var plan: Plan?
    @Published var changedKey: (known: String, now: String)?
    @Published var progress = ""
    @Published var fraction: Float?
    @Published var keySaved = false
    @Published var rebooting = false
    @Published var done: Done?
    @Published var waited: UInt64 = 0
    @Published var up: Bool?
    @Published var upError: String?
    private var server: Server?

    var cleanHost: String {
        var h = host.trimmingCharacters(in: .whitespaces)
        if h.hasPrefix("ssh://") { h.removeFirst(6) }
        if let at = h.firstIndex(of: "@") { h = String(h[h.index(after: at)...]) }
        return h.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
    }

    private func login() throws -> Login {
        let h = host.trimmingCharacters(in: .whitespaces)
        let u = h.contains("@") ? String(h[..<h.firstIndex(of: "@")!]) : (user.isEmpty ? "root" : user)
        var key = ""
        switch how {
        case .key: key = privateKey
        case .newKey: if let g = generated { key = try readKey(path: g.path) }
        case .password: break
        }
        return Login(host: cleanHost, port: UInt16(port.trimmingCharacters(in: .whitespaces)) ?? 22, user: u,
                     password: how == .password ? password : nil,
                     privateKey: key.isEmpty ? nil : key,
                     passphrase: passphrase.isEmpty ? nil : passphrase)
    }

    private var target: Target {
        let name = String(String(biaName.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) && $0 != "|" && $0 != "·" })
            .trimmingCharacters(in: .whitespaces).prefix(40))
        return Target(host: cleanHost, brain: land ? nil : brain, lang: lang, biaName: name, gender: gender,
                      landSecret: land ? secret.trimmingCharacters(in: .whitespaces) : nil)
    }

    private lazy var listener = Listener(model: self)

    func makeKey() {
        work("making a key…") {
            self.generated = try await Task.detached { try newKey(comment: "bia-deploy") }.value
        }
    }

    func connect(accept: String? = nil) {
        guard busy == nil else { return }
        error = nil
        changedKey = nil
        step = .connecting
        Task {
            do {
                let s = server ?? Server()
                server = s
                let l = try login()
                let t = target
                let lst = listener
                facts = try await Task.detached { try s.connect(login: l, accept: accept) }.value
                step = .checking
                plan = try await Task.detached { try s.plan(target: t, listener: lst) }.value
                step = .confirm
            } catch DeployError.HostKeyChanged(let known, let now) {
                changedKey = (known, now)
                step = .hostKey
            } catch {
                self.error = message(error)
                step = .login
            }
        }
    }

    func back() { step = .login; plan = nil }

    func run() {
        guard let s = server, let p = plan else { return }
        step = .running
        error = nil
        let t = target
        let lst = listener
        let host = cleanHost
        let isLand = land
        UIApplication.shared.isIdleTimerDisabled = true
        Task {
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                let d = try await Task.detached { try s.run(target: t, disk: p.disk, listener: lst) }.value
                if chatgptJson != nil && !isLand { signOutChatGpt() } // the sign-in now belongs to that bia
                done = d
                step = .installed
                saved = savedBias()
                let ca = isLand ? nil : d.caPem
                let w = Waiter(model: self)
                try await Task.detached { try waitUp(host: host, caPem: ca, minutes: 25, listener: w) }.value
                up = true
            } catch {
                if step == .installed { up = false; upError = message(error) } else { self.error = message(error); step = .confirm }
            }
        }
    }

    // ---- bia's keys kept on this phone ----
    @Published var saved: [SavedBia] = savedBias() { didSet { publishKeys() } }

    /// Every saved bia as a .biaconfig in Documents, where Files and any browser's file picker
    /// find it (On My iPhone → bia deploy); files of bias no longer here go.
    func publishKeys() {
        let list = saved.map { ($0.folder, $0.host, $0.name) }
        Task.detached(priority: .utility) {
            let dir = browserKeysDir()
            var keep = Set<String>()
            for (folder, host, name) in list {
                if let k = try? browserKey(folder: folder, host: host, name: name, outDir: dir.path) {
                    keep.insert(URL(fileURLWithPath: k.path).lastPathComponent)
                }
            }
            for f in (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? [] where f.hasSuffix(".biaconfig") && !keep.contains(f) {
                try? FileManager.default.removeItem(at: dir.appendingPathComponent(f))
            }
        }
    }

    func openKeys() {
        saved = savedBias()
        page = .keys
    }

    /// bia said in its chat here that its web app moves to another port: its key is kept under the
    /// new address, and the chat opens there once bia has restarted.
    func chatMoved(_ target: ChatTarget, port: Int) {
        guard (1...65535).contains(port) else { return }
        let folder = target.folder
        Task {
            do {
                let b = try await Task.detached { try biaMoved(folder: folder, port: UInt16(port)) }.value
                saved = savedBias()
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                if chat?.folder == folder { chat = ChatTarget(host: b.host, folder: b.folder) }
            } catch { self.error = message(error) }
        }
    }

    /// This phone's key and address for a bia. bia itself keeps running.
    func forget(folder: String) {
        do { try forgetBia(folder: folder) } catch { self.error = message(error) }
        saved = savedBias()
    }

    // MARK: .biaconfig
    /// A private copy of a file waiting for its password.
    @Published var configFile: IncomingConfig?
    @Published var configProblem: String?
    /// The address that already has another key: asks before replacing it.
    @Published var configOtherKey: String?
    @Published var configBusy = false

    /// A file opened from elsewhere or picked: copied in, since the original may vanish.
    func offerConfig(_ url: URL) {
        error = nil
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let fm = FileManager.default
        let dest = fm.temporaryDirectory.appendingPathComponent("incoming-\(UUID().uuidString).biaconfig")
        do {
            let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard size <= 1024 * 1024 else { throw CocoaError(.fileReadTooLarge) }
            try fm.copyItem(at: url, to: dest)
        } catch {
            self.error = "this file could not be read: \(error.localizedDescription)"
            return
        }
        // the system's copy in Documents/Inbox holds a key: not left behind
        if url.path.contains("/Inbox/") { try? fm.removeItem(at: url) }
        guard isBiaconfig(path: dest.path) else {
            try? fm.removeItem(at: dest)
            self.error = "this is not a .biaconfig file"
            return
        }
        closeConfig()
        let incoming = IncomingConfig(path: dest.path)
        if noKey != nil {
            noKey = nil // waitingLink stays: the link opens once this key is in
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { self.configFile = incoming }
        } else if chat != nil {
            // a sheet cannot open while the chat's cover is closing
            chat = nil
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { self.configFile = incoming }
        } else {
            configFile = incoming
        }
    }

    // MARK: links from bia (ownbia.com/open#…, biadeploy://open?…)
    /// A link whose bia has no key on this phone: the person is asked to get a .biaconfig.
    @Published var noKey: AppLink?
    /// That link, opened by itself once a .biaconfig for its bia is imported.
    private var waitingLink: String?

    /// A link from a bia opens its page in the chat; without that bia's key it brings one, or
    /// the person is asked for a .biaconfig. False if it is not a link from a bia.
    @discardableResult
    func openLink(_ url: URL, fetched: Bool = false) -> Bool {
        guard let link = appLink(url: url.absoluteString) else { return false }
        error = nil
        keyProblem = nil
        saved = savedBias()
        let show: () -> Void
        if let b = link.bia {
            waitingLink = nil
            noKey = nil
            let target = ChatTarget(host: b.host, folder: b.folder, path: link.path)
            show = { self.chat = target }
        } else if link.canFetch && !fetched {
            let w = url.absoluteString
            show = { self.bringKey(w, link: link) }
        } else {
            waitingLink = url.absoluteString
            show = { self.noKey = link }
        }
        if chat != nil || configFile != nil {
            // a cover or sheet cannot open while another one is closing
            chat = nil
            if configFile != nil { closeConfig() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.7, execute: show)
        } else {
            show()
        }
        return true
    }

    func closeNoKey() {
        noKey = nil
        waitingLink = nil
        keyProblem = nil
    }

    /// Why the key a link brings could not be kept (shown on the no-key sheet).
    @Published var keyProblem: String?

    /// The link brings a key: kept here, then the link opens. On failure the no-key sheet says why.
    private func bringKey(_ w: String, link: AppLink) {
        guard let u = URL(string: w), !gettingKey else { return }
        gettingKey = true
        Task {
            defer { gettingKey = false }
            do {
                _ = try await Task.detached { try fetchKey(url: w) }.value
                saved = savedBias()
                openLink(u, fetched: true)
            } catch {
                keyProblem = message(error)
                waitingLink = w
                noKey = link
            }
        }
    }

    /// A link's key is being fetched (shown over everything).
    @Published var gettingKey = false

    func closeConfig() {
        if let f = configFile { try? FileManager.default.removeItem(atPath: f.path) }
        configFile = nil
        configProblem = nil
        configOtherKey = nil
    }

    func importConfig(password: String, replace: Bool = false) {
        guard let file = configFile, !configBusy else { return }
        configBusy = true
        configProblem = nil
        Task {
            defer { configBusy = false }
            do {
                let b = try await Task.detached { try biaconfigImport(path: file.path, password: password, replace: replace) }.value
                closeConfig()
                openKeys()
                // the link that asked for this key opens now, if the key is its bia's; otherwise
                // this bia's chat does (after the sheet has closed: a cover cannot open before)
                if let w = waitingLink, let u = URL(string: w), appLink(url: w)?.bia != nil {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { self.openLink(u) }
                } else {
                    let target = ChatTarget(host: b.host, folder: b.folder)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) {
                        if self.configFile == nil && self.noKey == nil { self.chat = target }
                    }
                }
            } catch DeployError.OtherKeyHere(let host) {
                configOtherKey = host
            } catch {
                configProblem = message(error)
            }
        }
    }

    func again() {
        step = .login; plan = nil; facts = nil; done = nil; up = nil; upError = nil
        keySaved = false; rebooting = false; progress = ""; fraction = nil
        secret = landSecret()
    }
}

/// The takeover's reports, back on the main thread.
final class Listener: RunListener, @unchecked Sendable {
    weak var model: DeployModel?
    init(model: DeployModel) { self.model = model }
    func step(text: String, fraction: Float?, detail: String) {
        Task { @MainActor in
            model?.progress = detail.isEmpty ? text : "\(text) — \(detail)"
            model?.fraction = fraction
        }
    }
    func line(text: String) {}
    func certificate(path: String) { Task { @MainActor in model?.keySaved = true } }
    func rebooting() { Task { @MainActor in model?.rebooting = true } }
}

final class Waiter: WaitListener, @unchecked Sendable {
    weak var model: DeployModel?
    init(model: DeployModel) { self.model = model }
    func waited(seconds: UInt64) { Task { @MainActor in model?.waited = seconds } }
}

/// The phone's locale as one of the language list's entries (BCP 47, es-ES): the exact tag,
/// else the language without a region, else its usual country variant, else English.
func defaultLang() -> String {
    let all = languages().map(\.code)
    let base = Locale.current.language.languageCode?.identifier ?? "en"
    let tag = Locale.current.region.map { "\(base)-\($0.identifier)" } ?? base
    return all.first { $0 == tag } ?? all.first { $0 == base }
        ?? all.first { $0.hasPrefix(base + "-") } ?? all.first ?? "en-US"
}
