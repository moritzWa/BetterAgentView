//! Ordered visual directory sections, independent of work/personal filtering.

use std::collections::HashSet;
#[cfg(test)]
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Sections {
    pub(crate) sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Section {
    pub(crate) name: String,
    pub(crate) directories: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    sections: Vec<SectionConfig>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionConfig {
    name: String,
    directories: Vec<String>,
}

impl Sections {
    pub(crate) fn default_path() -> Option<PathBuf> {
        let xdg = crate::fs_util::xdg_home("XDG_CONFIG_HOME").map(PathBuf::from);
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Self::config_path(xdg.as_deref(), home.as_deref())
    }

    fn config_path(xdg: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(xdg) = xdg {
            candidates.push(xdg.join("agentview/sections.json"));
        }
        if let Some(home) = home {
            candidates.push(home.join(".config/agentview/sections.json"));
        }
        // Like work-roots, do not let an empty OpenCode-specific XDG config
        // directory hide an existing configuration in ~/.config.
        candidates
            .iter()
            .find(|path| path.exists())
            .cloned()
            .or_else(|| candidates.into_iter().next())
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Self::parse_with_home(bytes, home.as_deref())
    }

    fn parse_with_home(bytes: &[u8], home: Option<&Path>) -> Result<Self> {
        let config: Config = serde_json::from_slice(bytes).context("invalid sections JSON")?;
        let mut names = HashSet::new();
        let mut directories = HashSet::new();
        let mut sections = Vec::new();
        for section in config.sections {
            if section.name.trim().is_empty() || section.name.chars().any(char::is_control) {
                bail!("section names must be nonblank and contain no control characters");
            }
            if !names.insert(section.name.clone()) {
                bail!("duplicate section name: {}", section.name);
            }
            let mut roots = Vec::new();
            for directory in section.directories {
                if directory.chars().any(char::is_control) {
                    bail!("directory paths must contain no control characters");
                }
                let expanded = if directory == "~" || directory.starts_with("~/") {
                    let home = home.context("HOME is required to expand ~ in sections")?;
                    home.join(
                        directory
                            .strip_prefix("~/")
                            .unwrap_or("")
                            .trim_start_matches('/'),
                    )
                } else {
                    PathBuf::from(&directory)
                };
                let root = normalize(&expanded)
                    .with_context(|| format!("directory must be absolute: {directory}"))?;
                if !directories.insert(root.clone()) {
                    bail!("duplicate directory membership: {}", root.display());
                }
                roots.push(root);
            }
            sections.push(Section {
                name: section.name,
                directories: roots,
            });
        }
        Ok(Self { sections })
    }

    #[cfg(test)]
    pub(crate) fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Self::parse(&bytes)
                .with_context(|| format!("invalid sections config {}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error)
                .with_context(|| format!("cannot read sections config {}", path.display())),
        }
    }

    /// Section index meaning "not listed": the Other group.
    pub(crate) const OTHER: usize = usize::MAX;

    pub(crate) fn name(&self, index: usize) -> &str {
        self.sections
            .get(index)
            .map_or("Other", |section| section.name.as_str())
    }

    /// The layout with `path` taken out of wherever it is listed and put in
    /// `section` (`OTHER` leaves it unlisted), before `before` when that
    /// directory is listed there, else last.
    pub(crate) fn moved(&self, path: &Path, section: usize, before: Option<&Path>) -> Option<Self> {
        let path = normalize(path)?;
        let mut moved = self.clone();
        for section in &mut moved.sections {
            section.directories.retain(|root| root != &path);
        }
        if let Some(target) = moved.sections.get_mut(section) {
            let position = before
                .and_then(normalize)
                .and_then(|before| target.directories.iter().position(|root| root == &before))
                .unwrap_or(target.directories.len());
            target.directories.insert(position, path);
        }
        Some(moved)
    }

    /// The config file text for this layout, with paths under `home` as `~`.
    pub(crate) fn to_json(&self, home: Option<&Path>) -> Vec<u8> {
        #[derive(Serialize)]
        struct Document<'a> {
            sections: Vec<SectionDocument<'a>>,
        }
        #[derive(Serialize)]
        struct SectionDocument<'a> {
            name: &'a str,
            directories: Vec<String>,
        }
        let document = Document {
            sections: self
                .sections
                .iter()
                .map(|section| SectionDocument {
                    name: &section.name,
                    directories: section
                        .directories
                        .iter()
                        .map(|root| config_path(root, home))
                        .collect(),
                })
                .collect(),
        };
        let mut bytes = serde_json::to_vec_pretty(&document).expect("sections serialize");
        bytes.push(b'\n');
        bytes
    }

    /// Exact display-group root lookup, never a descendant or filesystem lookup.
    pub(crate) fn placement(&self, path: &Path) -> Option<(usize, usize)> {
        let path = normalize(path)?;
        self.sections
            .iter()
            .enumerate()
            .find_map(|(section_index, section)| {
                section
                    .directories
                    .iter()
                    .position(|root| root == &path)
                    .map(|directory_index| (section_index, directory_index))
            })
    }
}

fn config_path(root: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| root.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => root.display().to_string(),
    }
}

fn normalize(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Some(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absolute(path: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{path}"))
        } else {
            PathBuf::from(path)
        }
    }

    #[test]
    fn preserves_section_and_directory_order_and_matches_exact_roots() {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "sections": [
                {"name": "Projects", "directories": [absolute("/code/z/./"), absolute("/code/a")]},
                {"name": "Notes", "directories": [absolute("/notes")]}
            ]
        }))
        .unwrap();
        let config = Sections::parse(&bytes).unwrap();
        assert_eq!(config.sections[0].name, "Projects");
        assert_eq!(
            config.sections[0].directories,
            vec![absolute("/code/z"), absolute("/code/a")]
        );
        assert_eq!(config.placement(&absolute("/code/z/./")), Some((0, 0)));
        assert_eq!(config.placement(&absolute("/code/a")), Some((0, 1)));
        assert_eq!(config.placement(&absolute("/notes")), Some((1, 0)));
        for unmatched in ["/code", "/code/z/child", "/code/zz"] {
            assert_eq!(config.placement(&absolute(unmatched)), None);
        }
        assert_eq!(config.placement(Path::new("code/z")), None);
    }

    #[test]
    fn moving_a_directory_reorders_and_round_trips_through_the_config_text() {
        let home = absolute("/home/test");
        let config = Sections::parse_with_home(
            br#"{"sections":[{"name":"A","directories":["~/a","~/b"]},{"name":"B","directories":["~/c"]}]}"#,
            Some(&home),
        )
        .unwrap();
        let dir = |name: &str| home.join(name);
        let moved = config.moved(&dir("a"), 1, None).unwrap();
        assert_eq!(moved.sections[0].directories, vec![dir("b")]);
        assert_eq!(moved.sections[1].directories, vec![dir("c"), dir("a")]);
        let before = config.moved(&dir("b"), 1, Some(&dir("c"))).unwrap();
        assert_eq!(before.sections[0].directories, vec![dir("a")]);
        assert_eq!(before.sections[1].directories, vec![dir("b"), dir("c")]);
        let unlisted = config.moved(&dir("c"), Sections::OTHER, None).unwrap();
        assert!(unlisted.sections[1].directories.is_empty());
        assert_eq!(unlisted.placement(&dir("c")), None);
        let listed = Sections::OTHER;
        assert_eq!(config.name(listed), "Other");
        assert_eq!(config.name(1), "B");

        let text = moved.to_json(Some(&home));
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("\"~/a\""), "{text}");
        assert!(text.ends_with("}\n"));
        assert!(text.find("\"name\"").unwrap() < text.find("\"directories\"").unwrap());
        assert_eq!(
            Sections::parse_with_home(text.as_bytes(), Some(&home)).unwrap(),
            moved
        );
        let at_home = Sections::parse_with_home(
            br#"{"sections":[{"name":"H","directories":["~"]}]}"#,
            Some(&home),
        )
        .unwrap();
        assert!(String::from_utf8(at_home.to_json(Some(&home)))
            .unwrap()
            .contains("\"~\""));
    }

    #[test]
    fn expands_home_and_normalizes_without_existing_directories() {
        let config = Sections::parse_with_home(
            br#"{"sections":[{"name":"Home","directories":["~/Code/./missing/../project/","~"]}]}"#,
            Some(&absolute("/home/test")),
        )
        .unwrap();
        assert_eq!(
            config.sections[0].directories,
            vec![absolute("/home/test/Code/project"), absolute("/home/test")]
        );
        assert_eq!(
            config.placement(&absolute("/home/test/Code/./project/")),
            Some((0, 0))
        );
        assert!(Sections::parse_with_home(
            br#"{"sections":[{"name":"Home","directories":["~/x"]}]}"#,
            None
        )
        .is_err());
    }

    #[test]
    fn repeated_separators_after_tilde_stay_under_home() {
        let config = Sections::parse_with_home(
            br#"{"sections":[{"name":"Projects","directories":["~//Code///example/","~///"]}]}"#,
            Some(&absolute("/home/test")),
        )
        .unwrap();
        assert_eq!(
            config.sections[0].directories,
            vec![absolute("/home/test/Code/example"), absolute("/home/test"),]
        );
        assert_eq!(config.placement(&absolute("/Code/example")), None);
    }

    #[test]
    fn rejects_invalid_schema_names_paths_and_duplicates() {
        for invalid in [
            "not json",
            "{}",
            "null",
            r#"{"sections":{}}"#,
            r#"{"sections":[],"typo":true}"#,
            r#"{"sections":[{"name":"X"}]}"#,
            r#"{"sections":[{"name":"X","directories":[],"typo":true}]}"#,
            r#"{"sections":[{"name":"  ","directories":[]}]}"#,
            r#"{"sections":[{"name":"X\n","directories":[]}]}"#,
            r#"{"sections":[{"name":"X","directories":["relative"]}]}"#,
            r#"{"sections":[{"name":"X","directories":[""]}]}"#,
            r#"{"sections":[{"name":"X","directories":["~someone/path"]}]}"#,
            r#"{"sections":[{"name":"X","directories":[]},{"name":"X","directories":[]}]}"#,
        ] {
            assert!(
                Sections::parse(invalid.as_bytes()).is_err(),
                "accepted {invalid}"
            );
        }
        for invalid in [
            serde_json::json!({"sections": [{"name": "X", "directories": [absolute("/bad\0path")]}]}),
            serde_json::json!({"sections": [{"name": "X", "directories": [absolute("/a"), absolute("/a/./")]}]}),
            serde_json::json!({"sections": [
                {"name": "X", "directories": [absolute("/a")]},
                {"name": "Y", "directories": [absolute("/a/")]}
            ]}),
            serde_json::json!({"sections": [{"name": "X", "directories": [PathBuf::from("~/a"), absolute("/home/test/a")]}]}),
        ] {
            let bytes = serde_json::to_vec(&invalid).unwrap();
            assert!(
                Sections::parse_with_home(&bytes, Some(&absolute("/home/test"))).is_err(),
                "accepted {invalid}"
            );
        }
    }

    #[test]
    fn empty_sections_are_valid() {
        assert_eq!(
            Sections::parse(br#"{"sections":[]}"#).unwrap(),
            Sections::default()
        );
        assert!(Sections::parse(br#"{"sections":[{"name":"Empty","directories":[]}]}"#).is_ok());
    }

    #[test]
    fn loading_distinguishes_missing_invalid_and_unreadable_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sections.json");
        assert_eq!(Sections::load(&path).unwrap(), Sections::default());
        fs::write(&path, "broken").unwrap();
        assert!(Sections::load(&path).is_err());
        fs::write(&path, r#"{"sections":[]}"#).unwrap();
        assert_eq!(Sections::load(&path).unwrap(), Sections::default());
        assert!(Sections::load(dir.path()).is_err());
    }

    #[test]
    fn path_selection_prefers_existing_fallback_then_xdg() {
        let dir = tempfile::tempdir().unwrap();
        let xdg = dir.path().join("xdg");
        let home = dir.path().join("home");
        let primary = xdg.join("agentview/sections.json");
        let fallback = home.join(".config/agentview/sections.json");
        assert_eq!(
            Sections::config_path(Some(&xdg), Some(&home)),
            Some(primary.clone())
        );
        fs::create_dir_all(fallback.parent().unwrap()).unwrap();
        fs::write(&fallback, "{}").unwrap();
        assert_eq!(
            Sections::config_path(Some(&xdg), Some(&home)),
            Some(fallback.clone())
        );
        fs::create_dir_all(primary.parent().unwrap()).unwrap();
        fs::write(&primary, "{}").unwrap();
        assert_eq!(
            Sections::config_path(Some(&xdg), Some(&home)),
            Some(primary)
        );
        assert_eq!(Sections::config_path(None, Some(&home)), Some(fallback));
        assert_eq!(Sections::config_path(None, None), None);
    }
}
