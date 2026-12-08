//! The same setup instructions ship in the binary and on GitHub.
pub const PROMPT: &str = include_str!("../docs/SETUP-PROMPT.md");

pub const FORK_URL: &str = "https://github.com/moritzWa/opencode/tree/v2-parity";
pub const GUIDE_URL: &str =
    "https://github.com/moritzWa/betteragentview/blob/main/docs/onboarding.md";

fn state_path() -> anyhow::Result<std::path::PathBuf> {
    Ok(crate::last_harness::default_last_harness_path()?.with_file_name("onboarding.json"))
}

/// Existing dashboard users keep their preferences and are not forced through setup.
pub fn first_launch() -> anyhow::Result<bool> {
    let path = state_path()?;
    Ok(needs_setup(&path))
}

fn needs_setup(path: &std::path::Path) -> bool {
    if let Ok(bytes) = std::fs::read(path) {
        return serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|state| state["guided_setup_seen"].as_bool())
            == Some(false);
    }
    !path.exists()
        && !path.with_file_name("last-harness.json").exists()
        && !path.with_file_name("last-view.json").exists()
}

pub fn begin() -> anyhow::Result<()> {
    crate::fs_util::write_private_json(
        &state_path()?,
        &serde_json::json!({"version": 1, "guided_setup_seen": false}),
    )
}

pub fn finish(first_task_pending: bool) -> anyhow::Result<()> {
    crate::fs_util::write_private_json(
        &state_path()?,
        &serde_json::json!({
            "version": 1,
            "guided_setup_seen": true,
            "first_task_pending": first_task_pending,
            "tour_pending": true,
        }),
    )
}

pub fn take_first_task() -> anyhow::Result<bool> {
    take_flag(&state_path()?, "first_task_pending")
}

/// True once after guided setup: the dashboard then opens its slide tour.
pub fn take_tour() -> anyhow::Result<bool> {
    take_flag(&state_path()?, "tour_pending")
}

/// How many times opening a session shows the "how to get back" line.
pub const ENTRY_HINT_LIMIT: u64 = 3;

/// True for the first few session opens, counting each one.
pub fn take_entry_hint() -> anyhow::Result<bool> {
    take_entry_hint_at(&state_path()?)
}

fn take_entry_hint_at(path: &std::path::Path) -> anyhow::Result<bool> {
    let mut state = read_state(path);
    let shown = state["entry_hints_shown"].as_u64().unwrap_or(0);
    if shown >= ENTRY_HINT_LIMIT {
        return Ok(false);
    }
    state["entry_hints_shown"] = serde_json::json!(shown + 1);
    crate::fs_util::write_private_json(path, &state)?;
    Ok(true)
}

fn read_state(path: &std::path::Path) -> serde_json::Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({"version": 1}))
}

fn take_flag(path: &std::path::Path, key: &str) -> anyhow::Result<bool> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(false);
    };
    let mut state: serde_json::Value = serde_json::from_slice(&bytes)?;
    if state[key] != true {
        return Ok(false);
    }
    state[key] = serde_json::json!(false);
    crate::fs_util::write_private_json(path, &state)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_launch_preserves_existing_users_and_respects_skip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("onboarding.json");
        assert!(needs_setup(&path));
        for file in ["onboarding.json", "last-harness.json", "last-view.json"] {
            std::fs::write(dir.path().join(file), "{}").unwrap();
            assert!(!needs_setup(&path));
            std::fs::remove_file(dir.path().join(file)).unwrap();
        }
        std::fs::write(&path, r#"{"version":1,"guided_setup_seen":false}"#).unwrap();
        std::fs::write(dir.path().join("last-harness.json"), "{}").unwrap();
        assert!(
            needs_setup(&path),
            "an interrupted setup must resume even after choosing a harness"
        );
    }

    #[test]
    fn tour_and_first_task_are_taken_once_and_entry_hints_stop_after_three() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("onboarding.json");
        assert!(!take_flag(&path, "tour_pending").unwrap());
        std::fs::write(
            &path,
            r#"{"version":1,"guided_setup_seen":true,"first_task_pending":true,"tour_pending":true}"#,
        )
        .unwrap();
        assert!(take_flag(&path, "tour_pending").unwrap());
        assert!(!take_flag(&path, "tour_pending").unwrap());
        assert!(take_flag(&path, "first_task_pending").unwrap());
        for _ in 0..ENTRY_HINT_LIMIT {
            assert!(take_entry_hint_at(&path).unwrap());
        }
        assert!(!take_entry_hint_at(&path).unwrap());
        assert!(!needs_setup(&path), "hint counters must not restart setup");
    }

    #[test]
    fn entry_hint_counter_works_without_a_state_file_and_keeps_existing_users_out_of_setup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("onboarding.json");
        std::fs::write(dir.path().join("last-harness.json"), "{}").unwrap();
        assert!(take_entry_hint_at(&path).unwrap());
        assert!(!needs_setup(&path));
    }

    #[test]
    fn setup_covers_optional_features_without_bundling_private_credentials() {
        for expected in [
            "doctor",
            "setup opencode",
            "Grok",
            "Groq",
            "shortcuts",
            "SELF-HOSTING.md",
            "without asking first",
        ] {
            assert!(PROMPT.contains(expected), "missing {expected}");
        }
        assert!(!PROMPT.contains("moritzw.workers.dev"));
        assert!(!PROMPT.contains("wallawitsch@gmail.com"));
    }
}
