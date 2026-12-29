"""For tests whose scripted model does not write profiles: people it already knows. bia sends
nothing to someone whose profile does not say who they are (delegation-e2e.py checks that)."""
import json, os, time


def known(state, *subjects):
    """subjects: contact:<id>, or chat:<channel> for people and groups not in contacts yet."""
    with open(os.path.join(state, "profiles.jsonl"), "a") as f:
        for n, s in enumerate(subjects, 1):
            f.write(json.dumps({"n": n, "subject": s, "at": int(time.time()), "kind": "set", "by": "bia", "items": [
                {"id": f"p9{n:02}", "category": "about", "text": "Someone of this test.", "by": "bia", "root": False, "since": int(time.time()), "source": ""}]}) + "\n")
