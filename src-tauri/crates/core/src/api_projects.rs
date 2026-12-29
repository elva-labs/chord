//! A window reports the folders it has open on this machine. A plugin
//! serves all windows, but only the local one chooses desktop projects.
use super::Core;
use crate::hub::ClientId;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Reports {
    window: Vec<String>,
    clients: BTreeMap<ClientId, Vec<String>>,
    publishing: bool,
    pending: bool,
}

impl Reports {
    fn all(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.window
            .iter()
            .chain(self.clients.values().flatten())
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
        if client.is_none() {
            self.phone_adopted(&paths);
        }
        let mut reports = self.project_reports.lock().expect("project reports");
        match client {
            None => reports.window = paths,
            Some(id) if paths.is_empty() => {
                if reports.clients.remove(&id).is_none() {
                    return Ok(());
                }
            }
            Some(id) => {
                reports.clients.insert(id, paths);
            }
        }
        // A plugin event can itself disconnect a slow reader. Publish in
        // order without holding the reports lock while calling out.
        if reports.publishing {
            reports.pending = true;
            return Ok(());
        }
        reports.publishing = true;
        loop {
            let all = reports.all();
            drop(reports);
            if crate::conversation_policy::ENABLED {
                let roots = self
                    .open_projects()
                    .iter()
                    .filter_map(|p| dunce::canonicalize(p).ok())
                    .filter(|p| p.is_dir())
                    .collect();
                *self.integrated.projects.lock().expect("open projects") = roots;
            }
            plugins.set_projects(all);
            reports = self.project_reports.lock().expect("project reports");
            if !std::mem::take(&mut reports.pending) {
                reports.publishing = false;
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::Hub, protocol::Request, scratch::Scratch};
    use std::sync::Arc;

    #[test]
    fn overlapping_reports_end_with_their_connections() {
        let home = Scratch::new("project-reports");
        let hub = Hub::new(Default::default());
        let core = Arc::new(Core::with_store(
            hub.clone(),
            Some(home.to_path_buf()),
            crate::adapter::Registry::for_test(vec![]),
            true,
        ));
        hub.know_core(&core);
        let join = || hub.connect(Box::new(std::io::sink()), None, None).0;
        let (a, b) = (join(), join());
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
        assert_eq!(core.open_projects().as_slice(), std::slice::from_ref(&two));
        report(a, &[&one]);
        assert_eq!(core.open_projects(), [two]);
        hub.leave(b);
        assert!(core.open_projects().is_empty());
    }
}
