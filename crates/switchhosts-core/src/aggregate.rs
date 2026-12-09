use std::collections::{BTreeMap, HashSet};

use crate::model::HostsNode;
use crate::selection::enabled_leaf_ids;
use crate::CoreResult;

pub fn aggregate_entries(
    nodes: &[HostsNode],
    entries: &BTreeMap<String, String>,
    deduplicate: bool,
) -> CoreResult<String> {
    let mut chunks = Vec::new();
    for id in enabled_leaf_ids(nodes) {
        if let Some(content) = entries.get(&id) {
            let normalized = normalize_source(content).trim().to_string();
            if !normalized.is_empty() {
                chunks.push(normalized);
            }
        }
    }
    let mut content = chunks.join("\n\n");
    if deduplicate {
        content = remove_duplicate_records(&content);
    }
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    Ok(content)
}

pub fn normalize_source(content: &str) -> String {
    let lf = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut result = String::with_capacity(lf.len());
    for line in lf.split_inclusive('\n') {
        let rest = line.trim_start_matches([' ', '\t', '\u{feff}']);
        let prefix = &line[..line.len() - rest.len()];
        result.extend(prefix.chars().filter(|character| *character != '\u{feff}'));
        result.push_str(rest);
    }
    result
}

struct ParsedLine {
    ip: String,
    domains: Vec<String>,
    comment: String,
}

fn parse_line(line: &str) -> ParsedLine {
    let (content, comment) = match line.split_once('#') {
        Some((before, after)) => (before, after.trim().to_string()),
        None => (line, String::new()),
    };
    let normalized = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut parts = normalized.split(' ').filter(|part| !part.is_empty());
    ParsedLine {
        ip: parts.next().unwrap_or_default().to_string(),
        domains: parts.map(str::to_owned).collect(),
        comment,
    }
}

fn format_line(ip: &str, domains: &[String], comment: &str) -> String {
    let mut parts = Vec::new();
    if !ip.is_empty() {
        parts.push(ip.to_string());
    }
    if !domains.is_empty() {
        parts.push(domains.join(" "));
    }
    if !comment.is_empty() {
        parts.push(format!("# {comment}"));
    }
    parts.join(" ").trim().to_string()
}

pub fn remove_duplicate_records(content: &str) -> String {
    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    for line in content.split('\n') {
        let parsed = parse_line(line);
        if parsed.ip.is_empty() || parsed.domains.is_empty() {
            lines.push(line.to_string());
            continue;
        }
        let ip_version = if parsed.ip.contains(':') { 6 } else { 4 };
        let mut accepted = Vec::new();
        let mut repeated = Vec::new();
        for domain in parsed.domains {
            if seen.insert(format!("{domain}_{ip_version}")) {
                accepted.push(domain);
            } else {
                repeated.push(domain);
            }
        }
        if !accepted.is_empty() {
            lines.push(format_line(&parsed.ip, &accepted, &parsed.comment));
        }
        if !repeated.is_empty() {
            lines.push(format!(
                "# invalid hosts (repeated): {}",
                format_line(&parsed.ip, &repeated, "")
            ));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NodeKind;

    fn local(id: &str, on: bool) -> HostsNode {
        HostsNode {
            id: id.into(),
            title: id.into(),
            on,
            kind: NodeKind::Local,
        }
    }

    #[test]
    fn aggregate_joins_enabled_sources_and_cleans_boms() {
        let nodes = vec![local("a", true), local("b", true), local("c", false)];
        let entries = BTreeMap::from([
            ("a".into(), "\u{feff}10.0.0.1 a.test\r\n".into()),
            ("b".into(), "10.0.0.2 b.test\n".into()),
            ("c".into(), "10.0.0.3 c.test\n".into()),
        ]);
        let content = aggregate_entries(&nodes, &entries, false).unwrap();
        assert_eq!(content, "10.0.0.1 a.test\n\n10.0.0.2 b.test\n");
    }

    #[test]
    fn de_duplicates_domains_without_merging_ipv4_and_ipv6() {
        let input = "1.1.1.1 a.test b.test\n2.2.2.2 a.test\n::1 a.test\n";
        let output = remove_duplicate_records(input);
        assert!(output.contains("1.1.1.1 a.test b.test"));
        assert!(output.contains("# invalid hosts (repeated): 2.2.2.2 a.test"));
        assert!(output.contains("::1 a.test"));
    }
}
