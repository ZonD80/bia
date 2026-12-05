//! Every open tab costs memory, and on a 4 GB machine a pile of forgotten ones can freeze the
//! whole system: whoever opens a tab is told which others are still open, to close them.
use serde_json::{json, Value};

use crate::{devtools::DevTools, proc};

/// chrome_new_page: the devtools result, then the ids of the other open tabs. A page that failed
/// to load leaves its tab open too, so the error lists the tabs as well.
pub fn new_page(dt: &DevTools, args: Value) -> Result<String, String> {
    match dt.call("new_page", args) {
        Ok(text) => {
            let note = after_open(&text);
            Ok(text + &note)
        }
        // no answer, or no Chrome: asking for the list would only wait as long again
        Err(e) if e.starts_with("devtools timed out") || !proc::debug_ready() => Err(e),
        Err(e) => {
            let pages = dt.call("list_pages", json!({})).unwrap_or_default();
            Err(after_failure(&e, &pages))
        }
    }
}

/// chrome_close_pages: closes each id through devtools' close_page; one that fails does not stop
/// the rest. Ends with the tabs still open.
pub fn close_pages(dt: &DevTools, args: Value) -> Result<String, String> {
    let ids = page_ids(&args)?;
    let (mut closed, mut kept) = (vec![], vec![]);
    for id in ids {
        match dt.call("close_page", json!({"pageId": id})) {
            Ok(text) => match text.lines().find(|l| l.contains("cannot be closed")) {
                Some(why) => kept.push(format!("{id} not closed: {why}")),
                None => closed.push(id.to_string()),
            },
            Err(e) => {
                let stuck = e.starts_with("devtools timed out") || !proc::debug_ready();
                kept.push(format!("{id} not closed: {e}"));
                if stuck {
                    kept.push("Chrome does not answer: the ids after it were not tried".into());
                    break;
                }
            }
        }
    }
    if closed.is_empty() {
        return Err(kept.join("\n"));
    }
    let mut out = format!("Closed: pageId {}", closed.join(", "));
    for k in kept {
        out += &format!("\n{k}");
    }
    if let Ok(list) = dt.call("list_pages", json!({})) {
        out += &format!("\n{list}");
    }
    Ok(out)
}

/// The ids once each: numbers or numeric strings, and a lone `pageId` as in devtools' own tool.
fn page_ids(args: &Value) -> Result<Vec<u64>, String> {
    let v = args
        .get("pageIds")
        .or_else(|| args.get("pageId"))
        .unwrap_or(&Value::Null);
    let one = [v.clone()];
    let items = v.as_array().map(Vec::as_slice).unwrap_or(&one);
    let mut ids = vec![];
    for i in items {
        let id = i
            .as_u64()
            .or_else(|| i.as_str()?.trim().parse().ok())
            .ok_or("pageIds must be a list of page ids from chrome_list_pages, e.g. [2, 5]")?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err("pageIds is empty".into());
    }
    Ok(ids)
}

/// Said with a [tab opened] notice (a page can open tabs too); the watcher has no page ids.
pub fn opened_hint(open: usize) -> String {
    if open < 2 {
        return String::new();
    }
    format!(
        "\n{open} tabs are open. Close the ones not needed: chrome_list_pages, chrome_close_pages"
    )
}

fn after_open(text: &str) -> String {
    let others: Vec<u64> = pages(text)
        .into_iter()
        .filter(|p| !p.1)
        .map(|p| p.0)
        .collect();
    note(&others, "other ")
}

fn after_failure(err: &str, list: &str) -> String {
    let all: Vec<u64> = pages(list).into_iter().map(|p| p.0).collect();
    if all.is_empty() {
        return err.to_string();
    }
    format!(
        "{err}\nThe new tab may still be open.\n{}{}",
        list.trim_end(),
        note(&all, "")
    )
}

fn note(ids: &[u64], what: &str) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let list: Vec<String> = ids.iter().map(u64::to_string).collect();
    format!(
        "\n\n[open tabs] {} {what}{} still open: pageId {}. Each one uses memory, and too many can freeze this computer. Close every tab that is not required now with chrome_close_pages(pageIds=[…]). Keep only tabs in use: a running call, an unfinished login or form, a page someone is working in.",
        ids.len(),
        if ids.len() == 1 { "tab is" } else { "tabs are" },
        list.join(", ")
    )
}

/// `<id>: <title> (<url>) [selected]` lines under `## Pages`: id and whether it is selected.
fn pages(text: &str) -> Vec<(u64, bool)> {
    let mut out: Vec<(u64, bool)> = vec![];
    for line in text.lines().skip_while(|l| l.trim() != "## Pages").skip(1) {
        if line.starts_with("## ") {
            break;
        }
        let Some((id, rest)) = line.split_once(": ") else {
            continue;
        };
        let Ok(id) = id.parse::<u64>() else { continue };
        if out.iter().any(|p| p.0 == id) {
            continue;
        }
        // an isolated page's label follows the mark; a title cannot end the line (the URL does)
        let selected =
            rest.ends_with(" [selected]") || rest.contains(" [selected] isolatedContext=");
        out.push((id, selected));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "## Pages\n1: Example [selected] (https://example.com/)\n2: about:blank\n4: News (https://n.example/) [selected]\n## Extension Pages\n9: x";

    #[test]
    fn lists_the_other_tabs() {
        assert_eq!(pages(LIST), [(1, false), (2, false), (4, true)]);
        let n = after_open(LIST);
        assert!(
            n.contains("2 other tabs are still open: pageId 1, 2."),
            "{n}"
        );
        assert!(n.contains("chrome_close_pages"));
    }

    #[test]
    fn isolated_page_is_selected() {
        assert_eq!(
            pages("## Pages\n3: a (https://a/) [selected] isolatedContext=t"),
            [(3, true)]
        );
    }

    #[test]
    fn close_ids() {
        assert_eq!(page_ids(&json!({"pageIds": [2, "5", 2]})), Ok(vec![2, 5]));
        assert_eq!(page_ids(&json!({"pageId": 3})), Ok(vec![3]));
        assert!(page_ids(&json!({"pageIds": []})).is_err());
        assert!(page_ids(&json!({"pageIds": [1, "x"]})).is_err());
        assert!(page_ids(&json!({})).is_err());
    }

    #[test]
    fn nothing_to_say_about_the_only_tab() {
        assert_eq!(after_open("## Pages\n1: A (https://a/) [selected]"), "");
        assert_eq!(after_open("no list 5: x"), "");
        assert_eq!(opened_hint(1), "");
        assert!(opened_hint(3).contains("3 tabs"));
    }

    #[test]
    fn a_failed_load_lists_every_tab() {
        let e = after_failure("net::ERR_NAME_NOT_RESOLVED", LIST);
        assert!(e.starts_with("net::ERR_NAME_NOT_RESOLVED\n"));
        assert!(e.contains("3 tabs are still open: pageId 1, 2, 4."), "{e}");
        assert_eq!(after_failure("boom", ""), "boom");
    }
}
