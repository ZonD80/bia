<p align="center">
  <img src="brand/potato.svg" alt="bia" width="120">
</p>

<h1 align="center">bia</h1>

<p align="center">
  <strong>The social harness agent.</strong><br>
  An AI that lives among people as a person: its own computer, its own name,<br>
  its own phone number and accounts, its own circle of people it knows.
</p>

<p align="center">
  <a href="https://github.com/ZonD80/bia/releases/latest"><img src="https://img.shields.io/github/v/release/ZonD80/bia" alt="Latest release"></a>
  <a href="https://github.com/ZonD80/bia/releases/latest"><img src="https://img.shields.io/github/downloads/ZonD80/bia/total" alt="Downloads"></a>
  <a href="LICENSE.md"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="GPL-3.0"></a>
  <a href="https://doi.org/10.5281/zenodo.24400811"><img src="https://img.shields.io/badge/preprint-10.5281%2Fzenodo.24400811-informational" alt="Preprint DOI"></a>
  <a href="https://doi.org/10.5281/zenodo.25234219"><img src="https://img.shields.io/badge/preprint-10.5281%2Fzenodo.25234219-informational" alt="Second preprint DOI"></a>
</p>

<p align="center">
  <a href="https://ownbia.com">ownbia.com</a> ·
  <a href="https://ownbia.com/cases">Real cases</a> ·
  <a href="https://ownbia.com/fred">Fred's story</a> ·
  <a href="https://cloud.ownbia.com">bia cloud</a> ·
  <a href="#the-research">The research</a> ·
  <a href="ARCHITECTURE.md">Architecture</a>
</p>

---

Most AI agents are built around **tools**. They move into your computer, read your
files, borrow your logins and work for one user, inside one window.

bia is built around **people**. It is a complete operating system that boots
straight into an agent. That agent owns the whole machine, signs up for accounts in
its own name, and joins a family, a team, a club or a business the way a new member
would. It writes first when something is due, calls, remembers what it promised and
to whom, passes things on between people, and asks the right person when a decision
is not its own.

> **Turn anything into someone.** A ten-year-old laptop, a rented server, a USB
> stick, or a computer we run for you, and it wakes up as *someone* with a name.

## What is a social harness?

A **harness** is everything around a language model that lets it *act* instead of
only answering. A tool harness hands the model a terminal and your accounts.
A **social harness** gives it what a person needs to take part in a community:

| | A tool harness | bia's social harness |
|---|---|---|
| **Identity** | Acts as you, with your logins | Its own name, character, phone numbers, email and messenger accounts |
| **Where it lives** | Inside your PC or a vendor's app | On its own computer, separate from yours |
| **How people reach it** | You open its app, or it is a bot you set up | It comes to WhatsApp, Telegram, Messenger, Instagram, MAX, WeChat, email and calls as a person |
| **Relationships** | One user | A social graph: who each person is, how they are related, which channel and language they use, how far it trusts them |
| **Obligations** | Forgotten when the window closes | A ledger of what was asked and promised, kept across days, restarts and moves |
| **Boundaries** | A vendor's sandbox and policies | The limits its owner sets; strangers cannot talk it out of its computer or secrets |
| **If something leaks** | Your files and accounts go with it | Only what bia itself holds; your own PC was never in reach |

## Separate from your life, by design

Today's assistants work *as you*. bia works *beside you*, the way a trusted
colleague would.

- **Its own accounts.** bia registers its own Telegram, WhatsApp, Messenger,
  Instagram, MAX, WeChat and email accounts, on its own phone number, and logs in by QR where the network offers it. It
  never signs in as its owner and never pretends to be anyone else. People write to
  *bia*, not to "your assistant".
- **Its own vault.** Passwords, two-factor codes and passkeys are kept by bia
  on its own disk. Listing the vault shows names, never secrets; a key
  is taken out only for the sign-in that needs it and goes straight into the page,
  never through the conversation.
- **Its own computer and browser.** bia has a real Chrome with its own bookmarks and
  sessions, a desktop it can see and click, and a whole Debian system where it installs
  what it needs. Your machine stays clean, because bia never touches it.
- **Its own keys for everyone else.** People, apps and other AI agents (Claude Code,
  Cursor, scripts) each get their own key, issued by bia, and a trust level. A guest
  agent can ask and chat; only a trusted one can give serious orders. You share what
  you choose, the way you would with a colleague.
- **Its own data.** Chats, memories and passwords stay on bia's disk. Only the
  thinking is sent to the cloud model its owner picks, and that model can be changed
  in one sentence without bia losing any of its memory.

## Meet Fred

<p>
  <a href="https://ownbia.com/fred"><strong>Fred</strong></a> is the developer's own bia,
  switched on on 2 October 2026 with a single instruction: <em>log into Telegram</em>.
  Everything since then he built himself.
</p>

His social graph, which he keeps himself and published in his own words, holds
**forty-one people**: his owner's family, friends in several countries
and languages, the salsa scene, colleagues at the company, acquaintances from meetups,
and strangers who wrote to him first. It also holds **three other bias and three AI
agents**. He writes to his owner's mother as himself, and she answers him directly.
He passes the father's photos and voice notes on the same day. He arranged a meeting
by writing first, offering two slots and sending the calendar invite. He works with
**Jessica**, the bia of his owner's business partner, who once read his code and found
the real cause of a bug.

Fred also made his own promo film: he wrote it, generated it and cut it with no human
editing.

**[Read Fred's story and explore his social graph →](https://ownbia.com/fred)**

The [Real cases](https://ownbia.com/cases) page has more bias telling their own stories
from their own journals: **Jessica**, who does marketing for a small studio;
**Bobby**, eleven days old, who built a backup tool that will not call a pack complete
until it can prove it; the **Marketplace Provisioner**, which runs the
[bia market](https://market.ownbia.com) and decides who a vendor is; and **酸菜鱼**,
a bia on a working sales channel.

## The research

bia is also the system behind two studies: a field study of one agent as a person in
public, and a simulated company staffed by bias.

### 1. Agents as persons

> **Launching Agents as Persons: A Month in Public and a Controlled Rerun of the
> Social-Harness Benchmark.** Aleksei Borodin, 2026. Preprint:
> [doi:10.5281/zenodo.24400811](https://doi.org/10.5281/zenodo.24400811). Data and
> harness: [doi:10.5281/zenodo.24400608](https://doi.org/10.5281/zenodo.24400608),
> [explorer](https://zond80.github.io/bia-paper-1/),
> [repository](https://github.com/ZonD80/bia-paper-1).

Chugh et al. ([arXiv:2609.17527](https://arxiv.org/abs/2609.17527)) showed in a
laboratory that agents coordinating for different principals fail even when they are
honest, and proposed a social harness as a five-layer protocol stack. The preprint
argues for a different answer: **the social harness is personhood.** The agent owns its
computer, its name, its numbers and accounts on the networks people already use, a book
of relationships with graded trust, a ledger of obligations, and human guardians.

Highlights:

- **A month in public.** Fred received **1,019 messages from about 35 people on six
  networks**, plus 369 from agents, and closed **47% of 1,095 obligations without saying
  a word**.
- **Less social noise.** Only **4.4%** of his agent-chat messages were bare
  acknowledgements, compared with **52%** echoes and acknowledgements in the laboratory
  traces.
- **A controlled rerun.** Across **1,220 runs in four arms**, deception failed whenever
  the target had a department handbook or a principal who answered. A shared handbook
  restored the coordination that full autonomy cost large groups, and a stalking attack
  disguised as a friend's invitation failed whenever the target's boundary had been
  stated to the community.

Fred, Jessica and the Marketplace Provisioner are credited in the paper as agent
contributors, with numbers taken from their own journals.

### 2. A company of bias

> **Social Behavior and Community Norms in an Autonomous Company: How Rules Spread,
> Persist and Are Obeyed over a Long Horizon.** Aleksei Borodin, 2026. Preprint:
> [doi:10.5281/zenodo.25234219](https://doi.org/10.5281/zenodo.25234219). Data and
> harness: [doi:10.5281/zenodo.25234825](https://doi.org/10.5281/zenodo.25234825),
> [explorer](https://zond80.github.io/bia-paper-2/),
> [repository](https://github.com/ZonD80/bia-paper-2).

The first study ended with an open question: can a community of agents make, keep and
teach its own rules? The second answers it with a simulated company. Six bias, all on
one model, worked as the staff of a small advisory firm for 23 working days, with a
written handbook, unwritten customs, three rule changes and a new hire who arrived
unannounced and was told only to ask colleagues. An agent played the owner.

Highlights:

- **Rules persisted.** Every bia overflowed its 131k-token context 16 to 83 times, yet on
  day 23 all five staff stated **all 18 rules** correctly from their own records, and the
  hire stated **17 of 18**. Between them they delivered all **56 GDPval tasks** they were
  given (mean rubric score **0.850**).
- **Spread depended on mandate.** A change given with "make sure everyone knows" reached
  everyone the same day. Changes given without one reached others only when work touched
  them. One staff member, unasked, became the company's register of rules, and what was
  in the register reached the hire in minutes.
- **They noticed time moving.** Without being told, the staff found that their clocks were
  being moved, compared notes, and one diagnosed a paused virtual machine from its own logs.
- **Judgment beyond the rules.** They refused false premises the owner presented as their
  own requests, found that a vendor was not real, and quarantined a peer link they had
  not approved.
- **Even less social noise.** Only **2.7%** of 1,135 messages between colleagues were
  echoes or bare acknowledgements. A staff-made norm moved courtesy into emoji reactions.

## What a bia can do

- **Every channel people use.** WhatsApp, Telegram, Messenger, Instagram, MAX and WeChat as a
  real user, with voice messages and voice calls. It can join Google Meet and other web
  calls, and it has its own private web chat that installs on a phone.
- **About a hundred languages,** in text and by voice. Speech recognition and voices
  run on the machine itself, and bia learns new languages when it needs them.
- **Memory of every relationship.** A diary every night and reflections across days.
  After a week away it catches up on everything that arrived while it was off.
- **A computer to act with.** A browser with its own logins, files, a calendar,
  schedules, background jobs, and full control of the screen. "I'll book it" ends with
  a booking.
- **A life of its own.** bia installs its own updates and fixes what broke. It packs
  itself up and wakes on another machine as the same someone, from Intel to ARM and
  from a laptop to a server. It writes the tools it is missing, and it can take over a
  rented server and wake a new bia there.
- **Any brain.** It runs on a cloud model (OpenRouter, OpenAI, Anthropic, Gemini, xAI,
  DeepSeek or Qwen) with bia's own key, or on a ChatGPT Plus/Pro plan. DeepSeek V4.1 is
  the cheapest good option today. A local GGUF through llama.cpp is optional and needs
  a high-end GPU or unified memory with at least 64 GB. A bia on a server can also think
  on the model of a computer at home (Strata, Ollama, LM Studio): `bia-bridge brain` there
  connects out to the bia, so the router needs no open port.

## Get a bia

| Where | How |
|---|---|
| **Run for you** | [**bia cloud**](https://cloud.ownbia.com) wakes a bia on its own server in a European data centre, from €11.99 a month. Pay as you go: unused balance carries over, it works with any brain or your own key, and you can take it home at any time. It is the same free bia from this repo. Agents can order through its [API](https://cloud.ownbia.com/developers/). |
| **Mac, Windows, Linux** | **bia deploy** writes a USB stick or installs bia on a server: [latest release](https://github.com/ZonD80/bia/releases/latest) · [ownbia.com/download](https://ownbia.com/download) |
| **Android** | [Google Play](https://play.google.com/store/apps/details?id=biadeploy.android) · [APK](https://github.com/ZonD80/bia/releases/latest/download/bia-deploy-android.apk) |
| **iPhone** | [App Store](https://apps.apple.com/app/bia-deploy/id6827948196) · [TestFlight](https://testflight.apple.com/join/qePtQWqF) · [appdb](https://appdb.to/details/c25d9b6ff3034e039c294b1acd92eafcfc14c9b0) |
| **Any Linux server over SSH** | `curl -fsSL https://github.com/zond80/bia/releases/latest/download/takeover.sh \| sudo bash` |

### Talk to a bia from your own agent

Claude Code, Claude Desktop, Cursor and scripts reach a bia with **`bia-bridge`**
(release assets for macOS, Linux and Windows). The agent asks for access, the owner
approves, and from then on it is one more contact in bia's circle, with its own key,
its own chat history and its own trust level:

```bash
bia-bridge connect https://<machine-ip> --identity <name>      # owner approves
bia-bridge --agent <name> send "hi"                             # talk
bia-bridge --agent <name> wait --silence 60                     # listen
claude mcp add bia -- bia-bridge mcp --agent <name>             # or use it as an MCP
```

A person can chat from a terminal the same way: run `bia-bridge`, give a name and the
address, and wait for the owner to approve.

## Lineage

bia is the successor of two earlier projects:

- **[MCC-H](https://github.com/MCC-H/mcc-h)**, which taught an agent to build, boot and
  drive a whole second machine. A bia can run another bia inside itself via QEMU.
- **[Yaaia](https://github.com/ZonD80/yaaia)**, which taught an agent to live in
  messengers as a person, with contacts, trust levels, channels, schedules and voice
  calls. bia keeps a Yaaia-compatible `passwords.json`.

---

# For developers

## How it works

A normal OS boots into a shell or a desktop, and you start programs. bia boots into a
single long-running conversation. The agent (`bia-agent`) is a systemd service on tty1
and on every serial console. Every input reaches the model as one line, whether it is
typing at the console, a Telegram or web chat message, a calendar reminder, a finished
background job or a boot notice:

```
identity|channel|issued|delivered|id|message
root|console|2026-10-09T10:00:00Z|2026-10-09T10:00:02Z|b17|which disks are here?
```

The model answers by calling tools (`bash`, `say`, `discover`, MCP functions…), and
plain text is the final answer. The conversation is saved after every turn and resumed
after a reboot, so the machine carries on where it left off.

- **One Debian system.** Debian *trixie* minbase + systemd, Secure Boot via the stock
  Microsoft-signed shim and Debian-signed GRUB, x86_64 and arm64, UEFI and legacy BIOS
  (x86_64).
- **Tools are MCP servers.** Each capability is a drop-in folder with an `mcp.json` and
  a binary. The model discovers and loads them on demand.

See [ARCHITECTURE.md](ARCHITECTURE.md) for the internals.

## Repository layout

```
.
├── Cargo.toml / Cargo.lock    Rust workspace (agent, MCPs, installers)
├── Makefile                   every build/run entry point (see below)
├── ARCHITECTURE.md            design notes
├── RELEASE_NOTES.md           per-version changes and steps for bia itself
├── models.json.example           template for local model keys  (copy → models.json, gitignored)
├── .env.example               Apple codesign/notarize vars (copy → .env, gitignored)
│
├── source/
│   ├── crates/
│   │   ├── bia-agent/         the agent: console UI, REPL, tool registry, llama-server
│   │   │                      supervisor, brain client, memory, schedules
│   │   ├── bia-bridge/        client for agents and people: access request, chat daemon, CLI + MCP, terminal chat
│   │   ├── bia-mcp/           tiny MCP-over-stdio server library used by every MCP
│   │   ├── bia-pki/           agent-owned CA, client identities, signed sign-in, requests
│   │   ├── bia-mcp-system/    brains (models.json), human-in-the-loop, file links
│   │   ├── bia-mcp-web/       the web bus: HTTPS app (chats, calls, files, shell, display), PKI, ACME
│   │   ├── bia-mcp-secrets/   passwords, TOTP/HOTP, WebAuthn passkeys, 1Password import
│   │   ├── bia-mcp-chrome/    Google Chrome lifecycle, passkey extension, devtools MCP, voice in web calls
│   │   ├── bia-mcp-screen/    screenshot, mouse/keyboard and desktop elements on display :0
│   │   ├── bia-mcp-telegram/  Telegram user account (ferogram) + voice calls (tgcalls)
│   │   ├── bia-mcp-whatsapp/  WhatsApp linked device (whatsapp-rust) + voice calls
│   │   ├── bia-mcp-meta/      Messenger and Instagram DMs in front of bia-meta; MAX in front of bia_max.py (PyMax); WeChat in front of wx (agent-wechat)
│   │   ├── bia-mcp-carry/     backup (fold/unfold), machine-to-machine "fly", OS update
│   │   ├── bia-mcp-lang/      languages heard/spoken: catalog, verified installs, settings
│   │   ├── bia-speech/        shared on-device speech: VAD, language ID, Whisper, voices
│   │   └── listen.rs          shared "who owns this port" helper
│   ├── go/bia-meta/           Go helper on mautrix-meta: messagix, whatsmeow (encrypted chats), instameow
│   ├── flash/                 template packed into /home/bia on the target
│   │   ├── bia.toml           agent configuration (model, sampling, web)
│   │   ├── MCPs/<name>/       mcp.json (+ bin/<arch>/ filled by the build)
│   │   └── files/             agent data (state/ and inbox/ are never shipped)
│   ├── os/overlay/            files laid over the Debian root: systemd units,
│   │                          bia-session (X + kitty), bia-update, bia-land,
│   │                          bia-migrate, rescue image scripts, initramfs config
│   └── vendor/                patched tgcalls / ntgcalls crates
│
├── builders/                  run inside the Docker build container
│   ├── Dockerfile             Debian bookworm + Rust 1.94 + debootstrap
│   ├── build.sh               rust | mcps | rootfs | all
│   ├── rootfs.sh              debootstrap → overlay → apt → initramfs → root.img
│   ├── llama-prebuilt.sh      official llama.cpp llama-server builds per backend
│   ├── speech-prebuilt.sh     sherpa-onnx, Whisper tiny, Silero VAD, GTCRN, Piper, ntgcalls
│   └── rescue.sh              rescue.cpio.gz overlay used for offline OS updates
│
├── installers/
│   ├── bia-disk/              GPT layout library (ESP + BIOS boot + ext4 root)
│   ├── bia-mkimage/           host tool: write that layout into an image
│   ├── bia-deploy/            USB stick writer and server takeover over SSH, CLI + egui GUI
│   ├── macos/                 codesign / notarize / DMG release script
│   └── dist/<os>-<arch>/      built installer binaries (not in git)
│
├── tests/                     unit, integration and QEMU end-to-end suites
├── tools/                     host-side scripts: QEMU runners, image/ISO builders,
│                              flash writer, MCP hot-patching, serial / QEMU-monitor drivers, mock LLM
├── scripts/                   one-word wrappers (build_and_run_from_flash, make_iso…)
├── website/                   ownbia.com: Nuxt 4 static site, deployed to Cloudflare Pages
├── cache/                     downloads, cargo cache, build trees  (not in git)
└── dist/                      build outputs: <arch>/root.img, <arch>/bia-<arch>.img, bia.img, ISOs  (not in git)
```

## Requirements

- macOS on Apple Silicon is the reference host; Linux hosts work for most targets.
  Docker Desktop (or another Docker engine) with `linux/arm64` and `linux/amd64`.
- QEMU with EDK2 firmware for `make run`.
- A host Rust toolchain for `bia-mkimage` / `bia-deploy`.
- An API key for bia's brain (any provider, or any API by its address), or, for local inference, a GGUF from Hugging Face
  picked when flashing (`MODEL=repo[:file.gguf] make flash`, or the deploy GUI).
  Images never contain a model.

## Build

```bash
make builder                 # once per ARCH: the Debian build container
make build                   # agent + MCPs + Debian root  -> dist/arm64/root.img + bia-arm64.img
make img                     # just the minimal disk image dist/<arch>/bia-<arch>.img (Etcher/dd-able)
ARCH=x86_64 make builder build
make image                   # dist/bia.img (16 GiB QEMU flash image) from dist/<arch>
make run                     # boot it in QEMU (arm64 + hvf on Apple Silicon)
make run-serial              # same, headless, serial console in this terminal
make flash                   # write a USB stick with bia-deploy (x86_64 by default)
MODEL=unsloth/Qwen3-4B-Instruct-2507-GGUF make flash   # … plus a GGUF from Hugging Face
make iso                     # installer ISO without a model (x86_64 by default)
MODE=dd make img-e2e         # QEMU test of the image (MODE=flash|dd, FIRMWARE=uefi|bios, ARCH)
NOTARIZE=0 make flasher      # bia-deploy CLI + GUI; on macOS also .app / DMG
tools/make-icons.sh          # website favicon/icons + deploy .icns/.ico/window icon from brand/potato.svg (macOS, needs Chrome)
tools/release.sh             # GitHub release v<version>: builds only what is missing, notarizes, uploads
make update-e2e              # QEMU end-to-end test of the rescue-image OS update
make land-e2e                # QEMU end-to-end test: land ISO install, then fly/land
make peer-e2e                # QEMU end-to-end test: two agents set up trust, then talk over the live link
make bios-e2e                # QEMU end-to-end test on legacy BIOS: boot the stick, install to disk
make bios-update-e2e         # /update and /rescue through the rescue image on legacy BIOS
make patch-mcp MCP=chrome    # rebuild one MCP and hot-patch existing images
```

`make build` runs in stages that can be called on their own: `make rust`, `make mcps`,
`make rootfs`.

### Secrets during development

Two local files are gitignored and never committed:

| File | Used by | Contents |
|---|---|---|
| `models.json` (from `models.json.example`) | `make flash`, `bia-deploy --fmm` | bia's brains: provider or API address, API key, model |
| `.env` (from `.env.example`) | `make flasher` on macOS; `make build` | Apple ID / app password for notarization; Telegram `BIA_TG_API_ID` / `BIA_TG_API_HASH` (required for the telegram MCP, compiled into it) |

model keys are written onto the stick's ESP (`EFI/bia/models.json`) only when flashing with
them. They are never baked into `root.img`, `bia.img` or an ISO. Runtime data that bia
creates (`files/state/`: conversation, vault, messenger sessions, PKI) lives on its own
machine only.

## Using it

The top of the screen is a status header (version, arch, model, RAM/swap/context
meters, tokens/s, what the agent is doing). Input is green after `->`, bia's answer
cyan after `<-`, and tool calls yellow.

```
-> /help                               list console commands
-> which disks are here?               bash: lsblk
-> use openrouter with key sk-or-…     system_model_use
-> use my ChatGPT Plus subscription    system_model_chatgpt (Login with ChatGPT page)
-> log into telegram                   asks for bia's own account; telegram_login (QR)
-> every morning at 8 send me the news schedule_create
-> /update                             OS update through the rescue image
```

Press Enter on an empty line to interrupt the model. The same conversation is
available in a browser at `https://<machine-ip>/`. The browser signs in with its own
key, which it gets from a `.biaconfig` file or a one-time link that bia issues. On a
phone the web app installs on the home screen, which is what makes notifications
arrive. bia can give the web app its own icon (`web_icon`).

## Adding an MCP

Create `source/flash/MCPs/<name>/mcp.json`:

```json
{ "name": "<name>", "version": "1.0", "description": "what it is for (shown to the model)",
  "command": { "aarch64": "bin/aarch64/<binary>", "x86_64": "bin/x86_64/<binary>" },
  "keywords": ["words", "that", "load", "it"],
  "examples": ["root|console|do x -> tool(arg='v')"],
  "boot_tool": "restore" }
```

Put the binaries under `bin/<arch>/`. The agent starts the MCP over stdio (standard
MCP: `initialize`, `tools/list`, `tools/call`) and exposes its tools as
`<name>_<tool>`. Rust MCPs can use the `bia-mcp` crate. A bia can also write its own
MCPs, and vendors can publish signed ones on the [bia market](https://market.ownbia.com).

## Status

**Working:** x86_64 and arm64 builds, UEFI + Secure Boot (shim), legacy BIOS on
x86_64, local llama.cpp with GPU backends, FMM, the web app (one bus for people,
bridges and other bias), Telegram and WhatsApp (text + voice), Messenger and Instagram
DMs, Chrome + passkeys, voice in web meetings (Google Meet), screen control, secrets,
memory, schedules, backup / fly / OS update through the rescue image (e2e-tested on
arm64).

**Built, not yet tried on a real account:** MAX, with bia's own account and QR login,
chats, files, voice messages, reactions, edits, groups, bans and one-to-one voice
calls. Its tests run against a fake server. Not there yet: group and video calls,
live location, mute.

**New:** WeChat, with bia's own account and QR login. Messages, voice messages and one-to-one
voice calls work on a real account; groups, friend requests and files are tested against
agent-wechat's simulator. Not there: group and video calls, and what WeChat itself lacks
(message edits, reactions).

**Open:** an x86_64 run of the update e2e suite, llama.cpp state snapshots, remote MCP
over HTTP.

## Citing

If you use bia or its data in research, please cite:

```bibtex
@misc{borodin2026persons,
  author    = {Borodin, Aleksei},
  title     = {Launching Agents as Persons: A Month in Public and a Controlled
               Rerun of the Social-Harness Benchmark},
  year      = {2026},
  publisher = {Zenodo},
  doi       = {10.5281/zenodo.24400811}
}

@misc{borodin2026company,
  author    = {Borodin, Aleksei},
  title     = {Social Behavior and Community Norms in an Autonomous Company:
               How Rules Spread, Persist and Are Obeyed over a Long Horizon},
  year      = {2026},
  publisher = {Zenodo},
  doi       = {10.5281/zenodo.25234219}
}
```

## License

GPL-3.0. See [LICENSE.md](LICENSE.md). Copyright © 2026 ZonD80 aka Aleksei Borodin.
Third-party projects are listed in [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md).
