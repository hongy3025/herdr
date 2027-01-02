//! Attention is a client view; neither visibility nor membership is an agent command.

use super::aggregate_navigation::{cached_endpoint_snapshots, CachedEndpointSnapshot};
use super::{ClientEndpointStatus, ClientShellEndpoint, ClientShellSnapshot, PaneChoice};
use crate::api::schema::AgentStatus;
use crate::protocol::{ClientShellAgent, ClientShellPane, ClientShellTab, ClientShellWorkspace};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AttentionCounts {
    pub(super) blocked: usize,
    pub(super) done: usize,
}

impl AttentionCounts {
    pub(super) fn total(self) -> usize {
        self.blocked + self.done
    }
}

pub(super) struct AttentionRow<'a> {
    pub(super) endpoint: CachedEndpointSnapshot<'a>,
    pub(super) agent: &'a ClientShellAgent,
    pub(super) pane: &'a ClientShellPane,
    pub(super) workspace: Option<&'a ClientShellWorkspace>,
    pub(super) tab: Option<&'a ClientShellTab>,
}

fn pending(status: AgentStatus) -> bool {
    matches!(status, AgentStatus::Blocked | AgentStatus::Done)
}

fn is_agent_pane(agent: &ClientShellAgent, pane: &ClientShellPane) -> bool {
    agent.pane_id == pane.pane_id
        && agent.workspace_id == pane.workspace_id
        && agent.tab_id == pane.tab_id
}

fn for_each_attending_pane<'a>(
    snapshot: &'a ClientShellSnapshot,
    mut visit: impl FnMut(&'a ClientShellAgent, &'a ClientShellPane),
) {
    let mut agents = snapshot
        .agents
        .iter()
        .filter(|agent| pending(agent.agent_status));
    let Some(first) = agents.next() else {
        return;
    };
    let Some(second) = agents.next() else {
        if let Some(pane) = snapshot
            .panes
            .iter()
            .find(|pane| is_agent_pane(first, pane))
        {
            visit(first, pane);
        }
        return;
    };
    let mut panes: HashMap<_, _> = snapshot
        .panes
        .iter()
        .map(|pane| (pane.pane_id.as_str(), pane))
        .collect();
    for agent in [first, second].into_iter().chain(agents) {
        let id = agent.pane_id.as_str();
        if let Some(&pane) = panes.get(id).filter(|pane| is_agent_pane(agent, pane)) {
            panes.remove(id);
            visit(agent, pane);
        }
    }
}

pub(super) fn attention_counts(snapshot: &ClientShellSnapshot) -> AttentionCounts {
    let mut counts = AttentionCounts::default();
    for_each_attending_pane(snapshot, |agent, _| {
        if agent.agent_status == AgentStatus::Blocked {
            counts.blocked += 1;
        } else {
            counts.done += 1;
        }
    });
    counts
}

pub(super) fn counts_for(endpoint: &ClientShellEndpoint) -> AttentionCounts {
    if endpoint.status == ClientEndpointStatus::Online && endpoint.snapshot.is_some() {
        endpoint.agent_presentation.attention
    } else {
        AttentionCounts::default()
    }
}

pub(super) fn attention_total(endpoints: &[ClientShellEndpoint]) -> usize {
    endpoints
        .iter()
        .map(|endpoint| counts_for(endpoint).total())
        .sum()
}

pub(super) fn attention_rows(endpoints: &[ClientShellEndpoint]) -> Vec<AttentionRow<'_>> {
    let mut blocked = Vec::new();
    let mut done = Vec::new();
    for endpoint in cached_endpoint_snapshots(endpoints).filter(|endpoint| !endpoint.stale()) {
        let total = endpoints[endpoint.endpoint_index]
            .agent_presentation
            .attention
            .total();
        if total == 0 {
            continue;
        }
        let indexes = (total > 1).then(|| {
            let workspaces: HashMap<_, _> = endpoint
                .snapshot
                .workspaces
                .iter()
                .map(|workspace| (workspace.workspace_id.as_str(), workspace))
                .collect();
            let tabs: HashMap<_, _> = endpoint
                .snapshot
                .tabs
                .iter()
                .map(|tab| (tab.tab_id.as_str(), tab))
                .collect();
            (workspaces, tabs)
        });
        for_each_attending_pane(endpoint.snapshot, |agent, pane| {
            let (workspace, tab) = match &indexes {
                Some((workspaces, tabs)) => (
                    workspaces.get(pane.workspace_id.as_str()).copied(),
                    tabs.get(pane.tab_id.as_str()).copied(),
                ),
                None => (
                    endpoint
                        .snapshot
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.workspace_id == pane.workspace_id),
                    endpoint
                        .snapshot
                        .tabs
                        .iter()
                        .find(|tab| tab.tab_id == pane.tab_id),
                ),
            };
            let row = AttentionRow {
                endpoint,
                agent,
                pane,
                workspace,
                tab,
            };
            if agent.agent_status == AgentStatus::Blocked {
                blocked.push(row);
            } else {
                done.push(row);
            }
        });
    }
    blocked.extend(done);
    blocked
}

pub(super) fn contains_choice(endpoints: &[ClientShellEndpoint], choice: &PaneChoice) -> bool {
    endpoints
        .iter()
        .find(|endpoint| endpoint.endpoint_id == choice.key.endpoint_id)
        .filter(|endpoint| {
            endpoint.status == ClientEndpointStatus::Online
                && endpoint.snapshot_generation == choice.generation
        })
        .and_then(|endpoint| endpoint.snapshot.as_deref())
        .is_some_and(|snapshot| {
            snapshot.boot_id == choice.key.boot_id
                && snapshot.agents.iter().any(|agent| {
                    pending(agent.agent_status)
                        && agent.pane_id == choice.key.pane_id
                        && agent.workspace_id == choice.workspace_id
                        && agent.tab_id == choice.tab_id
                })
                && snapshot.panes.iter().any(|pane| {
                    pane.pane_id == choice.key.pane_id
                        && pane.workspace_id == choice.workspace_id
                        && pane.tab_id == choice.tab_id
                })
        })
}
