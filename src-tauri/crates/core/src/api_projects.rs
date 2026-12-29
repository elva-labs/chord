//! A window reports the folders it has open on this machine. A plugin
//! serves all windows, but only the local one chooses desktop projects.
use super::Core;
use crate::hub::ClientId;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const KEEP: Duration = Duration::from_secs(12 * 60 * 60);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Reporter {
    Named(String),
    Anonymous(ClientId),
}

impl Reporter {
    fn new(id: ClientId, name: String) -> Self {
        if name.is_empty() {
            Self::Anonymous(id)
        } else {
            Self::Named(name)
        }
    }
}

struct Report {
    paths: Vec<String>,
    away: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Reports {
    window: Vec<String>,
    clients: BTreeMap<Reporter, Report>,
    publishing: bool,
    pending: bool,
}

impl Reports {
    fn all(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.window
            .iter()
            .chain(self.clients.values().flat_map(|report| &report.paths))
            .filter(|path| seen.insert(*path))
            .cloned()
            .collect()
    }
}

impl Core {
    /// A daemon has no window of its own.
    pub(crate) fn open_projects(&self) -> Vec<PathBuf> {
        let reports = self.project_reports.lock().expect("project reports");
        let paths = if self.daemon {
            reports.all()
        } else {
            reports.window.clone()
        };
        paths
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .collect()
    }

    pub fn plugin_projects(&self, paths: Vec<String>) -> Result<(), String> {
        self.report_projects(None, paths)
    }

    pub(crate) fn report_projects(
        &self,
        client: Option<ClientId>,
        paths: Vec<String>,
    ) -> Result<(), String> {
        let plugins = self.plugins()?;
        let mut reports = self.project_reports.lock().expect("project reports");
        if let Some(id) = client {
            let key = Reporter::new(id, crate::caller::current().unwrap_or_default().client);
            if paths.is_empty() {
                reports.clients.remove(&key);
            } else {
                reports.clients.insert(key, Report { paths, away: None });
            }
        } else {
            reports.window = paths;
        }
        let adopted = (client.is_none() && !self.sessions_held.window_tells())
            .then(|| reports.window.clone());
        self.publish_projects(reports, plugins);
        if let Some(paths) = adopted {
            self.phone_adopted(&paths);
        }
        Ok(())
    }

    pub(crate) fn expire_projects(&self, now: Instant, present: Vec<(ClientId, String)>) {
        let present: std::collections::BTreeSet<_> = present
            .into_iter()
            .map(|(id, name)| Reporter::new(id, name))
            .collect();
        let mut reports = self.project_reports.lock().expect("project reports");
        let mut changed = false;
        let mut busy = None;
        reports.clients.retain(|key, report| {
            if present.contains(key) {
                report.away = None;
            } else if now.saturating_duration_since(*report.away.get_or_insert(now)) >= KEEP {
                let roots = busy.get_or_insert_with(|| self.running_projects());
                let before = report.paths.len();
                report
                    .paths
                    .retain(|path| dunce::canonicalize(path).is_ok_and(|p| roots.contains(&p)));
                changed |= before != report.paths.len();
            }
            !report.paths.is_empty()
        });
        if changed {
            if let Some(plugins) = &self.plugins {
                self.publish_projects(reports, plugins);
            }
        }
    }

    fn running_projects(&self) -> HashSet<PathBuf> {
        let mut roots = HashSet::new();
        for id in self.integrated.ids() {
            if let Ok(run) = self.run(&id) {
                for path in std::iter::once(run.project).chain(run.cwd) {
                    roots.extend(crate::git::main_worktree(&path));
                    roots.extend(dunce::canonicalize(path));
                }
            }
        }
        roots
    }

    fn publish_projects<'a>(
        &'a self,
        mut reports: std::sync::MutexGuard<'a, Reports>,
        plugins: &crate::plugins::Plugins,
    ) {
        let mut all = reports.all();
        if crate::conversation_policy::ENABLED {
            let roots = all
                .iter()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .filter_map(|p| dunce::canonicalize(p).ok())
                .filter(|p| p.is_dir())
                .collect();
            *self.integrated.projects.lock().expect("open projects") = roots;
        }
        // A plugin event can itself disconnect a slow reader. Publish in
        // order without holding the reports lock while calling out.
        if reports.publishing {
            reports.pending = true;
            return;
        }
        reports.publishing = true;
        loop {
            drop(reports);
            plugins.set_projects(all);
            reports = self.project_reports.lock().expect("project reports");
            if !std::mem::take(&mut reports.pending) {
                reports.publishing = false;
                return;
            }
            all = reports.all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::Hub, protocol::Request, scratch::Scratch};
    use std::sync::Arc;

    #[test]
    fn reconnect_replaces_the_report_and_abandoned_projects_expire() {
        let home = Scratch::new("project-reports");
        let hub = Hub::new(Default::default());
        let core = Arc::new(Core::with_store(
            hub.clone(),
            Some(home.to_path_buf()),
            crate::adapter::Registry::for_test(vec![]),
            true,
        ));
        hub.know_core(&core);
        let join = |name: &str| {
            hub.join(
                Box::new(std::io::sink()),
                None,
                None,
                crate::hub::Hello {
                    who: crate::caller::By {
                        client: name.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                |_| None,
            )
            .0
        };
        let (a, b) = (join("a"), join("b"));
        let [one, shared, two] = ["one", "shared", "two"].map(|name| home.join(name));
        let report = |client, paths: &[&PathBuf]| {
            hub.serve(
                &core,
                client,
                Request {
                    id: 1,
                    method: "plugin_projects".into(),
                    params: serde_json::json!({"paths":paths}),
                },
            )
        };
        report(a, &[&one, &shared]);
        report(b, &[&shared, &two]);
        assert_eq!(
            core.open_projects(),
            [one.clone(), shared.clone(), two.clone()]
        );
        report(b, &[&two]);
        assert_eq!(
            core.open_projects(),
            [one.clone(), shared.clone(), two.clone()]
        );
        hub.leave(a);
        let again = join("a");
        assert_eq!(
            core.open_projects(),
            [one.clone(), shared.clone(), two.clone()]
        );
        report(again, &[&shared]);
        report(a, &[&one]);
        assert_eq!(core.open_projects(), [shared.clone(), two.clone()]);
        hub.leave(b);
        let now = Instant::now();
        for time in [now, now + KEEP] {
            core.expire_projects(time, vec![(again, "a".into())]);
        }
        assert_eq!(core.open_projects(), [shared]);
        report(again, &[]);
        assert!(core.open_projects().is_empty());
        hub.leave(again);
    }

    #[test]
    fn policy_roots_change_while_plugins_are_busy() {
        let home = Scratch::new("projects-busy");
        let core = Core::in_home(Hub::new(Default::default()), home.to_path_buf());
        core.project_reports.lock().unwrap().publishing = true;
        core.report_projects(Some(1), vec![home.to_string_lossy().into_owned()])
            .unwrap();
        assert_eq!(
            *core.integrated.projects.lock().unwrap(),
            [dunce::canonicalize(&home).unwrap()]
        );
        assert!(core.open_projects().is_empty());
    }
}
