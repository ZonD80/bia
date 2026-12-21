"""End-to-end without a WeChat account: bia-mcp-wechat over stdio with its real helper, in front of
agent-wechat's own simulator (the real daemon code and API, synthetic people behind it). Calls are
in wechat-calls-e2e.py.

This checks bia's side against agent-wechat. It says nothing about WeChat's servers. The simulator
cannot recall messages or look people up, so those only have their answers shown.

The bridge starts the daemon itself, through a stand-in for `wx serve`. As root (in docker) the files
belong to another user, as on a bia: the daemon takes only files of the user it runs as.

  python3 -I tests/integration/wechat-mcp-e2e.py <bia-mcp-wechat> <wx-dev>
"""
import json, os, struct, subprocess, sys, time, urllib.request, zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from wechat_e2e import Mcp, check, done, root, text_of, wait_for  # noqa: E402

wx_dev = os.path.abspath(sys.argv[2])


# the files' owner on a bia is not the root the MCPs run as
uid = 1000 if os.geteuid() == 0 else os.geteuid()
files = os.path.join(root, "files")
state = os.path.join(files, "wechat", "hub")
os.makedirs(state, 0o700)
if os.geteuid() == 0:
    os.chmod(root, 0o755)
    for d in (files, os.path.dirname(state), state):
        os.chown(d, uid, uid)

# --- the daemon with synthetic people behind it ---
as_user = {"user": uid, "group": uid, "extra_groups": []} if os.geteuid() == 0 else {}
up = subprocess.Popen([wx_dev, "upstream", "--data-dir", state], stdout=subprocess.PIPE, stderr=open(os.path.join(root, "upstream.err"), "a"), text=True, **as_user)
upr = json.loads(up.stdout.readline())
ctl_token = open(upr["controlTokenFile"]).read().strip()

# `wx serve` as bia calls it, answered by the simulator's daemon
wx = os.path.join(root, "wx")
open(wx, "w").write(f"""#!/usr/bin/env python3
import json, os, shutil, signal, subprocess, sys
data = sys.argv[sys.argv.index("--data-dir") + 1]
assert sys.argv[1] == "serve" and "--exit-with-parent" in sys.argv
p = subprocess.Popen([{wx_dev!r}, "hub", "--data-dir", data, "--upstream", {upr['upstream']!r}], stdout=subprocess.PIPE, text=True)
signal.signal(signal.SIGTERM, lambda *_: p.terminate())
r = json.loads(p.stdout.readline())
shutil.copyfile(r["tokenFile"], os.path.join(data, "api-token"))
os.chmod(os.path.join(data, "api-token"), 0o600)
json.dump([r["endpoint"], os.geteuid()], open(os.path.join(data, "endpoint.json"), "w"))
print(json.dumps(dict(state="ready", listen=r["endpoint"].split("//")[1])), file=sys.stderr, flush=True)
sys.exit(p.wait())
""")
os.chmod(wx, 0o755)


def http(url, token, body=None):
    r = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(), headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
    with urllib.request.urlopen(r, timeout=20) as x:
        return json.loads(x.read())


def ctl(op, **kw):
    return http(f"http://{upr['upstream']}/control", ctl_token, {"op": op, "account": "bia", **kw})


def api(path):
    endpoint = json.load(open(os.path.join(state, "endpoint.json")))[0]
    return http(f"{endpoint}/v1/accounts/bia/{path}", open(os.path.join(state, "api-token")).read().strip())


def strangers():
    """Files in the daemon's folder that are not its user's."""
    return [os.path.join(d, n) for d, ds, fs in os.walk(state) for n in ds + fs if os.lstat(os.path.join(d, n)).st_uid != uid]


def last(chat, n=1):
    return api(f"threads/{urllib.request.quote(chat)}/messages?limit={n}")["items"]


def png(path):
    w = h = 32
    raw = b"".join(b"\0" + bytes((x * 8, y * 8, 90) * 1)[:3] * 1 + b"\x40\x80\xc0" * (w - 1) for y in range(h) for x in [0])
    part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(raw)) + part(b"IEND", b""))


m = None
try:
    m = Mcp(files, BIA_WX_BIN=wx)
    tools = {t["name"]: t for t in m.rpc("tools/list")["result"]["tools"]}
    for t in ("login", "status", "logout", "restore", "send", "send_voice", "react", "pat", "delete_messages", "history", "chats", "search", "resolve", "typing", "read",
              "create_group", "group_info", "set_group_info", "add_members", "remove_member", "leave_group", "group_qr_code", "ban", "unban", "block", "mute", "pin", "set_profile",
              "send_location", "send_contact", "add_friend", "friend_requests", "accept_friend", "call_status", "call_start", "call_accept", "call_hangup", "call_reject", "call_say"):
        check(t in tools, f"tool {t}")
    gone = {"edit", "set_admin", "delete_chat", "join_group", "accept_request", "submit_code", "group_permissions"} & set(tools)
    check(not gone, f"no tools for what WeChat cannot do: {gone}")
    doc = tools["login"]["description"]
    check("by QR" in doc and "its own phone number" in doc and "may restrict" in doc, "login says: QR, bia's own account, unofficial client")
    long = [n for n, t in tools.items() if len(t["description"].split(". ")[0]) > 140]
    check(not long, f"first sentences fit the tool list: {long}")
    check("logged_out" in m.tool("status"), "logged out at first")
    check("not logged in" in m.tool("send", chat_id="sim_mei", text="x"), "send asks for a login")

    # login
    out = m.tool("login")
    qr = os.path.join(files, "wechat", "qr.png")
    check("waiting_qr" in out and qr in out, f"login shows a QR: {out}")
    check(wait_for(lambda: os.path.exists(qr) and open(qr, "rb").read(4) == b"\x89PNG"), "the QR is a picture for the window and the web app")
    ctl("login", status="scanned")
    check(m.heard("confirm the login in the WeChat app"), "a scan is told, with what is left to do")
    ctl("login", status="approved")
    check(m.heard("wechat logged in as Alex Morgan"), "logged in")
    check(wait_for(lambda: not os.path.exists(qr)), "the QR is gone after the login")
    check(wait_for(lambda: "auth=ready" in m.tool("status")), f"status: {m.tool('status')}")
    check(json.load(open(os.path.join(state, "endpoint.json")))[1] == uid and not strangers(), f"the daemon runs as the files' owner, and all its files are that user's: {strangers()}")
    time.sleep(1.5)
    check(not any("Synthetic conversation" in json.dumps(d) for d in m.inbound), "messages from before the login are not delivered")

    # people
    out = m.tool("chats")
    check("wechat:sim_mei  Mei Chen" in out, f"chats: {out}")
    check("wechat:sim_daniel  Daniel Park" in m.tool("search", query="daniel"), "search by name")
    check("wechat:sim_mei" in m.tool("resolve", query="Mei Chen"), "resolve a name")

    # in
    ctl("inbound", peer="sim_mei", body="hello bia")
    d = m.heard("hello bia")
    check(d and d["channel"] == "wechat:sim_mei" and "Mei Chen" in json.dumps(d), f"a message arrives: {d}")
    first = next((x["serverId"] for x in last("sim_mei", 5) if x["body"] == "hello bia"), "")
    check(first and first in json.dumps(d), "its id is WeChat's own number")
    m.tool("read", chat_id="sim_mei", ids=[first])
    check(wait_for(lambda: api("threads/sim_mei")["unreadCount"] == 0), "read marks the chat read")

    # out
    out = m.tool("send", chat_id="wechat:sim_mei", text="**hi** Mei", reply_to=first)
    msg = last("sim_mei")[0]
    check("sent message id " + msg["serverId"] in out and msg["body"] == "hi Mei", f"send: {out}")
    check((msg["quote"] or {}).get("serverId") == first, "reply_to quotes the message")
    out = m.tool("send", chat_id="sim_mei", text="line\n" * 700)
    check(out.count(",") >= 1, f"a long text goes in parts: {out[:90]}")
    out = m.tool("react", chat_id="sim_mei", message_id=first, emoji="👍")
    msg = last("sim_mei")[0]
    check("no reactions" in out and msg["body"] == "👍" and msg["quote"]["serverId"] == first, f"react is a quoted emoji: {out}")
    check("patted" in m.tool("pat", chat_id="sim_mei") and (last("sim_mei")[0].get("summary") or {}).get("kind") == "pat", "pat")
    out = m.tool("send_location", chat_id="sim_mei", latitude=52.52, longitude=13.4, name="Berlin")
    check("location" in out and "openstreetmap" in last("sim_mei")[0]["body"], f"a place goes as a map link: {out}")
    out = m.tool("send_contact", chat_id="sim_mei", user="Daniel Park")
    check("contact, message id" in out and (last("sim_mei")[0].get("summary") or {}).get("kind") == "contact_card", f"contact card: {out}")
    pic, note = os.path.join(files, "pic.png"), os.path.join(files, "note.txt")
    png(pic)
    open(note, "w").write("a note")
    for path, kind in ((pic, 3), (note, 49)):
        out = m.tool("send", chat_id="sim_mei", files=[path])
        print("     ", os.path.basename(path), out[:200])
        check("message id" in out and last("sim_mei")[0]["type"] == kind, f"send {os.path.basename(path)}")
    check("typing" not in m.tool("typing", chat_id="sim_mei").lower(), "typing")

    # media in
    for kind, want in (("image", "file: inbox/wechat/sim_daniel/"), ("voice", ".wav"), ("file", ".txt"), ("sticker", ".gif"), ("video", ".mp4")):
        seen = len(m.inbound)
        ctl("receive_media", peer="sim_daniel", kind=kind)
        d = wait_for(lambda: next((x for x in m.inbound[seen:] if "sim_daniel" in x.get("channel", "")), None), 40)
        line = text_of(d)
        rel = next((l.split("file: ")[1] for l in line.split("\n") if "file: " in l), "")
        path = os.path.join(files, rel)
        check(want in line and rel and os.path.getsize(path) > 0, f"{kind} is saved: {line[:160]!r}")

    # pats, recalls
    ctl("pat", peer="sim_mei")
    check(m.heard("[pat]"), "a pat arrives")
    ctl("recall_message", peer="sim_mei", server_id=first)
    check(m.heard(f"[deleted] {first}"), "a recalled message is told")

    # groups
    check("at least two" in m.tool("create_group", title="Two", members=["sim_mei"]), "a group needs two others")
    out = m.tool("create_group", title="Team", members=["Mei Chen", "sim_daniel"])
    room = next((w.split("wechat:")[1] for w in out.split() if "wechat:" in w), "")
    check(room.endswith("@chatroom") and "Team" in out, f"create_group: {out}")
    ctl("inbound", peer=room, body="hi all", sender="sim_mei")
    d = m.heard("hi all")
    check(d and d["channel"] == "wechat:" + room and "Mei Chen" in json.dumps(d), f"a group message names its sender: {d}")
    snap = wait_for(lambda: next((o for o in m.other if o.get("t") == "members"), None))
    check(snap and {x["name"] for x in snap["members"]} == {"Mei Chen", "Daniel Park"}, f"the agent learns the members, without bia: {snap}")
    out = m.tool("group_info", chat_id=room)
    check("owner" in out and "you are an admin" in out and "Daniel Park" in out, f"group_info: {out}")
    out = m.tool("send", chat_id=room, text="@Mei look at this, @Daniel Park too")
    msg = last(room)[0]
    check(sorted(msg["mentions"]["userIds"]) == ["sim_daniel", "sim_mei"] and "look at this" in msg["body"], f"@Name tags members: {msg['body']!r} {msg['mentions']}")
    check("title \"Crew\"" in m.tool("set_group_info", chat_id=room, title="Crew", description="Friday 10:00"), "rename and announce")
    g = api("groups/" + urllib.request.quote(room))
    check(g["name"] == "Crew" and g["announcement"] == "Friday 10:00", "both took effect")
    check("pinned" in m.tool("pin", chat_id=room) and api("threads/" + urllib.request.quote(room))["pinned"], "pin")
    check("muted" in m.tool("mute", chat_id=room, seconds=-1) and api("threads/" + urllib.request.quote(room))["muted"], "mute")
    out = m.tool("remove_member", chat_id=room, member="Daniel Park")
    check("removed" in out and wait_for(lambda: any(o.get("t") == "member" and "sim_daniel" in json.dumps(o) for o in m.other)), f"a member who left is told: {out}")

    # history
    out = m.tool("history", chat_id="sim_mei", limit=5)
    lines = [l for l in out.split("\n") if "  [" in l]
    check(len(lines) == 5 and "more: before=" in out, f"history: {out[:300]}")
    older = m.tool("history", chat_id="sim_mei", limit=5, before=lines[-1].split()[0])
    check(lines[-1].split()[0] not in older.split("(more")[0] and len(older) > 40, "the page before")
    print("      recall:", m.tool("delete_messages", chat_id="sim_mei", message_ids=[lines[0].split()[0]])[:300])
    check("only bia's own" in m.tool("delete_messages", chat_id=room, message_ids=[x["serverId"] for x in last(room, 20) if x["body"] == "hi all"]), "others' messages are not recalled")
    print("      block:", m.tool("block", user="sim_daniel")[:200])
    print("      friend requests:", m.tool("friend_requests")[:200])
    out = m.tool("set_profile", description="here to help", photo=pic)
    print("      profile:", out[:300])
    check("error" not in out and api("profile")["signature"] == "here to help", "profile line and photo")
    print("      group qr:", m.tool("group_qr_code", chat_id=room)[:200])

    # while bia is off
    m.stop()
    ctl("inbound", peer="sim_mei", body="sent while bia was off")
    # what came while bia was off counts only when newer than the last message it saw, and the
    # simulator's clock stands in 2023
    cfg = os.path.join(files, "state", "wechat.json")
    c = json.load(open(cfg))
    json.dump({**c, "last_seen": 1699999999}, open(cfg, "w"))
    # an earlier build (or a hand) left files of root's there
    if os.geteuid() == 0:
        subprocess.run(["chown", "-R", "root:root", os.path.join(state, "hub")], check=True)
    m = Mcp(files, BIA_WX_BIN=wx)
    out = m.tool("restore")
    check("connected as Alex Morgan" in out, f"restore: {out}")
    check(m.heard("sent while bia was off"), "what came meanwhile arrives")
    time.sleep(1)
    check(sum("sent while bia was off" in json.dumps(d) for d in m.inbound) == 1 and not any("hello bia" in json.dumps(d) for d in m.inbound), "once, and nothing old with it")

    # the daemon in trouble is not a logout
    broken = os.path.join(root, "broken")
    open(broken, "w").write("#!/bin/sh\necho 'synthetic trouble' >&2\nexit 1\n")
    os.chmod(broken, 0o755)
    m.stop()
    m = Mcp(files, BIA_WX_BIN=broken)
    out = m.tool("restore")
    check("synthetic trouble" in out and "ended" not in out, f"a daemon that does not start is told as that: {out}")
    m.stop()
    m = Mcp(files, BIA_WX_BIN=wx)
    check("connected as Alex Morgan" in m.tool("restore"), "and the login is still there afterwards")

    # the phone ends the session, then a logout
    ctl("revoke")
    check(m.heard("wechat logged out", 40), "a session ended by WeChat is told")
    print("      logout:", m.tool("logout")[:200])
    check("logged_out" in m.tool("status"), "logged out")
finally:
    if m:
        m.p.kill()
    up.kill()

done()
