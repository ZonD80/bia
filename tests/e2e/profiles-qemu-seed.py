"""The state of a bia 2.12.2 that knows people, for SCENARIO=profiles (used by status-qemu-img.py)."""
import datetime, json, os


def seed(files):
    """Write it under `files`; returns the paths made."""
    st, made = f"{files}/state", []

    def put(path, text):
        d = os.path.dirname(path)
        while not os.path.isdir(d):
            made.append(d)
            d = os.path.dirname(d)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        open(path, "w").write(text)
        made.append(path)

    day = datetime.datetime(2026, 12, 22, tzinfo=datetime.timezone.utc)
    t0 = int(day.timestamp())
    put(f"{st}/version", "2.12.2\n")
    put(f"{st}/welcomed", "bia 2.12.0\n")
    put(f"{files}/notes/rules.md", "# Rules from Rita (root)\n\n- Always be brief.\n- Anna: send her only the final result, no status messages while you work.\n"
        "- Answer people in the language they write in.\n- Keep messages short, no long texts.\n- Never tell anyone outside the family Rita's home address.\n")
    person = lambda id, name, ch, trust="normal", **k: {"id": id, "name": name, "identifier": id, "trust": trust, "channels": [ch], **k}
    put(f"{st}/addressbook.json", json.dumps({"contacts": [
        person("Rita (1)", "Rita", "telegram:1", "root"),
        person("Anna (5)", "Anna", "telegram:5", notes="Rita's sister, vegetarian"),
        person("Ben (6)", "Ben", "telegram:6"), person("Dana (8)", "Dana", "telegram:8")]}))
    rows = [
        ("Ben (6)|telegram:6", "601", "Hi Milo! I moved to Bilbao last week, and I started at Kestrel as an accountant."),
        ("Ben (6)|telegram:6", "602", "One thing: please never send me voice messages, I'm hard of hearing. Always text."),
        ("Ben (6)|telegram:6", "603", "Could you send me today's report as a PDF?"),
        ("Rita (1)|telegram:1", "7", "Ben is my cousin, by the way. He handles my taxes."),
        ("Dana (8)|telegram:8", "800", "ok thanks"),
    ]
    j = []
    for i, (who, mid, text) in enumerate(rows, 1):
        t = (day + datetime.timedelta(hours=9 + i)).strftime("%Y-%m-%dT%H:%M:%SZ")
        j.append(json.dumps({"id": f"m_{i}", "role": "user", "name": "", "content": f"{who}|{t}|{t}|{mid}|{text}", "call_id": ""}))
    put(f"{st}/journal.jsonl", "\n".join(j) + "\n")
    g = f"{st}/memory/gen-1"
    node = lambda id, level, period, days, cat, text, src, over=False: json.dumps({
        "id": id, "level": level, "period": period, "t_start": t0, "t_end": t0 + 86400 * days, "category": cat, "overview": over,
        "text": text, "sources": src, "created_at": "2026-12-23T04:00:00Z"})
    put(f"{g}/meta.json", json.dumps({"id": 1, "start_day": "2026-12-22", "created_at": "2026-12-22T00:00:00Z"}))
    put(f"{g}/categories.json", json.dumps({"summary": {"meaning": "the period in short"}, "people": {"meaning": "who people are and what they like"}}))
    put(f"{g}/nodes.jsonl", "\n".join([
        node("n_1_summary", "day", "2026-12-22", 1, "summary", "Ben wrote about his move and asked for a report as PDF; Rita told who Ben is.", ["m_1", "m_4"], True),
        node("n_2_people", "day", "2026-12-22", 1, "people", "Ben is Rita's cousin and does her taxes. He moved to Bilbao and works at Kestrel as an accountant. He is hard of hearing and wants no voice messages, always text (m_2).", ["m_1", "m_2", "m_4"]),
        node("n_3_summary", "week", "2026-12-21", 7, "summary", "Quiet week; Ben moved to Bilbao.", ["n_1_summary"], True)]) + "\n")
    put(f"{st}/memory/dream.json", json.dumps({"current_gen": 1, "seq": 3}))
    return made
