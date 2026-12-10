//! Local macOS presentation only. Never enumerates Chrome tabs or adopts one.
use crate::process::{CommandRequest, CommandRunner, ProcessRunner};
use crate::work_view::{Scope, WorkRoots, WorkViewStore};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Tab {
    launch: String,
    window: String,
    id: String,
}

#[derive(Deserialize, Serialize)]
struct Artifact {
    session: String,
    url: Url,
    tab: Option<Tab>, // None means defer the next open until All Sessions.
}

struct Registry {
    path: PathBuf,
    entries: Vec<Artifact>,
}

trait Browser {
    fn create(&self, foreground: bool) -> Result<Tab>;
    fn open(&self, tab: &Tab, url: &Url, foreground: bool, new_tab: bool) -> Result<bool>;
    fn close(&self, tab: &Tab, url: &Url) -> Result<bool>;
}

struct Chrome;

impl Chrome {
    fn run(&self, action: &str, args: &[&str]) -> Result<String> {
        let mut request = CommandRequest::new(
            "/usr/bin/osascript",
            [
                "-e",
                include_str!("private_artifacts.applescript"),
                "--",
                action,
            ]
            .into_iter()
            .chain(args.iter().copied())
            .map(str::to_owned)
            .collect(),
        );
        request.timeout = Duration::from_secs(8);
        let output = ProcessRunner
            .run(&request)
            .context("Chrome Automation failed")?;
        if output.status != 0 {
            bail!("Chrome Automation failed: {}", output.stderr_lossy());
        }
        Ok(output.stdout_text()?.trim().to_owned())
    }

    fn act(&self, action: &str, tab: &Tab, url: &Url, foreground: bool) -> Result<bool> {
        let flag = if foreground { "yes" } else { "no" };
        // App routes can change within the same owned tab. Require the full
        // origin plus slash, so other ports and lookalike hosts never match.
        let scope = if action == "close" && matches!(url.scheme(), "http" | "https") {
            format!("{}/", url.origin().ascii_serialization())
        } else {
            String::new()
        };
        match self
            .run(
                action,
                &[
                    &tab.launch,
                    &tab.window,
                    &tab.id,
                    url.as_str(),
                    flag,
                    &scope,
                ],
            )?
            .as_str()
        {
            "ok" => Ok(true),
            "gone" => Ok(false),
            _ => bail!("unexpected Chrome Automation reply"),
        }
    }
}

impl Browser for Chrome {
    fn create(&self, foreground: bool) -> Result<Tab> {
        let reply = self.run("create", &[if foreground { "yes" } else { "no" }])?;
        let fields: Vec<_> = reply.split_whitespace().collect();
        let [launch, window, id] = fields.as_slice() else {
            bail!("Chrome did not return the managed tab identity");
        };
        Ok(Tab {
            launch: (*launch).into(),
            window: (*window).into(),
            id: (*id).into(),
        })
    }

    fn open(&self, tab: &Tab, url: &Url, foreground: bool, new_tab: bool) -> Result<bool> {
        self.act(
            if new_tab { "navigate" } else { "reload" },
            tab,
            url,
            foreground,
        )
    }

    fn close(&self, tab: &Tab, url: &Url) -> Result<bool> {
        self.act("close", tab, url, false)
    }
}

impl Registry {
    fn load(store: &WorkViewStore) -> Result<Self> {
        let path = store.0.with_file_name("private-artifacts.json");
        let entries = match std::fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).context("invalid private artifact registry")?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self { path, entries })
    }

    fn save(&self) -> Result<()> {
        crate::fs_util::write_private_json(&self.path, &self.entries)
    }

    fn request(
        &mut self,
        browser: &impl Browser,
        session: &str,
        url: Url,
        work_only: bool,
        foreground: bool,
    ) -> Result<()> {
        let index = match self
            .entries
            .iter()
            .position(|entry| entry.session == session && entry.url == url)
        {
            Some(index) => index,
            None => {
                self.entries.push(Artifact {
                    session: session.to_owned(),
                    url,
                    tab: None,
                });
                self.save()?;
                self.entries.len() - 1
            }
        };
        if work_only {
            // A prior failed toggle may have left a live tab. Retry that close.
            if let Some(tab) = &self.entries[index].tab {
                browser.close(tab, &self.entries[index].url)?;
                self.entries[index].tab = None;
                self.save()?;
            }
            return Ok(());
        }
        self.show(browser, index, foreground)
    }

    fn show(&mut self, browser: &impl Browser, index: usize, foreground: bool) -> Result<()> {
        let entry = &self.entries[index];
        if let Some(tab) = &entry.tab {
            if browser.open(tab, &entry.url, foreground, false)? {
                return Ok(());
            }
        }
        // Persist ownership before exposing the file in Chrome. If the write
        // fails, the new tab stays blank and no private page can escape tracking.
        let tab = browser.create(foreground)?;
        self.entries[index].tab = Some(tab.clone());
        self.save()?;
        if !browser.open(&tab, &self.entries[index].url, foreground, true)? {
            self.entries[index].tab = None;
            self.save()?;
            bail!("the new Chrome tab disappeared before the artifact opened");
        }
        Ok(())
    }

    fn apply(&mut self, browser: &impl Browser, work_only: bool) -> Result<()> {
        let mut first_error = None;
        let mut index = 0;
        while index < self.entries.len() {
            let entry = &self.entries[index];
            let result = match (work_only, &entry.tab) {
                (true, Some(tab)) => match browser.close(tab, &entry.url) {
                    Ok(true) => {
                        self.entries[index].tab = None;
                        self.save()
                    }
                    Ok(false) => {
                        // Already closed, navigated away, or from a past Chrome
                        // launch. Toggling back should not resurrect that tab.
                        self.entries.remove(index);
                        self.save()?;
                        continue;
                    }
                    Err(error) => Err(error),
                },
                (false, None) => self.show(browser, index, false),
                _ => Ok(()),
            };
            if let Err(error) = result {
                first_error.get_or_insert(error);
            }
            index += 1;
        }
        first_error.map_or(Ok(()), Err)
    }
}

fn local_url(path: &Path) -> Result<Url> {
    let path = path
        .canonicalize()
        .context("artifact file does not exist")?;
    if !path.is_file()
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["html", "htm", "svg"]
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
    {
        bail!("expected a local HTML or SVG file");
    }
    Url::from_file_path(path).map_err(|_| anyhow::anyhow!("invalid local artifact path"))
}

fn target_url(target: &Path) -> Result<Url> {
    if let Some(value) = target.to_str().filter(|value| value.contains("://")) {
        let url = Url::parse(value).context("invalid app URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            || !url.username().is_empty()
            || url.password().is_some()
        {
            bail!("expected a loopback HTTP or HTTPS URL");
        }
        return Ok(url);
    }
    local_url(target)
}

/// Return false to let the caller's existing open behavior handle work files.
pub fn open(opencode: &str, session: &str, path: &Path, foreground: bool) -> Result<bool> {
    let url = target_url(path)?;
    let directory = crate::adapters::opencode_db::artifact_session_directory(opencode, session)?;
    if WorkRoots::load_default()?.contains(&directory) {
        return Ok(false);
    }
    let store = WorkViewStore::load_default()?;
    store.with_lock(|| {
        Registry::load(&store)?.request(
            &Chrome,
            session,
            url,
            store.read()? == Scope::Work,
            foreground,
        )
    })?;
    Ok(true)
}

/// Serialize global mode changes with opening private artifacts, so an open
/// racing the toggle is either closed by it or never shown in the first place.
pub fn set_mode(store: &WorkViewStore, next: impl FnOnce(Scope) -> Scope) -> Result<Scope> {
    store.with_lock(|| {
        let scope = next(store.read()?);
        store.set(scope)?;
        // Private pages belong to the personal side, so only Work-only hides them.
        Registry::load(store)?.apply(&Chrome, scope == Scope::Work).context(
            "desktop mode changed, but Chrome artifacts did not all update; rerun 'view work', 'view personal' or 'view all' to retry",
        )?;
        Ok(scope)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    #[test]
    fn app_urls_keep_route_and_accept_only_loopback_http() {
        for input in [
            "http://127.0.0.1:8765/a?x=1#top",
            "https://localhost:9000/",
            "http://[::1]:8765/",
        ] {
            assert_eq!(target_url(Path::new(input)).unwrap().as_str(), input);
        }
        for input in [
            "http://localhost.example/",
            "http://192.168.1.1/",
            "ftp://localhost/",
            "http://u:p@localhost/",
            "http://localhost@evil.example/",
        ] {
            assert!(target_url(Path::new(input)).is_err(), "{input}");
        }
    }

    #[derive(Default)]
    struct FakeChrome {
        sequence: Cell<usize>,
        tabs: RefCell<BTreeMap<String, Option<Url>>>,
        blocked: Cell<bool>,
    }

    impl Browser for FakeChrome {
        fn create(&self, _foreground: bool) -> Result<Tab> {
            self.sequence.set(self.sequence.get() + 1);
            let id = self.sequence.get().to_string();
            self.tabs.borrow_mut().insert(id.clone(), None);
            Ok(Tab {
                launch: "launch".into(),
                window: id.clone(),
                id,
            })
        }

        fn open(&self, tab: &Tab, url: &Url, _foreground: bool, new_tab: bool) -> Result<bool> {
            let mut tabs = self.tabs.borrow_mut();
            let Some(current) = tabs.get_mut(&tab.id) else {
                return Ok(false);
            };
            if !(current.as_ref() == Some(url) || new_tab && current.is_none()) {
                return Ok(false);
            }
            *current = Some(url.clone());
            Ok(true)
        }

        fn close(&self, tab: &Tab, url: &Url) -> Result<bool> {
            if self.blocked.get() {
                bail!("Automation refused");
            }
            let mut tabs = self.tabs.borrow_mut();
            if tabs.get(&tab.id) != Some(&Some(url.clone())) {
                return Ok(false);
            }
            tabs.remove(&tab.id);
            Ok(true)
        }
    }

    #[test]
    fn defers_dedupes_and_restores_without_touching_unrelated_tabs() {
        let dir = tempfile::tempdir().unwrap();
        let store = WorkViewStore(dir.path().join("work.json"));
        let path = dir.path().join("My #1?.HtMl");
        std::fs::write(&path, "synthetic").unwrap();
        let url = local_url(&path).unwrap();
        assert!(url.as_str().ends_with("My%20%231%3F.HtMl"));
        let browser = FakeChrome::default();
        browser
            .tabs
            .borrow_mut()
            .insert("unrelated".into(), Some(url.clone()));

        let mut registry = Registry::load(&store).unwrap();
        registry
            .request(&browser, "ses_private", url.clone(), true, true)
            .unwrap();
        registry
            .request(&browser, "ses_private", url.clone(), true, true)
            .unwrap();
        assert_eq!(browser.sequence.get(), 0);
        let mut registry = Registry::load(&store).unwrap();
        registry.apply(&browser, false).unwrap();
        registry
            .request(&browser, "ses_private", url.clone(), false, true)
            .unwrap();
        assert_eq!(browser.sequence.get(), 1);

        browser.blocked.set(true);
        assert!(registry.apply(&browser, true).is_err());
        assert!(Registry::load(&store).unwrap().entries[0].tab.is_some());
        browser.blocked.set(false);
        registry.apply(&browser, true).unwrap();
        assert_eq!(
            *browser.tabs.borrow(),
            BTreeMap::from([("unrelated".into(), Some(url))])
        );
        registry.apply(&browser, false).unwrap();
        assert_eq!(browser.tabs.borrow().len(), 2);
        assert_eq!(browser.sequence.get(), 2);
    }

    #[test]
    fn does_not_reopen_tabs_that_were_navigated_away_or_manually_closed() {
        let dir = tempfile::tempdir().unwrap();
        let store = WorkViewStore(dir.path().join("work.json"));
        let mut registry = Registry::load(&store).unwrap();
        let browser = FakeChrome::default();
        let url = Url::parse("file:///private.html").unwrap();
        registry
            .request(&browser, "ses_one", url.clone(), false, false)
            .unwrap();
        registry
            .request(&browser, "ses_two", url, false, false)
            .unwrap();
        let unrelated = Url::parse("https://example.invalid").unwrap();
        browser
            .tabs
            .borrow_mut()
            .insert("1".into(), Some(unrelated.clone()));
        browser.tabs.borrow_mut().remove("2");
        registry.apply(&browser, true).unwrap();
        registry.apply(&browser, false).unwrap();
        assert!(registry.entries.is_empty());
        assert_eq!(
            *browser.tabs.borrow(),
            BTreeMap::from([("1".into(), Some(unrelated))])
        );
    }
}
