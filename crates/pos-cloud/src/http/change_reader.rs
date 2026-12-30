// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a check of a chain's pending changes compares a store through
//! ([ADR-0382](../../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)
//! decision 1): the compiles of `POST /admin/config/preview`, over authoring read once for the chain.

use std::collections::VecDeque;
use std::sync::Arc;

use axum::response::Response;
use pos_proto::ids::{StoreId, TenantId};
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;

use super::config_drafts::DraftNodes;
use super::config_publish::{StoreDocument, written_nodes};
use super::settings::{SettingsCompile, SettingsPlan};
use super::store_groups::{BatchNode, BatchNodePlan};
use crate::change_checks::{Boxed, ChainAuthoring, ChainReader, Found, FoundChange};
use crate::config_tree::{ConfigLevel, ConfigTreeState, ConfigTreeStore};

/// The nodes compiled in a way of their own: a menu by the one a store runs, and the settings by their own
/// publish.
const MENU: &str = "menu";
const SETTINGS: &str = "settings";

/// How many menus' compiled books are kept while a chain is compared. A chain whose stores run more
/// menus compiles the one asked for longest ago again.
const MENUS_KEPT: usize = 8;
/// The longest refusal kept for a store, in bytes read and characters kept.
const REFUSAL_BYTES: usize = 64 * 1024;
const REFUSAL_CHARS: usize = 500;

/// Reads chains' authoring for [`crate::scheduling::Activator`].
#[derive(Clone)]
pub struct ChangeReader<Cfg> {
    config_trees: Cfg,
    nodes: Vec<Arc<dyn BatchNode>>,
    settings: Arc<dyn SettingsCompile>,
    drafts: DraftNodes,
}

impl<Cfg> std::fmt::Debug for ChangeReader<Cfg> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChangeReader")
            .finish_non_exhaustive()
    }
}

impl<Cfg> ChangeReader<Cfg> {
    /// Over the same nodes, settings and drafts the preview compiles.
    #[must_use]
    pub fn new(
        config_trees: Cfg,
        nodes: Vec<Arc<dyn BatchNode>>,
        settings: Arc<dyn SettingsCompile>,
        drafts: DraftNodes,
    ) -> Self {
        Self {
            config_trees,
            nodes,
            settings,
            drafts,
        }
    }

    fn node(&self, key: &str) -> Option<&dyn BatchNode> {
        self.nodes
            .iter()
            .find(|node| node.key() == key)
            .map(AsRef::as_ref)
    }
}

/// A node compiled from the chain's authoring, read once.
struct ChainNode<'a> {
    key: &'a str,
    /// Whether the chain has authored nothing of a node whose publish refuses an empty list.
    nothing_authored: bool,
    /// The plan, or the refusal its publish answers at every store.
    plan: Result<Box<dyn BatchNodePlan + 'a>, String>,
}

/// The kept menu plans, the one asked for longest ago first.
type Menus<'a> = VecDeque<(String, Arc<MenuPlan<'a>>)>;
type MenuPlan<'a> = Result<Box<dyn BatchNodePlan + 'a>, String>;

/// A chain's authoring, read once, and the reader the rest is asked of store by store.
struct Chain<'a, Cfg> {
    reader: &'a ChangeReader<Cfg>,
    tenant_id: TenantId,
    asked: &'a [String],
    compiled: Vec<ChainNode<'a>>,
    settings: Option<Box<dyn SettingsPlan + 'a>>,
    menus: Mutex<Menus<'a>>,
}

/// What a publish would write, before it is compared with what the store runs.
struct Candidate {
    node: String,
    level: ConfigLevel,
    nodes: Vec<(String, serde_json::Value)>,
}

/// Why a compile answered no nodes.
enum Refusal {
    /// The publish would be refused, in its own words.
    Refused(String),
    /// A store it reads from did not answer.
    Trouble(String),
}

/// The nodes a compile answered, `None` where there is nothing to publish.
type Compiled = Result<Option<Vec<(String, serde_json::Value)>>, Refusal>;

/// The words of a refusal the publish routes answer with, and whether it is trouble rather than a
/// rule: a rule answers below `500`.
async fn refusal_of(response: Response) -> Refusal {
    let trouble = response.status().is_server_error();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), REFUSAL_BYTES)
        .await
        .unwrap_or_default();
    let words = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|body| Some(body.pointer("/error/message")?.as_str()?.to_owned()))
        .unwrap_or_else(|| status.to_string());
    if trouble {
        Refusal::Trouble(words)
    } else {
        Refusal::Refused(shortened(&words))
    }
}

fn shortened(words: &str) -> String {
    words.chars().take(REFUSAL_CHARS).collect()
}

/// A plan or its refusal; `Err` for trouble.
async fn planned<'a>(
    plan: Result<Box<dyn BatchNodePlan + 'a>, Response>,
) -> Result<MenuPlan<'a>, String> {
    match plan {
        Ok(plan) => Ok(Ok(plan)),
        Err(response) => match refusal_of(response).await {
            Refusal::Refused(words) => Ok(Err(words)),
            Refusal::Trouble(words) => Err(words),
        },
    }
}

impl<Cfg> ChainReader for ChangeReader<Cfg>
where
    Cfg: ConfigTreeStore + Send + Sync,
{
    fn read<'a>(
        &'a self,
        tenant_id: TenantId,
        nodes: &'a [String],
    ) -> Boxed<'a, Result<Box<dyn ChainAuthoring + 'a>, String>> {
        Box::pin(async move {
            let mut compiled = Vec::new();
            let mut settings = None;
            for key in nodes {
                if key == SETTINGS {
                    settings = match self.settings.plan(tenant_id).await {
                        Ok(plan) => Some(plan),
                        Err(response) => {
                            let (Refusal::Refused(words) | Refusal::Trouble(words)) =
                                refusal_of(response).await;
                            return Err(words);
                        }
                    };
                    continue;
                }
                // A menu is planned when a store that runs it is reached, and a draft is the store's.
                if key == MENU || self.drafts.compile_of(key).is_some() {
                    continue;
                }
                let node = self
                    .node(key)
                    .ok_or_else(|| format!("no compile is registered for the node {key}"))?;
                let nothing_authored = match node.nothing_authored(tenant_id).await {
                    Ok(nothing) => nothing,
                    Err(response) => {
                        let (Refusal::Refused(words) | Refusal::Trouble(words)) =
                            refusal_of(response).await;
                        return Err(words);
                    }
                };
                compiled.push(ChainNode {
                    key,
                    nothing_authored,
                    plan: planned(
                        node.plan_to_compare(tenant_id, &serde_json::Value::Null)
                            .await,
                    )
                    .await?,
                });
            }
            Ok(Box::new(Chain {
                reader: self,
                tenant_id,
                asked: nodes,
                compiled,
                settings,
                menus: Mutex::new(VecDeque::new()),
            }) as Box<dyn ChainAuthoring + 'a>)
        })
    }
}

impl<Cfg> ChainAuthoring for Chain<'_, Cfg>
where
    Cfg: ConfigTreeStore + Send + Sync,
{
    fn compare(&self, store_id: StoreId) -> Boxed<'_, Result<Vec<FoundChange>, String>> {
        Box::pin(async move {
            // The current version and no older one: a check compares with what the store runs now.
            let tree = self
                .reader
                .config_trees
                .load_for_sync(self.tenant_id, store_id, None)
                .await
                .map_err(|error| error.to_string())?
                .map(|versioned| Arc::new(versioned.record));
            let mut candidates = Vec::new();
            let mut found = Vec::new();
            let mut keep = |node: &str, level, compiled: Compiled| match compiled {
                Ok(Some(nodes)) => {
                    candidates.push(Candidate {
                        node: node.to_owned(),
                        level,
                        nodes,
                    });
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(Refusal::Refused(words)) => {
                    found.push(FoundChange {
                        node: node.to_owned(),
                        found: Found::Refused(words),
                    });
                    Ok(())
                }
                Err(Refusal::Trouble(words)) => Err(words),
            };
            for node in &self.compiled {
                let compiled = self.compiled_node(node, store_id, tree.as_deref()).await;
                keep(node.key, ConfigLevel::Store, compiled)?;
            }
            if self.asked.iter().any(|node| node == MENU) {
                let compiled = self.menu(store_id, tree.as_deref()).await;
                keep(MENU, ConfigLevel::Store, compiled)?;
            }
            if let Some(settings) = &self.settings {
                let compiled = match settings.compile(store_id, tree.as_deref()).await {
                    Ok(nodes) => Ok(Some(nodes)),
                    Err(response) => Err(refusal_of(response).await),
                };
                keep(SETTINGS, ConfigLevel::Tenant, compiled)?;
            }
            for draft in self
                .reader
                .drafts
                .store()
                .list(self.tenant_id, store_id)
                .await
                .map_err(|error| error.to_string())?
            {
                let Some(compile) = self
                    .reader
                    .drafts
                    .compile_of(&draft.node)
                    .filter(|_| self.asked.contains(&draft.node))
                else {
                    continue;
                };
                let compiled = match compile.compile(self.tenant_id, store_id, &draft.body).await {
                    Ok(nodes) => Ok(Some(nodes)),
                    Err(response) => Err(refusal_of(response).await),
                };
                keep(&draft.node, ConfigLevel::Store, compiled)?;
            }
            // Composing and comparing whole documents is work for a processor, and this task shares its
            // threads with the requests.
            let compared = tokio::task::spawn_blocking(move || {
                let mut document = StoreDocument::of(tree.as_deref());
                candidates
                    .into_iter()
                    .filter_map(|candidate| compared(tree.as_deref(), &mut document, candidate))
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|error| error.to_string())?;
            found.extend(compared);
            Ok(found)
        })
    }
}

impl<Cfg> Chain<'_, Cfg> {
    /// The nodes one chain-wide node writes at a store, or `None` where there is nothing to publish.
    async fn compiled_node(
        &self,
        node: &ChainNode<'_>,
        store_id: StoreId,
        tree: Option<&ConfigTreeState>,
    ) -> Compiled {
        let held = tree.is_some_and(|tree| {
            tree.layers
                .iter()
                .any(|layer| layer.get(node.key).is_some())
        });
        if node.nothing_authored && !held {
            return Ok(None);
        }
        composed(&node.plan, store_id, tree).await.map(Some)
    }

    /// The menu the store's node names, compiled for it; `None` for a store whose node names none, which
    /// the Menu screen decides (ADR-0267 decision 4).
    async fn menu(&self, store_id: StoreId, tree: Option<&ConfigTreeState>) -> Compiled {
        // The narrowest layer that names one, which is what the composed document holds.
        let menu_id = tree.and_then(|tree| {
            let mut layers = tree.layers.iter().rev();
            layers.find_map(|layer| Some(layer.pointer("/menu/menu_id")?.as_str()?.to_owned()))
        });
        let Some(menu_id) = menu_id else {
            return Ok(None);
        };
        let plan = self.menu_plan(&menu_id).await.map_err(Refusal::Trouble)?;
        composed(&plan, store_id, tree).await.map(Some)
    }

    /// The plan of one menu, compiled the first time a store asks for it.
    async fn menu_plan(&self, menu_id: &str) -> Result<Arc<MenuPlan<'_>>, String> {
        let mut menus = self.menus.lock().await;
        if let Some((_, plan)) = menus.iter().find(|(kept, _)| kept == menu_id) {
            return Ok(Arc::clone(plan));
        }
        let node = self
            .reader
            .node(MENU)
            .ok_or_else(|| "no compile is registered for the menu".to_owned())?;
        let arguments = serde_json::json!({ "menu_id": menu_id });
        let plan = Arc::new(planned(node.plan_to_compare(self.tenant_id, &arguments).await).await?);
        if menus.len() >= MENUS_KEPT {
            menus.pop_front();
        }
        menus.push_back((menu_id.to_owned(), Arc::clone(&plan)));
        Ok(plan)
    }
}

/// What a plan writes at one store, with what rides along with it.
async fn composed(
    plan: &MenuPlan<'_>,
    store_id: StoreId,
    tree: Option<&ConfigTreeState>,
) -> Result<Vec<(String, serde_json::Value)>, Refusal> {
    let plan = match plan {
        Ok(plan) => plan,
        Err(words) => return Err(Refusal::Refused(words.clone())),
    };
    let mut nodes = match plan.compile_on(store_id, tree).await {
        Ok(nodes) => nodes,
        Err(response) => return Err(refusal_of(response).await),
    };
    let _left_behind = plan.compose_on(store_id, tree, &mut nodes);
    Ok(nodes)
}

/// What publishing `candidate` would change, or `None` when nothing.
fn compared(
    tree: Option<&ConfigTreeState>,
    document: &mut StoreDocument<'_>,
    candidate: Candidate,
) -> Option<FoundChange> {
    let Candidate { node, level, nodes } = candidate;
    let nodes = written_nodes(tree, level, nodes);
    let found = match document.preview(level, &nodes) {
        Ok(preview) if preview.unchanged => return None,
        Ok(preview) => Found::Change {
            digest: digest_of(&nodes),
            fields: preview.diff.as_object().map_or(0, serde_json::Map::len),
        },
        Err(violations) => Found::Refused(shortened(&violations.join("; "))),
    };
    Some(FoundChange { node, found })
}

/// The digest an apply compares before it writes: SHA-256, in hexadecimal, of the nodes a publish writes,
/// each after its key, in key order.
fn digest_of(nodes: &[(String, serde_json::Value)]) -> String {
    use std::fmt::Write as _;
    let mut in_order: Vec<_> = nodes.iter().collect();
    in_order.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut hasher = Sha256::new();
    for (key, value) in in_order {
        // A JSON string ends at its quote, so a key cannot run into its value.
        hasher.update(serde_json::Value::from(key.as_str()).to_string());
        hasher.update(value.to_string());
    }
    let mut hex = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
