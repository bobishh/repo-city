//! A saved import projection is identified by its endpoints and import, independent of layout.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

use super::{FileLinks, Link};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub path: String,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: Endpoint,
    pub to: Endpoint,
    pub import: String,
    pub symbol: Option<String>,
    pub before: bool,
    pub exact: bool,
}

impl Edge {
    pub fn from_link(path: &str, before: bool, link: &Link) -> Option<Self> {
        let destination = link.destination.as_ref()?;
        Some(Self {
            from: Endpoint {
                path: path.into(),
                line: link.line,
            },
            to: Endpoint {
                path: destination.path.clone(),
                line: destination.line,
            },
            import: link.import.clone(),
            symbol: link.symbol.clone(),
            before,
            exact: destination.exact,
        })
    }

    fn same_import(&self, other: &Self) -> bool {
        self.before == other.before
            && self.from.path == other.from.path
            && self.to.path == other.to.path
            && self.import == other.import
            && self.symbol == other.symbol
    }
}

#[derive(Clone, Debug)]
pub struct Stop {
    pub at: Endpoint,
    pub edge: usize,
    pub transit: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    edges: Vec<Edge>,
}

impl Saved {
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn contains(&self, edge: &Edge) -> bool {
        self.edges.iter().any(|saved| saved.same_import(edge))
    }

    pub fn set(&mut self, edge: Edge, saved: bool) -> bool {
        let current = self
            .edges
            .iter()
            .position(|existing| existing.same_import(&edge));
        match (current, saved) {
            (None, true) => self.edges.push(edge),
            (Some(index), false) => {
                self.edges.remove(index);
            }
            _ => return false,
        }
        true
    }

    pub fn update_locations(&mut self, file: &FileLinks, before: bool) -> bool {
        let mut changed = false;
        for resolved in file
            .links
            .iter()
            .filter_map(|link| Edge::from_link(&file.path, before, link))
        {
            if let Some(saved) = self
                .edges
                .iter_mut()
                .find(|saved| saved.same_import(&resolved))
                && *saved != resolved
            {
                *saved = resolved;
                changed = true;
            }
        }
        changed
    }

    pub fn route(&self, start: Option<&str>, before: bool) -> Vec<Stop> {
        let mut outgoing = HashMap::<&str, VecDeque<usize>>::new();
        for (index, edge) in self
            .edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| edge.before == before)
        {
            outgoing
                .entry(&edge.from.path)
                .or_default()
                .push_back(index);
        }
        let preferred = start.and_then(|path| {
            outgoing
                .get(path)
                .and_then(|edges| edges.front().copied())
                .or_else(|| {
                    self.edges
                        .iter()
                        .position(|edge| edge.before == before && edge.to.path == path)
                })
        });
        let mut route = Vec::new();
        for root in preferred.into_iter().chain(0..self.edges.len()) {
            let edge = &self.edges[root];
            if edge.before != before
                || outgoing
                    .get(edge.from.path.as_str())
                    .is_none_or(VecDeque::is_empty)
            {
                continue;
            }
            let first = route.len();
            route.push(Stop {
                at: edge.from.clone(),
                edge: root,
                transit: false,
            });
            let mut chain = vec![first];
            while let Some(&current) = chain.last() {
                let path = route[current].at.path.as_str();
                if let Some(edge) = outgoing.get_mut(path).and_then(VecDeque::pop_front) {
                    chain.push(route.len());
                    route.push(Stop {
                        at: self.edges[edge].to.clone(),
                        edge,
                        transit: false,
                    });
                } else {
                    chain.pop();
                    if let Some(&parent) = chain.last() {
                        route.push(Stop {
                            at: route[parent].at.clone(),
                            edge: route[current].edge,
                            transit: true,
                        });
                    }
                }
            }
            while route.last().is_some_and(|stop| stop.transit) {
                route.pop();
            }
        }
        route
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: &str, to: &str) -> Edge {
        Edge {
            from: Endpoint {
                path: from.into(),
                line: 2,
            },
            to: Endpoint {
                path: to.into(),
                line: 4,
            },
            import: to.into(),
            symbol: None,
            before: false,
            exact: true,
        }
    }

    #[test]
    fn saved_connections_follow_every_branch_and_can_be_removed() {
        let mut saved = Saved::default();
        let [first, second, cycle] = [
            edge("app.ts", "api.ts"),
            edge("app.ts", "view.ts"),
            edge("api.ts", "app.ts"),
        ];
        assert!(saved.set(first, true));
        assert!(saved.set(second.clone(), true));
        assert!(saved.set(cycle, true));
        let route = saved.route(Some("app.ts"), false);
        assert_eq!(
            route
                .iter()
                .filter(|stop| !stop.transit)
                .map(|stop| stop.at.path.as_str())
                .collect::<Vec<_>>(),
            ["app.ts", "api.ts", "app.ts", "view.ts"]
        );
        assert!(saved.set(second.clone(), false));
        assert!(!saved.contains(&second));
        assert!(
            saved
                .route(Some("app.ts"), false)
                .iter()
                .all(|stop| stop.at.path != "view.ts")
        );
    }
}
