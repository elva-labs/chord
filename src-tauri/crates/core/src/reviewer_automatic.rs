//! Automatic review on one machine. Discovery builds an immutable list.
//! The agent reader ranks that list against the worker's in-memory pauses.
use super::{Failure, Pin, Route};
use crate::{command_effects::PROFILE_VERSION, command_review::VERSION, settings::Settings};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Admission requires the held-out report described in the Auto evaluation.
/// Cost is mean metered microdollars per command.
#[derive(Clone, Copy)]
pub(crate) struct Recommendation {
    route: &'static str,
    model: &'static str,
    pub digest: Option<&'static str>,
    policy: u32,
    rules: u32,
    p95_ms: u32,
    micro_usd: u32,
}

pub(crate) const RECOMMENDED: &[Recommendation] = &[];

fn current(row: &Recommendation) -> bool {
    row.policy == VERSION && row.rules == PROFILE_VERSION
}

pub(crate) fn has_recommendations() -> bool {
    RECOMMENDED.iter().any(current)
}

pub(crate) fn wanted(route: &str) -> bool {
    RECOMMENDED.iter().any(|r| current(r) && r.route == route)
}

fn badge(rows: &[Recommendation], route: &str, model: &str) -> Option<Recommendation> {
    rows.iter()
        .copied()
        .find(|r| current(r) && r.route == route && r.model == model)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Context {
    pub route: String,
    pub account: Option<String>,
}

/// A session may use the default directory on its own route and a
/// named login on another. An ambiguous directory is no preference.
pub(crate) fn session_account(
    accounts: &crate::settings::Accounts,
    route: &str,
    dirs: Option<&crate::account::Dirs>,
    directory: Option<&str>,
) -> Option<String> {
    let mut matching = accounts.list.iter().filter(|(_, a)| {
        if let Some(dirs) = dirs {
            return &a.directories == dirs && dirs.of(route) == directory;
        }
        directory.is_some() && a.directories.of(route) == directory
    });
    let (name, _) = matching.next()?;
    matching.next().is_none().then(|| name.clone())
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Choice {
    Rules,
    Automatic,
    Pinned { pin: Pin },
}

impl Choice {
    pub(crate) fn of(settings: &Settings) -> Self {
        match &settings.reviewer {
            Some(pin) => Self::Pinned { pin: pin.clone() },
            None if settings.reviewer_automatic => Self::Automatic,
            None => Self::Rules,
        }
    }
}

/// A grant names a login, never just the label of an account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub route: String,
    pub account: Option<String>,
    pub identity: String,
}

impl Grant {
    pub(crate) fn unchanged(&self, before: &Settings, after: &Settings) -> bool {
        if let Some(id) = self.route.strip_prefix("service:") {
            return before
                .reviewer_services
                .get(id)
                .zip(after.reviewer_services.get(id))
                .is_some_and(|(a, b)| a.binding() == b.binding());
        }
        let Some(name) = &self.account else {
            return true;
        };
        before
            .accounts
            .list
            .get(name)
            .zip(after.accounts.list.get(name))
            .is_some_and(|(a, b)| a.directories.of(&self.route) == b.directories.of(&self.route))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub choice: Option<Choice>,
    pub hosted: Option<Vec<Grant>>,
    pub hosted_before: Option<Vec<Grant>>,
}

#[derive(Serialize)]
pub struct Group {
    /// A failed listing can hide every model on an evaluated route.
    #[serde(skip)]
    has_recommendation: bool,
    #[serde(flatten)]
    pub route: Route,
    pub recommended: Vec<String>,
    pub grant: Option<Grant>,
    pub order: Option<usize>,
    pub limited: Vec<String>,
}

pub(crate) struct Candidate {
    pub pin: Pin,
    pub local: bool,
    order: Option<usize>,
    pub score: Recommendation,
    pub identity: String,
    limited: bool,
}

#[derive(Default)]
pub(crate) struct Catalogue {
    pub pending: bool,
    pub groups: Vec<Group>,
    pub candidates: Vec<Candidate>,
}

#[derive(Serialize)]
pub struct Pick {
    pub pin: Option<Pin>,
    pub reason: &'static str,
}

impl Catalogue {
    /// Back-off affects new requests only. A lost login, recommendation
    /// or permission also invalidates a request already sent.
    pub(crate) fn eligible(&self, pin: &Pin) -> Option<&Candidate> {
        self.candidates
            .iter()
            .find(|c| c.pin == *pin && !c.limited && (c.local || c.order.is_some()))
    }

    pub(crate) fn withdraws_from(&self, previous: &Self) -> bool {
        previous.candidates.iter().any(|old| {
            !old.limited
                && (old.local || old.order.is_some())
                && self
                    .eligible(&old.pin)
                    .is_none_or(|new| new.identity != old.identity || new.local != old.local)
        })
    }

    pub fn add(
        &mut self,
        route: Route,
        identity: Option<String>,
        hosted: &[Value],
        limited: Vec<String>,
        rows: &[Recommendation],
    ) {
        let grant = identity.map(|identity| Grant {
            route: route.route.clone(),
            account: route.account.clone(),
            identity,
        });
        let order = grant
            .as_ref()
            .and_then(|g| hosted.iter().position(|v| *v == serde_json::json!(g)));
        let mut recommended = Vec::new();
        for model in &route.models {
            let score = if let Some(digests) = &route.ollama {
                rows.iter().copied().find(|r| {
                    current(r)
                        && r.route == "ollama"
                        && r.model == model
                        && route.local_models.contains(model)
                        && r.digest.is_some()
                        && r.digest == digests.get(model).map(String::as_str)
                })
            } else if route.route.starts_with("service:") {
                None
            } else {
                badge(rows, &route.route, model).filter(|r| r.digest.is_none())
            };
            let Some(score) = score else {
                continue;
            };
            recommended.push(model.clone());
            let Some(g) = &grant else { continue };
            if route.unavailable.is_some() && route.failure != Some(Failure::Limited) {
                continue;
            }
            let pin = Pin {
                route: route.route.clone(),
                account: route.account.clone(),
                model: model.clone(),
                binding: route.binding.clone(),
            };
            self.candidates.push(Candidate {
                pin,
                local: route.local || route.local_models.contains(model),
                order,
                score,
                identity: g.identity.clone(),
                limited: limited.contains(model) || route.failure == Some(Failure::Limited),
            });
        }
        self.groups.push(Group {
            has_recommendation: !route.route.starts_with("service:")
                && rows
                    .iter()
                    .any(|r| current(r) && r.route == route.route && r.digest.is_none()),
            route,
            recommended,
            grant,
            order,
            limited,
        });
    }

    pub fn pick(&self, context: &Context, paused: impl Fn(&Pin) -> Option<Failure>) -> Pick {
        let hosted_tier = |route: &str, account: &Option<String>, order: usize| {
            if *account == context.account && (context.account.is_some() || route == context.route)
            {
                2
            } else {
                3 + order
            }
        };
        let blocked = self
            .groups
            .iter()
            .filter_map(|g| {
                if !g.has_recommendation {
                    return None;
                }
                let order = g.order?;
                let failure = g.route.failure?;
                failure.stops_hosted().then(|| {
                    (
                        hosted_tier(&g.route.route, &g.route.account, order),
                        failure,
                    )
                })
            })
            .min_by_key(|(tier, _)| *tier);
        let mut ranked = Vec::new();
        for c in &self.candidates {
            let tier = if c.local {
                usize::from(c.pin.route != context.route)
            } else if let Some(order) = c.order {
                hosted_tier(&c.pin.route, &c.pin.account, order)
            } else {
                continue;
            };
            ranked.push((tier, c));
        }
        ranked.sort_by_key(|(tier, c)| {
            (
                *tier,
                c.score.p95_ms,
                c.score.micro_usd,
                &c.pin.route,
                &c.pin.account,
                &c.pin.model,
            )
        });
        for (tier, c) in ranked {
            let failure = blocked
                .filter(|(first, _)| tier >= *first)
                .map(|(_, why)| why)
                .or_else(|| paused(&c.pin));
            if !c.local && failure == Some(Failure::TimedOut) {
                return Pick {
                    pin: None,
                    reason: "The preferred hosted reviewer timed out.",
                };
            }
            if !c.local && failure == Some(Failure::Unavailable) {
                return Pick {
                    pin: None,
                    reason: "The hosted reviewer failed for an unknown reason.",
                };
            }
            if c.limited || failure == Some(Failure::Limited) {
                if c.local {
                    continue;
                }
                return Pick {
                    pin: None,
                    reason: "The preferred hosted account has reached its limit.",
                };
            }
            if failure.is_some() {
                continue;
            }
            let reason = match tier {
                0 => "Recommended local model on the session’s route.",
                1 => "Recommended local model.",
                2 => "Recommended hosted model on the session’s enabled account.",
                _ => "Recommended hosted model in your account order.",
            };
            return Pick {
                pin: Some(c.pin.clone()),
                reason,
            };
        }
        Pick {
            pin: None,
            reason: if self.candidates.is_empty() && !has_recommendations() {
                "No model is recommended yet."
            } else {
                "No recommended reviewer is available on an enabled route."
            },
        }
    }
}

/// A settings read can observe a loss without consuming its notice.
#[derive(Default)]
pub(crate) struct Outages {
    last: HashMap<Context, Pin>,
    told: HashSet<(String, Option<String>)>,
}

impl Outages {
    pub fn last(&self, context: &Context) -> Option<&Pin> {
        self.last.get(context)
    }

    pub fn observe(
        &mut self,
        context: &Context,
        pin: Option<&Pin>,
        announce: bool,
    ) -> (Option<Pin>, bool) {
        if let Some(pin) = pin {
            self.last.insert(context.clone(), pin.clone());
            self.told.remove(&(pin.route.clone(), pin.account.clone()));
            return (None, false);
        }
        let last = self.last.get(context).or_else(|| {
            if !context.route.is_empty() {
                return None;
            }
            self.last
                .values()
                .filter(|pin| {
                    self.told
                        .contains(&(pin.route.clone(), pin.account.clone()))
                })
                .min_by_key(|pin| (&pin.route, &pin.account, &pin.model))
        });
        let Some(last) = last else {
            return (None, false);
        };
        let news = announce && self.told.insert((last.route.clone(), last.account.clone()));
        (Some(last.clone()), news)
    }
}

#[cfg(test)]
#[path = "reviewer_automatic_tests.rs"]
pub(crate) mod tests;
