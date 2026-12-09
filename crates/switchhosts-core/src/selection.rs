use std::collections::{HashMap, HashSet};

use crate::model::{FolderMode, HostsNode, NodeKind};
use crate::CoreError;

pub use crate::model::flatten_nodes;

pub fn find_node<'a>(nodes: &'a [HostsNode], id: &str) -> Option<&'a HostsNode> {
    nodes.iter().find_map(|node| {
        if node.id == id {
            Some(node)
        } else {
            node.children().and_then(|children| find_node(children, id))
        }
    })
}

pub fn find_node_mut<'a>(nodes: &'a mut [HostsNode], id: &str) -> Option<&'a mut HostsNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(children) = node.children_mut() {
            if let Some(found) = find_node_mut(children, id) {
                return Some(found);
            }
        }
    }
    None
}

pub fn parent_id_of(nodes: &[HostsNode], id: &str) -> Option<String> {
    fn walk(nodes: &[HostsNode], id: &str, parent: Option<&str>) -> Option<String> {
        for node in nodes {
            if node.id == id {
                return parent.map(str::to_owned);
            }
            if let Some(children) = node.children() {
                if let Some(found) = walk(children, id, Some(&node.id)) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(nodes, id, None)
}

pub fn insert_node(nodes: &mut Vec<HostsNode>, node: HostsNode, parent_id: Option<&str>) {
    if let Some(parent_id) = parent_id {
        if let Some(parent) = find_node_mut(nodes, parent_id) {
            if let Some(children) = parent.children_mut() {
                children.push(node);
                return;
            }
        }
    }
    nodes.push(node);
}

pub fn remove_node(nodes: &mut Vec<HostsNode>, id: &str) -> Option<HostsNode> {
    if let Some(index) = nodes.iter().position(|node| node.id == id) {
        return Some(nodes.remove(index));
    }
    for node in nodes {
        if let Some(children) = node.children_mut() {
            if let Some(removed) = remove_node(children, id) {
                return Some(removed);
            }
        }
    }
    None
}

/// Resolve the ordered, unique leaves selected for application.
///
/// Group references are expanded regardless of a referenced leaf's own switch.
/// Folders do not contribute content themselves; their enabled descendants are
/// visited independently, matching SwitchHosts' folder semantics.
pub fn enabled_leaf_ids(nodes: &[HostsNode]) -> Vec<String> {
    let flat = flatten_nodes(nodes);
    let by_id: HashMap<&str, &HostsNode> =
        flat.iter().map(|node| (node.id.as_str(), *node)).collect();
    let mut visited = HashSet::new();
    let mut out = Vec::new();

    fn visit(
        id: &str,
        by_id: &HashMap<&str, &HostsNode>,
        visited: &mut HashSet<String>,
        out: &mut Vec<String>,
    ) {
        if !visited.insert(id.to_string()) {
            return;
        }
        let Some(node) = by_id.get(id) else {
            return;
        };
        match &node.kind {
            NodeKind::Local | NodeKind::Remote { .. } => out.push(id.to_string()),
            NodeKind::Group { include } => {
                for child_id in include {
                    visit(child_id, by_id, visited, out);
                }
            }
            NodeKind::Folder { .. } => {}
        }
    }

    for node in flat {
        if node.on {
            visit(&node.id, &by_id, &mut visited, &mut out);
        }
    }
    out
}

pub fn set_node_enabled(
    nodes: &mut Vec<HostsNode>,
    id: &str,
    enabled: bool,
    global_single_choice: bool,
) -> Result<(), CoreError> {
    let path = node_path(nodes, id).ok_or_else(|| CoreError::NodeNotFound(id.to_string()))?;
    let parent_mode = if path.len() > 1 {
        node_at(nodes, &path[..path.len() - 1])
            .and_then(|parent| match &parent.kind {
                NodeKind::Folder { folder_mode, .. } => Some(*folder_mode),
                _ => None,
            })
            .unwrap_or(FolderMode::Inherit)
    } else {
        FolderMode::Inherit
    };
    let single_choice = matches!(parent_mode, FolderMode::Single)
        || (matches!(parent_mode, FolderMode::Inherit) && global_single_choice);

    {
        let node =
            node_at_mut(nodes, &path).ok_or_else(|| CoreError::NodeNotFound(id.to_string()))?;
        node.on = enabled;
        if matches!(node.kind, NodeKind::Folder { .. }) {
            cascade_folder(node, enabled);
        }
    }

    if enabled && single_choice {
        let selected_index = *path.last().expect("non-empty node path");
        if path.len() == 1 {
            for (index, sibling) in nodes.iter_mut().enumerate() {
                if index != selected_index {
                    sibling.on = false;
                    cascade_folder(sibling, false);
                }
            }
        } else if let Some(siblings) =
            node_at_mut(nodes, &path[..path.len() - 1]).and_then(HostsNode::children_mut)
        {
            for (index, sibling) in siblings.iter_mut().enumerate() {
                if index != selected_index {
                    sibling.on = false;
                    cascade_folder(sibling, false);
                }
            }
        }
    }

    if path.len() > 1 {
        reconcile_ancestors(nodes, &path);
    }
    Ok(())
}

fn cascade_folder(node: &mut HostsNode, enabled: bool) {
    let NodeKind::Folder {
        folder_mode,
        children,
    } = &mut node.kind
    else {
        return;
    };
    if *folder_mode == FolderMode::Single {
        return;
    }
    for child in children {
        child.on = enabled;
        cascade_folder(child, enabled);
    }
}

fn reconcile_ancestors(nodes: &mut Vec<HostsNode>, path: &[usize]) {
    for depth in (1..path.len()).rev() {
        let parent_path = &path[..depth];
        let child_index = path[depth];
        let Some(parent) = node_at_mut(nodes, parent_path) else {
            return;
        };
        let next_on = match &parent.kind {
            NodeKind::Folder {
                folder_mode,
                children,
            } if *folder_mode != FolderMode::Single => {
                let child_on = children
                    .get(child_index)
                    .map(|child| child.on)
                    .unwrap_or(false);
                Some(if child_on {
                    children.iter().all(|child| child.on)
                } else {
                    false
                })
            }
            NodeKind::Folder { .. } => None,
            _ => return,
        };
        if let Some(next_on) = next_on {
            parent.on = next_on;
        }
    }
}

fn node_path(nodes: &[HostsNode], id: &str) -> Option<Vec<usize>> {
    fn walk(nodes: &[HostsNode], id: &str, path: &mut Vec<usize>) -> bool {
        for (index, node) in nodes.iter().enumerate() {
            path.push(index);
            if node.id == id {
                return true;
            }
            if let Some(children) = node.children() {
                if walk(children, id, path) {
                    return true;
                }
            }
            path.pop();
        }
        false
    }
    let mut path = Vec::new();
    walk(nodes, id, &mut path).then_some(path)
}

fn node_at<'a>(nodes: &'a [HostsNode], path: &[usize]) -> Option<&'a HostsNode> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        node_at(node.children()?, rest)
    }
}

fn node_at_mut<'a>(nodes: &'a mut [HostsNode], path: &[usize]) -> Option<&'a mut HostsNode> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get_mut(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        node_at_mut(node.children_mut()?, rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(id: &str, on: bool) -> HostsNode {
        HostsNode {
            id: id.into(),
            title: id.into(),
            on,
            kind: NodeKind::Local,
        }
    }

    fn folder(id: &str, mode: FolderMode, children: Vec<HostsNode>) -> HostsNode {
        HostsNode {
            id: id.into(),
            title: id.into(),
            on: false,
            kind: NodeKind::Folder {
                folder_mode: mode,
                children,
            },
        }
    }

    #[test]
    fn selection_is_ordered_unique_and_group_members_ignore_their_switches() {
        let nodes = vec![
            folder(
                "f",
                FolderMode::Multi,
                vec![leaf("a", true), leaf("b", false)],
            ),
            HostsNode {
                id: "g".into(),
                title: "g".into(),
                on: true,
                kind: NodeKind::Group {
                    include: vec!["b".into(), "a".into(), "g".into(), "missing".into()],
                },
            },
        ];
        assert_eq!(enabled_leaf_ids(&nodes), ["a", "b"]);
    }

    #[test]
    fn multi_choice_folder_cascades_and_reconciles_parents() {
        let mut nodes = vec![folder(
            "f",
            FolderMode::Multi,
            vec![leaf("a", false), leaf("b", false)],
        )];
        set_node_enabled(&mut nodes, "f", true, false).unwrap();
        assert!(nodes[0].on);
        assert!(nodes[0].children().unwrap().iter().all(|child| child.on));
        set_node_enabled(&mut nodes, "a", false, false).unwrap();
        assert!(!nodes[0].on);
        assert_eq!(enabled_leaf_ids(&nodes), ["b"]);
    }

    #[test]
    fn single_choice_folder_turns_siblings_off() {
        let mut nodes = vec![folder(
            "f",
            FolderMode::Single,
            vec![leaf("a", true), leaf("b", false)],
        )];
        set_node_enabled(&mut nodes, "b", true, false).unwrap();
        assert!(!nodes[0].children().unwrap()[0].on);
        assert!(nodes[0].children().unwrap()[1].on);
        assert_eq!(enabled_leaf_ids(&nodes), ["b"]);
    }
}
