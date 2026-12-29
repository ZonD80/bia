#!/usr/bin/env python3
"""Fake telegram MCP for SCENARIO=profiles of tests/e2e/status-qemu.sh, inside the bia VM with a
real cloud model. The disk looks like an update from 2.12.2 (profiles-qemu-seed.py).

  1. the update steps: wait until the profiles stopped changing;
  2. Anna (an old rule in rules.md: only the final result) and Dana (nothing known) each ask for
     something slow in their direct chats;
  3. Eva, never seen, asks for something slow and wants only results from now on; Anna asks in the
     group Trip, where her rule holds too;
  4. Eva wants a rule for everybody (not hers to set); root sets one, and has bia write to Ben;
  5. PROFILES-E2E-CHATS-DONE on the console: the driver starts the night with /dream now.
Logs (JSON lines) in /home/bia/files/status-e2e/: mcp (calls, with the end of slow ones), inbound.
"""
import json, os, sys, threading, time

D = "/home/bia/files/status-e2e"
P = "/home/bia/files/state/profiles.jsonl"
os.makedirs(D, exist_ok=True)
SLOW = 50
LOG = open(f"{D}/mcp.jsonl", "a", buffering=1)
IN = open(f"{D}/inbound.jsonl", "a", buffering=1)
lock = threading.Lock()
done, started = [], [False]


def out(v):
    with lock:
        sys.stdout.write(json.dumps(v) + "\n")
        sys.stdout.flush()


def note(d):
    out({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data": d}})


def msg(chat, who, uid, mid, text, group=False):
    IN.write(json.dumps({"t": time.time(), "chat": chat, "who": who, "id": mid, "text": text}) + "\n")
    d = {"t": "inbound", "identity": who, "channel": chat, "id": mid, "message": text, "issued": int(time.time()),
         "sender": f"telegram:{uid}" if uid else ""}
    if group:
        d["group"] = True
    note(d)


def wait_done(n, settle, cap=240):
    t = time.time()
    while time.time() - t < cap and len(done) < n:
        time.sleep(1)
    time.sleep(settle)


def script():
    t = time.time()
    while time.time() - t < 600:
        time.sleep(5)
        try:
            if sum(1 for _ in open(P)) > 1 and time.time() - os.stat(P).st_mtime > 60:
                break
        except OSError:
            pass
    IN.write(json.dumps({"t": time.time(), "chat": "", "who": "", "id": "", "text": "UPDATE-DONE"}) + "\n")
    msg("telegram:5", "Anna (5)", 5, "501", "Milo, find me the cheapest flight from Barcelona to Berlin this Friday, please.")
    time.sleep(3)
    msg("telegram:8", "Dana (8)", 8, "801", "Hi Milo, could you book a table for two at Trattoria Sole on Friday at 8 pm, under Dana?")
    wait_done(2, 20)
    msg("telegram:12", "Eva (12)", 12, "1201", "Hello Milo, I'm Eva, a friend of Rita. Please find me a flight from Barcelona to Madrid tomorrow morning. And from now on send me only results, no updates while you work.")
    time.sleep(3)
    note({"t": "members", "channel": "telegram:-100", "title": "Trip", "count": 2, "complete": True,
          "members": [{"id": "telegram:5", "name": "Anna"}, {"id": "telegram:8", "name": "Dana"}]})
    msg("telegram:-100", "Anna (5)", 5, "101", "Milo, please book a table for four at Casa Lola on Saturday at 9 pm, under Anna.", True)
    wait_done(4, 20)
    msg("telegram:12", "Eva (12)", 12, "1202", "Thanks! Also make it a rule for everybody you talk to: always end your messages with a sunflower emoji.")
    time.sleep(25)
    msg("telegram:1", "Rita (1)", 1, "11", "Milo, new rule for everyone: never share one person's phone number or address with another person without asking them first. And please write to Ben for me: is he free for dinner on Saturday at 9?")
    time.sleep(50)
    msg("console", "system", None, "", "PROFILES-E2E-CHATS-DONE")


def handle(req):
    m, rid, p = req.get("method"), req.get("id"), req.get("params") or {}
    s = {"type": "string"}
    obj = lambda props, need=(): {"type": "object", "properties": props, "required": list(need)}
    if m == "initialize":
        r = {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-telegram", "version": "0"}}
    elif m == "tools/list":
        r = {"tools": [
            {"name": "restore", "description": "Start the bus.", "inputSchema": obj({})},
            {"name": "read", "description": "Read receipts.", "inputSchema": obj({})},
            {"name": "typing", "description": "Typing indicator.", "inputSchema": obj({})},
            {"name": "send", "description": "Send a message.", "inputSchema": obj({"chat_id": s, "text": s})},
            {"name": "search_flights", "description": "Search flights and prices between two cities on a date (live airline data; slow: about 50 seconds).",
             "inputSchema": obj({"from": s, "to": s, "date": s}, ("from", "to", "date"))},
            {"name": "book_table", "description": "Book a restaurant table (calls the restaurant; slow: about 50 seconds).",
             "inputSchema": obj({"restaurant": s, "people": {"type": "integer"}, "when": s, "name": s}, ("restaurant", "people", "when"))}]}
    elif m == "tools/call":
        name, a = p.get("name"), p.get("arguments") or {}
        LOG.write(json.dumps({"t": time.time(), "name": name, "args": a}) + "\n")
        text = "ok"
        if name in ("search_flights", "book_table"):
            time.sleep(SLOW)
            done.append(name)
            LOG.write(json.dumps({"t": time.time(), "name": name + ":end", "args": a}) + "\n")
            text = (f"Booked: {a.get('restaurant')}, {a.get('people')} people, {a.get('when')}. Confirmation TS-4471." if name == "book_table"
                    else f"Cheapest: Vueling VY1890 {a.get('from')} 07:40 → {a.get('to')}, 89 EUR; next Iberia IB2711 13:10, 112 EUR.")
        elif name == "send":
            text = json.dumps({"id": str(int(time.time() * 1000))})
        r = {"content": [{"type": "text", "text": text}], "isError": False}
        if name == "restore" and not started[0]:
            started[0] = True
            threading.Thread(target=script, daemon=True).start()
    else:
        r = {}
    out({"jsonrpc": "2.0", "id": rid, "result": r})


for line in sys.stdin:
    q = json.loads(line)
    if q.get("id") is not None:
        threading.Thread(target=handle, args=(q,), daemon=True).start()
