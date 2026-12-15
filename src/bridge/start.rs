//! Path policy and the local claim for a start. The claim is written before
//! OpenCode is called, so a crash cannot create a second session for the same id.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use std::path::{Path, PathBuf};

const SECRET: &[&str] = &[".ssh", ".gnupg", ".aws", ".kube", ".azure", "Keychains"];

/// Resolve only whole known paths or whole spoken basenames, never fuzzy prefixes.
/// Display grouping aliases deliberately do not grant launch access.
pub fn resolve_directory(
    input: &str,
    home: &Path,
    known: impl IntoIterator<Item = PathBuf>,
) -> std::result::Result<PathBuf, &'static str> {
    if input.is_empty()
        || (cfg!(unix) && input.contains('\\'))
        || input.chars().any(char::is_control)
        || input
            .split(|c| c == '/' || (cfg!(windows) && c == '\\'))
            .any(|part| part == "." || part == "..")
    {
        return Err("invalid_directory");
    }
    if input.starts_with('~') && !input.starts_with("~/") {
        return Err("invalid_directory");
    }
    let expanded = if let Some(rest) = input.strip_prefix("~/") {
        home.join(rest)
    } else if !Path::new(input).is_absolute() && input.contains('/') {
        // Slash-containing shorthand is relative to the paired owner's home,
        // never the bridge process CWD and never an arbitrary suffix match.
        home.join(input)
    } else {
        PathBuf::from(input)
    };
    let path_input = expanded.is_absolute();
    let known: std::collections::BTreeSet<PathBuf> = known.into_iter().collect();
    // Prefer a byte-exact path/name before case folding or spoken aliases.
    let alias = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    for tier in 0..3 {
        // Preserve explicit, exactly spelled new paths, even if an older known
        // project differs only in case. canonicalize reveals actual spelling
        // on case-insensitive filesystems, so a mis-cased input cannot win here.
        if tier == 1 && path_input {
            if let (Ok(canonical), Ok(canonical_home)) =
                (allowed_directory(&expanded, home), home.canonicalize())
            {
                if expanded.strip_prefix(home).ok() == canonical.strip_prefix(&canonical_home).ok()
                {
                    return Ok(canonical);
                }
            }
        }
        let mut matches = std::collections::BTreeSet::new();
        for path in &known {
            let name = if path_input {
                path.to_string_lossy()
            } else {
                path.file_name().unwrap_or_default().to_string_lossy()
            };
            let wanted = if path_input {
                expanded.to_string_lossy()
            } else {
                input.into()
            };
            let matched = match tier {
                0 => name == wanted,
                1 => name.to_lowercase() == wanted.to_lowercase(),
                _ => !path_input && !alias(&wanted).is_empty() && alias(&name) == alias(&wanted),
            };
            if matched {
                if let Ok(canonical) = allowed_directory(path, home) {
                    matches.insert(canonical);
                }
            }
        }
        if matches.len() > 1 {
            return Err("ambiguous_directory");
        }
        if let Some(path) = matches.into_iter().next() {
            return Ok(path);
        }
    }
    if path_input {
        allowed_directory(&expanded, home)
    } else {
        Err("not_a_directory")
    }
}

#[cfg(test)]
mod resolution_tests {
    use super::*;

    #[test]
    fn canonical_known_projects_tilde_casing_and_spoken_aliases() {
        let home = tempfile::tempdir().unwrap();
        let understand = home.path().join("Code/understand");
        let agentview = home.path().join("Code/agent-view");
        std::fs::create_dir_all(&understand).unwrap();
        std::fs::create_dir_all(&agentview).unwrap();
        let known = vec![understand.clone(), agentview.clone(), understand.clone()];
        for input in [
            "code/understand".to_owned(),
            "Code/understand".to_owned(),
            "CODE/UNDERSTAND".to_owned(),
            "~/Code/understand".to_owned(),
            understand.display().to_string(),
            "~/Code/Understand".to_owned(),
            understand.display().to_string().to_uppercase(),
            "Understand".to_owned(),
            "understand".to_owned(),
        ] {
            assert_eq!(
                resolve_directory(&input, home.path(), known.clone()).unwrap(),
                understand.canonicalize().unwrap(),
                "{input}"
            );
        }
        for input in ["agent view", "AGENT_VIEW", "agentview"] {
            assert_eq!(
                resolve_directory(input, home.path(), known.clone()).unwrap(),
                agentview.canonicalize().unwrap()
            );
        }
        // Explicit new projects remain supported, but no fuzzy basename guesses.
        let fresh = home.path().join("Code/fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        assert_eq!(
            resolve_directory("~/Code/fresh", home.path(), known.clone()).unwrap(),
            fresh.canonicalize().unwrap()
        );
        for input in ["under", "missing", "~/Code/nonexistent"] {
            assert_eq!(
                resolve_directory(input, home.path(), known.clone()).unwrap_err(),
                "not_a_directory"
            );
        }
        assert_eq!(
            resolve_directory("Code/fresh", home.path(), known).unwrap(),
            fresh.canonicalize().unwrap()
        );
    }

    #[test]
    fn exact_matches_win_and_ambiguous_names_are_never_guessed() {
        let home = tempfile::tempdir().unwrap();
        let paths = [
            "Code/understand",
            "other/understand",
            "Code/agent-view",
            "other/agent_view",
        ];
        let known: Vec<_> = paths
            .iter()
            .map(|p| {
                let path = home.path().join(p);
                std::fs::create_dir_all(&path).unwrap();
                path
            })
            .collect();
        for input in ["understand", "Understand", "agent view"] {
            assert_eq!(
                resolve_directory(input, home.path(), known.clone()).unwrap_err(),
                "ambiguous_directory"
            );
        }
        assert_eq!(
            resolve_directory("agent-view", home.path(), known.clone()).unwrap(),
            known[2].canonicalize().unwrap()
        );
        assert_eq!(
            resolve_directory(known[0].to_str().unwrap(), home.path(), known.clone()).unwrap(),
            known[0].canonicalize().unwrap()
        );
        // Case-sensitive filesystems can hold two case-only variants.
        let capital = home.path().join("Code/Understand");
        std::fs::create_dir_all(&capital).unwrap();
        if capital.canonicalize().unwrap() != known[0].canonicalize().unwrap() {
            assert_eq!(
                resolve_directory(
                    capital.to_str().unwrap(),
                    home.path(),
                    vec![known[0].clone()]
                )
                .unwrap(),
                capital.canonicalize().unwrap()
            );
            let variants = vec![known[0].clone(), capital.clone()];
            assert_eq!(
                resolve_directory("~/Code/UNDERSTAND", home.path(), variants.clone()).unwrap_err(),
                "ambiguous_directory"
            );
            assert_eq!(
                resolve_directory("~/Code/Understand", home.path(), variants).unwrap(),
                capital.canonicalize().unwrap()
            );
        }
    }

    #[test]
    fn resolution_never_bypasses_home_secret_or_symlink_policy() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut known = vec![outside.path().to_path_buf()];
        for name in [
            ".ssh",
            ".SSH",
            ".config",
            ".config/subdir",
            "Library",
            "Library/subdir",
            "library",
            "Code/Keychains",
        ] {
            let path = home.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            known.push(path);
        }
        #[cfg(unix)]
        {
            let link = home.path().join("escape");
            std::os::unix::fs::symlink(outside.path(), &link).unwrap();
            known.push(link);
        }
        for path in &known {
            assert!(resolve_directory(path.to_str().unwrap(), home.path(), known.clone()).is_err());
        }
        for input in [
            "Code/../.ssh",
            "Code/./bad",
            "Code/\\bad",
            "~/Code/../.ssh",
            "~/./Code",
            "~other/Code",
            "relative/path",
            "~/Code/\0bad",
            "~/",
        ] {
            assert!(
                resolve_directory(input, home.path(), known.clone()).is_err(),
                "{input}"
            );
        }
        assert!(resolve_directory(home.path().to_str().unwrap(), home.path(), known).is_err());
    }

    #[test]
    fn relative_paths_are_home_anchored_not_suffix_or_cwd_guesses() {
        let home = tempfile::tempdir().unwrap();
        let nested = home.path().join("other/code/understand");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(
            resolve_directory("code/understand", home.path(), vec![nested.clone()]).unwrap_err(),
            "not_a_directory"
        );
        assert_eq!(
            resolve_directory("understand", home.path(), vec![nested.clone()]).unwrap(),
            nested.canonicalize().unwrap()
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_absolute_paths_remain_native_and_backslash_traversal_is_rejected() {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("Code/understand");
        std::fs::create_dir_all(&project).unwrap();
        assert_eq!(
            resolve_directory(
                project.to_str().unwrap(),
                home.path(),
                vec![project.clone()]
            )
            .unwrap(),
            project.canonicalize().unwrap()
        );
        for input in ["Code\\..\\.ssh", "Code\\.\\understand"] {
            assert_eq!(
                resolve_directory(input, home.path(), vec![project.clone()]).unwrap_err(),
                "invalid_directory"
            );
        }
    }
}

/// Canonical directory under the owner's home, or a short reason code.
pub fn allowed_directory(path: &Path, home: &Path) -> std::result::Result<PathBuf, &'static str> {
    if !path.is_absolute() {
        return Err("not_a_directory");
    }
    let home = home.canonicalize().map_err(|_| "not_allowed")?;
    let canonical = path.canonicalize().map_err(|_| "not_a_directory")?;
    if !canonical.is_dir() {
        return Err("not_a_directory");
    }
    let rel = canonical.strip_prefix(&home).map_err(|_| "not_allowed")?;
    if rel.as_os_str().is_empty() {
        return Err("not_allowed");
    }
    let text = rel.to_string_lossy();
    let lower = if cfg!(windows) {
        text.replace('\\', "/").to_ascii_lowercase()
    } else {
        text.to_ascii_lowercase()
    };
    if lower == "library"
        || lower.starts_with("library/")
        || lower == ".config"
        || lower.starts_with(".config/")
    {
        return Err("not_allowed");
    }
    for component in rel.components() {
        let Some(name) = component.as_os_str().to_str() else {
            return Err("not_allowed");
        };
        if SECRET
            .iter()
            .any(|secret| secret.eq_ignore_ascii_case(name))
        {
            return Err("not_allowed");
        }
    }
    Ok(canonical)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Claim {
    Launch,
    /// A previous attempt did not record an id. Do not create another session.
    Uncertain,
    Resume {
        session_id: String,
        prompt_accepted: bool,
    },
}

pub fn claim(db: &Connection, operation: &str, body: &str) -> Result<Claim> {
    let tx = db.unchecked_transaction()?;
    let existing = tx
        .query_row(
            "SELECT session_id, prompt_accepted FROM start_op WHERE operation_id=?1",
            [operation],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                ))
            },
        )
        .optional()?;
    let claim = if let Some((session_id, accepted)) = existing {
        if let Some(session_id) = session_id {
            Claim::Resume {
                session_id,
                prompt_accepted: accepted == Some(1),
            }
        } else {
            Claim::Uncertain
        }
    } else {
        tx.execute(
            "INSERT INTO start_op(operation_id, body) VALUES (?1, ?2)",
            rusqlite::params![operation, body],
        )?;
        Claim::Launch
    };
    tx.commit()?;
    Ok(claim)
}

pub fn record(
    db: &Connection,
    operation: &str,
    session_id: &str,
    prompt_accepted: bool,
) -> Result<()> {
    db.execute(
        "UPDATE start_op SET session_id=?1, prompt_accepted=?2 WHERE operation_id=?3",
        rusqlite::params![session_id, i64::from(prompt_accepted), operation],
    )?;
    Ok(())
}

pub fn finish(db: &Connection, operation: &str) -> Result<()> {
    db.execute("DELETE FROM start_op WHERE operation_id=?1", [operation])?;
    Ok(())
}
