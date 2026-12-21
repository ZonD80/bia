"""WeChat voice calls without an account: bia-mcp-wechat against agent-wechat's call fixture (the
real call sockets of the daemon, a synthetic caller behind them).

  python3 -I tests/integration/wechat-calls-e2e.py <bia-mcp-wechat> <wx-calls-fixture>
"""
import base64, json, math, os, struct, subprocess, sys, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from wechat_e2e import Mcp, check, done, root, text_of, wait_for  # noqa: E402

wx_calls = os.path.abspath(sys.argv[2])
cdir = os.path.join(root, "calls")
os.makedirs(cdir)
fx = subprocess.Popen([wx_calls], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(os.path.join(root, "calls.err"), "w"), text=True, bufsize=1, cwd=cdir)
ready = json.loads(fx.stdout.readline())
answers = []
threading.Thread(target=lambda: [answers.append(json.loads(l)) for l in fx.stdout], daemon=True).start()


def fixture(op, **kw):
    n = len(answers)
    fx.stdin.write(json.dumps({"id": f"r{n}-{op}", "op": op, **kw}) + "\n")
    fx.stdin.flush()
    return wait_for(lambda: answers[n] if len(answers) > n else None)


helper = None
try:
    # the fixture has calls but no login: BIA_WECHAT_CALLS_ONLY skips it
    cfiles = os.path.join(cdir, "files")
    os.makedirs(os.path.join(cfiles, "state"))
    json.dump({"logged_in": True, "id": "me", "name": "bia", "last_seen": 1}, open(os.path.join(cfiles, "state", "wechat.json"), "w"))
    m = helper = Mcp(cfiles, ready["baseUrl"], ready["tokenFile"], BIA_WECHAT_ACCOUNT=ready["accountId"], BIA_WECHAT_CALLS_ONLY="1")
    m.tool("restore")
    out = wait_for(lambda: (lambda o: o if "cannot work" not in o else None)(m.tool("call_status")))
    check(out and "no call" in out, f"calls are connected: {out}")

    fixture("configure_audio", echo=False)
    fixture("offer", callerId="sim_mei")
    check(m.heard("[incoming call] from sim_mei"), "an incoming call rings")
    out = m.tool("call_accept", chat_id="sim_mei", greeting="Hi Mei, bia here.")
    check("answering wechat:sim_mei" in out, f"accept: {out}")
    check(m.heard("[call ready]"), "the call is up")
    tone = b"".join(struct.pack("<h", int(9000 * math.sin(i * 2 * math.pi * 440 / 16000))) for i in range(320))
    for _ in range(25):
        fixture("inject_audio", pcmBase64=base64.b64encode(tone).decode())
    out = m.tool("call_status")
    got = int(out.split("heard ")[1].split()[0]) if "heard " in out else 0
    peak = int(out.split("peak ")[1].split(")")[0]) if "peak " in out else 0
    check(got >= 20 and peak > 8000, f"bia hears the caller: {out.splitlines()[0]}")
    time.sleep(1.5)
    st = fixture("stats")
    st = st.get("result") or st.get("stats") or st
    print("      fixture:", {k: st.get(k) for k in ("answer", "audioFrames", "nonzeroFrames", "lastTxPeak")})
    check((st.get("audioFrames") or 0) > 50, "the caller gets a steady stream")
    fixture("end")
    check(m.heard("[call ended]"), "the caller hangs up")

    fixture("offer", callerId="sim_daniel")
    check(m.heard("[incoming call] from sim_daniel"), "another call rings")
    check("rejected wechat:sim_daniel" in m.tool("call_reject"), "reject")
    check(m.heard("[call rejected]"), "and it is over")

    n = len(m.inbound)
    out = m.tool("call_start", chat_id="sim_mei", greeting="Hi Mei, bia here.")
    check("calling wechat:sim_mei" in out, f"call_start: {out}")
    check(wait_for(lambda: any("[call ready]" in json.dumps(d) for d in m.inbound[n:])), "an outgoing call comes up")
    check("already on" in m.tool("call_start", chat_id="sim_daniel", greeting="Hi"), "one call at a time")
    out = m.tool("call_hangup", goodbye="Bye.")
    check("hung up" in out or "hanging up" in out, f"hang up: {out}")
    check(wait_for(lambda: any("[call ended]" in json.dumps(d) for d in m.inbound[n:])), "it ends")

    n = len(m.inbound)
    fixture("offer", callerId="sim_mei")
    check(wait_for(lambda: any("[incoming call]" in json.dumps(d) for d in m.inbound[n:])), "a third call rings")
    # the fixture gives an unanswered offer up after a minute, as WeChat does
    check(wait_for(lambda: any("[missed call]" in json.dumps(d) for d in m.inbound[n:]), 80), "nobody answers: a missed call")
    check("no call" in m.tool("call_status"), "and nothing rings any more")
finally:
    if helper:
        helper.p.kill()
    fx.kill()

done()
