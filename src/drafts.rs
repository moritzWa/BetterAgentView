//! Text left unsent in the input box of an OpenCode frontend that this
//! dashboard holds in the background.

use std::collections::BTreeMap;

use crate::domain::{AgentSession, Provider, Runtime};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draft {
    pub text: String,
    /// The frontend holding the text, which is lost when its process ends.
    frontend: String,
    pid: u32,
}

/// Read the input boxes of the held frontends into `drafts`, keyed by row, and
/// return whether any changed. A frontend that switches to another session
/// keeps the previous one's text, so a draft stays until its own box is seen
/// empty or its frontend exits.
pub fn sync(sessions: &[AgentSession], drafts: &mut BTreeMap<String, Draft>) -> bool {
    let keys = crate::native_session::detached_session_keys();
    if keys.is_empty() && drafts.is_empty() {
        return false;
    }
    let mut changed = false;
    let before = drafts.len();
    drafts.retain(|_, draft| {
        crate::native_session::background_composer(&draft.frontend)
            .is_some_and(|(pid, _, _)| pid == draft.pid)
    });
    changed |= drafts.len() != before;
    for key in keys.iter().filter(|key| key.starts_with("opencode:")) {
        let Some((pid, title, Some(text))) = crate::native_session::background_composer(key) else {
            continue;
        };
        let expected = crate::adapters::opencode_row_on_screen(key);
        let Some(row) = row_titled(sessions, &expected, &title) else {
            continue;
        };
        changed |= record(drafts, row, key, pid, &text);
    }
    changed
}

/// The row whose session the terminal title names: the one the frontend was
/// opened on when it fits, else the only one that does.
fn row_titled<'a>(sessions: &'a [AgentSession], expected: &str, title: &str) -> Option<&'a str> {
    let mut titled = sessions.iter().filter(|session| {
        session.provider == Provider::OpenCode
            && session.runtime == Runtime::Host
            && crate::opencode_supervisor::tui_shows_title(&session.name, title)
    });
    if let Some(row) = titled.clone().find(|session| session.id == expected) {
        return Some(&row.id);
    }
    // Every untitled session and the home screen share one title.
    if title == "OpenCode" {
        return None;
    }
    let row = titled.next()?;
    titled.next().is_none().then_some(row.id.as_str())
}

fn record(
    drafts: &mut BTreeMap<String, Draft>,
    row: &str,
    frontend: &str,
    pid: u32,
    text: &str,
) -> bool {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        // Only the frontend that holds a draft can tell that it is gone.
        return drafts
            .get(row)
            .is_some_and(|draft| draft.frontend == frontend)
            && drafts.remove(row).is_some();
    }
    let draft = Draft {
        text,
        frontend: frontend.to_owned(),
        pid,
    };
    if drafts.get(row) == Some(&draft) {
        return false;
    }
    drafts.insert(row.to_owned(), draft);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_is_kept_until_its_own_box_is_seen_empty() {
        let mut drafts = BTreeMap::new();
        assert!(record(&mut drafts, "a", "shared", 1, "why would\n  we"));
        assert_eq!(drafts["a"].text, "why would we");
        assert!(!record(&mut drafts, "a", "shared", 1, "why would we"));
        assert!(!record(&mut drafts, "b", "shared", 1, ""));
        assert!(!record(&mut drafts, "a", "other", 2, ""));
        assert!(drafts.contains_key("a"));
        assert!(record(&mut drafts, "a", "shared", 1, ""));
        assert!(drafts.is_empty());
    }
}
