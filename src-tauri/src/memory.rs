use crate::db::{Database, Memory};
use crate::security::slugify;
use chrono::{Local, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub const MEMORY_CATEGORIES: &[&str] = &["user", "preference", "project", "fact", "workflow"];

pub fn normalize_category(category: &str) -> String {
    let c = category.trim().to_lowercase();
    if MEMORY_CATEGORIES.contains(&c.as_str()) { c } else { "fact".into() }
}

pub fn category_title(category: &str) -> String {
    match category {
        "user" => "About you",
        "preference" => "Preferences",
        "project" => "Projects",
        "workflow" => "Workflows",
        _ => "Facts",
    }
    .to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MemoryGraphNode {
    pub id: String,
    pub label: String,
    /// note, category, project, or tag (an unresolved wiki link)
    pub kind: String,
    pub fact_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct MemoryGraphEdge {
    pub from: String,
    pub to: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemoryGraph {
    pub nodes: Vec<MemoryGraphNode>,
    pub edges: Vec<MemoryGraphEdge>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ObsidianExportResult {
    pub dir: String,
    pub files: usize,
    pub notes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ObsidianImportResult {
    pub folder: String,
    pub imported: usize,
    pub skipped: usize,
}

/// A short display title for a memory note (first non-empty line, markdown markers stripped).
pub fn note_title(text: &str) -> String {
    let first = text
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let stripped = Regex::new(r"^#{1,6}\s+").unwrap().replace(first, "").to_string();
    let stripped = Regex::new(r"^[-*+]\s+").unwrap().replace(&stripped, "").trim().to_string();
    let title = if stripped.is_empty() { "Note".to_string() } else { stripped };
    if title.chars().count() > 60 {
        let mut s: String = title.chars().take(59).collect();
        s.push('…');
        s
    } else {
        title
    }
}

/// Targets of Obsidian-style `[[Note]]` / `[[Note|alias]]` links, unique case-insensitively.
pub fn parse_wiki_links(text: &str) -> Vec<String> {
    let re = Regex::new(r"\[\[([^\[\]|]+)(?:\|[^\[\]]*)?\]\]").unwrap();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cap in re.captures_iter(text) {
        let target: String = cap[1].trim().chars().take(120).collect();
        if !target.is_empty() && seen.insert(target.to_lowercase()) {
            out.push(target);
        }
    }
    out
}

/// Builds the memory graph: one node per note, category and project hub, plus wikilink edges.
/// A [[wiki link]] that matches another note becomes an edge to that note; if nothing matches, it becomes a tag node.
/// The matching is intentionally fuzzy (title match first, then "does any note mention this"), because humans title notes badly.
pub fn build_memory_graph(facts: &[Memory]) -> MemoryGraph {
    let mut nodes: Vec<MemoryGraphNode> = Vec::new();
    let mut node_ids: HashSet<String> = HashSet::new();
    let mut edges: Vec<MemoryGraphEdge> = Vec::new();
    let mut edge_set: HashSet<MemoryGraphEdge> = HashSet::new();
    let notes: Vec<(&Memory, String)> = facts.iter().map(|f| (f, note_title(&f.text))).collect();

    let add_node = |node: MemoryGraphNode, nodes: &mut Vec<MemoryGraphNode>, ids: &mut HashSet<String>| {
        if ids.insert(node.id.clone()) {
            nodes.push(node);
        }
    };
    let add_edge = |edge: MemoryGraphEdge, edges: &mut Vec<MemoryGraphEdge>, set: &mut HashSet<MemoryGraphEdge>| {
        if set.insert(edge.clone()) {
            edges.push(edge);
        }
    };

    for (f, title) in &notes {
        add_node(MemoryGraphNode { id: format!("note:{}", f.id), label: title.clone(), kind: "note".into(), fact_id: Some(f.id) }, &mut nodes, &mut node_ids);
    }
    for (f, _) in &notes {
        let note_id = format!("note:{}", f.id);
        add_node(MemoryGraphNode { id: format!("cat:{}", f.category), label: category_title(&f.category), kind: "category".into(), fact_id: None }, &mut nodes, &mut node_ids);
        add_edge(MemoryGraphEdge { from: note_id.clone(), to: format!("cat:{}", f.category), label: "category".into() }, &mut edges, &mut edge_set);
        if !f.project.is_empty() {
            add_node(MemoryGraphNode { id: format!("proj:{}", f.project), label: f.project.clone(), kind: "project".into(), fact_id: None }, &mut nodes, &mut node_ids);
            add_edge(MemoryGraphEdge { from: note_id.clone(), to: format!("proj:{}", f.project), label: "project".into() }, &mut edges, &mut edge_set);
        }
        for target in parse_wiki_links(&f.text) {
            let match_note = notes.iter().find(|(other, other_title)| {
                other.id != f.id && (other_title.eq_ignore_ascii_case(&target) || other_title.to_lowercase().contains(&target.to_lowercase()))
            }).or_else(|| notes.iter().find(|(other, _)| other.id != f.id && other.text.to_lowercase().contains(&target.to_lowercase())));
            if let Some((other, _)) = match_note {
                add_edge(MemoryGraphEdge { from: note_id.clone(), to: format!("note:{}", other.id), label: "links".into() }, &mut edges, &mut edge_set);
            } else {
                let id = format!("tag:{}", slugify(&target));
                add_node(MemoryGraphNode { id: id.clone(), label: target, kind: "tag".into(), fact_id: None }, &mut nodes, &mut node_ids);
                add_edge(MemoryGraphEdge { from: note_id.clone(), to: id, label: "tag".into() }, &mut edges, &mut edge_set);
            }
        }
    }
    MemoryGraph { nodes, edges }
}

// Turn a note title into something safe to use as a filename on every OS. Boring, but so is data loss.
fn obsidian_file_name(title: &str) -> String {
    let re_bad = Regex::new(r#"[\\/:*?"<>|\[\]#^\x00-\x1f]"#).unwrap();
    let re_dots = Regex::new(r"\.{2,}").unwrap();
    let re_ws = Regex::new(r"\s+").unwrap();
    let s = re_bad.replace_all(title, " ");
    let s = re_dots.replace_all(&s, ".");
    let s = re_ws.replace_all(&s, " ");
    let s = s.trim().trim_matches('.').chars().take(80).collect::<String>();
    let s = s.trim().to_string();
    if s.is_empty() { "Note".into() } else { s }
}

fn date_from_ms(ms: i64) -> String {
    if ms <= 0 { return String::new(); }
    Local.timestamp_millis_opt(ms).single().map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// Writes one Markdown file per memory plus an index into `<vault>/Kelmis Memory/`.
pub fn obsidian_export(facts: &[Memory], vault_dir: &Path) -> Result<ObsidianExportResult, String> {
    if !vault_dir.is_dir() {
        return Err("Choose an existing folder for the Obsidian vault.".into());
    }
    let target: PathBuf = if vault_dir.file_name().and_then(|n| n.to_str()) == Some("Kelmis Memory") {
        vault_dir.to_path_buf()
    } else {
        vault_dir.join("Kelmis Memory")
    };
    fs::create_dir_all(&target).map_err(|e| format!("Could not create export folder: {e}"))?;

    let titles: Vec<(i64, String)> = facts.iter().map(|f| (f.id, note_title(&f.text))).collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (_, t) in &titles {
        *counts.entry(t.to_lowercase()).or_insert(0) += 1;
    }
    let mut file_names: HashMap<i64, String> = HashMap::new();
    for (id, title) in &titles {
        let base = obsidian_file_name(title);
        let unique = if counts.get(&title.to_lowercase()).copied().unwrap_or(0) > 1 { format!("{base} ({id})") } else { base };
        file_names.insert(*id, unique);
    }
    let mut by_title: HashMap<String, String> = HashMap::new();
    for (id, title) in &titles {
        by_title.insert(title.to_lowercase(), file_names.get(id).cloned().unwrap_or_else(|| "Note".into()));
    }
    let wiki = Regex::new(r"\[\[([^\[\]|]+)(?:\|([^\[\]]*))?\]\]").unwrap();
    let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
    let mut written = 0usize;

    for fact in facts {
        let title = note_title(&fact.text);
        let body = wiki.replace_all(&fact.text, |caps: &regex::Captures| {
            let target = caps[1].trim();
            let alias = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            let mapped = by_title.get(&target.to_lowercase()).cloned().or_else(|| {
                titles.iter().find(|(_, t)| t.to_lowercase().contains(&target.to_lowercase()) && !t.eq_ignore_ascii_case(&title))
                    .and_then(|(id, _)| file_names.get(id).cloned())
            }).unwrap_or_else(|| target.to_string());
            if alias.is_empty() { format!("[[{mapped}]]") } else { format!("[[{mapped}|{alias}]]") }
        }).to_string();
        let mut md = String::from("---\n");
        md.push_str(&format!("category: {}\n", fact.category));
        md.push_str(&format!("pinned: {}\n", fact.pinned));
        md.push_str(&format!("project: \"{}\"\n", fact.project.replace('"', "'")));
        md.push_str(&format!("nivora_id: {}\n", fact.id));
        let created = date_from_ms(fact.created);
        let updated = date_from_ms(fact.updated);
        if !created.is_empty() { md.push_str(&format!("created: {created}\n")); }
        if !updated.is_empty() { md.push_str(&format!("updated: {updated}\n")); }
        md.push_str("---\n\n");
        let trimmed = body.trim();
        if trimmed.starts_with('#') {
            md.push_str(trimmed);
            md.push('\n');
        } else {
            md.push_str(&format!("# {title}\n\n{trimmed}\n"));
        }
        let file = target.join(format!("{}.md", file_names.get(&fact.id).cloned().unwrap_or_else(|| "Note".into())));
        fs::write(&file, md).map_err(|e| format!("Could not write {}: {e}", file.display()))?;
        written += 1;
    }

    let mut index = String::from("# Kelmis Memory\n\n");
    index.push_str(&format!("Exported {now} from Kelmis. Each note is a separate file; wiki links connect the graph.\n"));
    for category in MEMORY_CATEGORIES {
        let list: Vec<&Memory> = facts.iter().filter(|f| f.category == *category).collect();
        if list.is_empty() { continue; }
        index.push_str(&format!("\n## {}\n\n", category_title(category)));
        for fact in list {
            let file = file_names.get(&fact.id).cloned().unwrap_or_else(|| "Note".into());
            let title = note_title(&fact.text);
            index.push_str(&format!("- [[{file}|{title}]]{}\n", if fact.pinned { " 📌" } else { "" }));
        }
    }
    if facts.is_empty() {
        index.push_str("\nNo memories saved yet.\n");
    }
    fs::write(target.join("Kelmis Memory.md"), index).map_err(|e| format!("Could not write index: {e}"))?;
    written += 1;
    Ok(ObsidianExportResult { dir: target.to_string_lossy().to_string(), files: written, notes: facts.len() })
}

// Tiny YAML-ish frontmatter parser: only flat `key: value` lines between --- markers, which is all we export.
// shortcut: no nested YAML — swap in a real parser if notes ever need lists or nested keys.
fn parse_frontmatter(raw: &str) -> (HashMap<String, String>, String) {
    let mut map = HashMap::new();
    let normalized = raw.replace("\r\n", "\n");
    if !normalized.starts_with("---\n") {
        return (map, normalized);
    }
    let rest = &normalized[4..];
    let (header, body) = if let Some(end) = rest.find("\n---\n") {
        (&rest[..end], rest[end + 5..].trim_start_matches('\n').to_string())
    } else if let Some(head) = rest.strip_suffix("\n---") {
        (head, String::new())
    } else {
        return (map, normalized);
    };
    for line in header.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let value = v.trim().trim_matches('"').trim_matches('\'').to_string();
            map.insert(k.trim().to_lowercase(), value);
        }
    }
    (map, body)
}

/// Imports Markdown notes from a folder (recursively, depth <= 4) as memories, skipping duplicates.
/// Duplicate check is "same trimmed text, case-insensitive" — good enough, and re-importing is a no-op.
pub fn obsidian_import(db: &Database, folder: &Path) -> Result<ObsidianImportResult, String> {
    if !folder.is_dir() {
        return Err("Choose an existing Obsidian folder to import.".into());
    }
    let existing: HashSet<String> = db.list_memories().into_iter().map(|m| m.text.trim().to_lowercase()).collect();
    let mut seen = existing;
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut count = 0usize;
    for entry in WalkDir::new(folder).max_depth(4).follow_links(false).into_iter().filter_entry(|e| {
        e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
    }).flatten() {
        if count >= 500 { break; }
        if !entry.file_type().is_file() { continue; }
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()) != Some("md".into()) { continue; }
        let meta = match fs::metadata(path) { Ok(m) => m, Err(_) => continue };
        if meta.len() > 512 * 1024 { skipped += 1; continue; }
        let raw = match fs::read_to_string(path) { Ok(r) => r, Err(_) => { skipped += 1; continue; } };
        let (fm, body) = parse_frontmatter(&raw);
        let body = body.trim().to_string();
        if body.is_empty() || body.starts_with("# Kelmis Memory") || body.starts_with("# PalmForge Memory") {
            skipped += 1;
            continue;
        }
        let key = body.to_lowercase();
        if !seen.insert(key) {
            skipped += 1;
            continue;
        }
        let category = normalize_category(fm.get("category").map(|s| s.as_str()).unwrap_or("fact"));
        let pinned = fm.get("pinned").map(|s| s.eq_ignore_ascii_case("true") || s == "1").unwrap_or(false);
        let project = fm.get("project").cloned().unwrap_or_default();
        db.add_memory(&body, &category, &project, pinned);
        imported += 1;
        count += 1;
    }
    Ok(ObsidianImportResult { folder: folder.to_string_lossy().to_string(), imported, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem(id: i64, text: &str, category: &str, project: &str, pinned: bool) -> Memory {
        Memory { id, text: text.into(), category: category.into(), project: project.into(), pinned, created: 1000, updated: 1000 }
    }

    #[test]
    fn extracts_titles_and_wiki_links() {
        assert_eq!(note_title("# Project setup\n\nDetails"), "Project setup");
        assert_eq!(note_title("- Prefer dark mode"), "Prefer dark mode");
        assert_eq!(note_title("   "), "Note");
        assert_eq!(parse_wiki_links("See [[Architecture]] and [[Roadmap|plan]] and [[architecture]]"), vec!["Architecture", "Roadmap"]);
        assert!(parse_wiki_links("no links").is_empty());
    }

    #[test]
    fn builds_graph_with_categories_projects_links_and_tags() {
        let facts = vec![
            mem(1, "# Architecture\nUse [[Roadmap]] and [[Nowhere]]", "project", "p1", false),
            mem(2, "# Roadmap\nShip v1", "preference", "", true),
            mem(3, "# Deploy\nSteps", "user", "", false),
        ];
        let graph = build_memory_graph(&facts);
        assert!(graph.nodes.iter().any(|n| n.id == "note:1" && n.label == "Architecture" && n.fact_id == Some(1)));
        assert!(graph.nodes.iter().any(|n| n.id == "cat:project" && n.kind == "category"));
        assert!(graph.nodes.iter().any(|n| n.id == "cat:preference"));
        assert!(graph.nodes.iter().any(|n| n.id == "proj:p1" && n.kind == "project"));
        assert!(graph.edges.iter().any(|e| e.from == "note:1" && e.to == "note:2" && e.label == "links"));
        assert!(graph.nodes.iter().any(|n| n.id == "tag:nowhere" && n.kind == "tag"));
        assert!(graph.edges.iter().any(|e| e.from == "note:1" && e.to == "tag:nowhere"));
        assert!(graph.edges.iter().any(|e| e.from == "note:1" && e.to == "cat:project"));
        assert!(graph.edges.iter().any(|e| e.from == "note:1" && e.to == "proj:p1"));
        let unique: HashSet<_> = graph.edges.iter().collect();
        assert_eq!(unique.len(), graph.edges.len());
    }

    #[test]
    fn exports_and_imports_obsidian_vault() {
        let vault = std::env::temp_dir().join(format!("nivora-vault-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&vault).unwrap();
        let facts = vec![
            mem(1, "# Architecture\nSee [[Roadmap]] and [[Unknown]]", "project", "p1", true),
            mem(2, "# Roadmap\nShip v1", "preference", "", false),
            mem(3, "Plain note without a heading", "fact", "", false),
            mem(4, "# Duplicate\nFirst copy", "fact", "", false),
            mem(5, "# Duplicate\nSecond copy", "fact", "", false),
            mem(6, "../evil/../name: with*chars?", "fact", "", false),
        ];
        let result = obsidian_export(&facts, &vault).unwrap();
        assert_eq!(result.notes, 6);
        assert_eq!(result.files, 7);
        let dir = PathBuf::from(&result.dir);
        assert!(dir.ends_with("Kelmis Memory"));
        let arch = fs::read_to_string(dir.join("Architecture.md")).unwrap();
        assert!(arch.starts_with("---\n"));
        assert!(arch.contains("category: project"));
        assert!(arch.contains("pinned: true"));
        assert!(arch.contains("nivora_id: 1"));
        assert!(arch.contains("[[Roadmap]]"));
        assert!(arch.contains("[[Unknown]]"));
        let plain = fs::read_to_string(dir.join("Plain note without a heading.md")).unwrap();
        assert!(plain.contains("# Plain note without a heading"));
        let index = fs::read_to_string(dir.join("Kelmis Memory.md")).unwrap();
        assert!(index.contains("[[Architecture|Architecture]]"));
        assert!(index.contains("[[Roadmap|Roadmap]]"));
        assert!(dir.join("Duplicate (4).md").exists());
        assert!(dir.join("Duplicate (5).md").exists());
        for entry in fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(!name.contains('/') && !name.contains("..") && !name.starts_with('.'));
            assert!(name.ends_with(".md"));
        }

        // Import into a fresh database: index and duplicates are skipped, frontmatter is parsed.
        let db = Database::open_in_memory().unwrap();
        let imported = obsidian_import(&db, &dir).unwrap();
        assert_eq!(imported.imported, 6);
        assert!(imported.skipped >= 1);
        let memories = db.list_memories();
        assert!(memories.iter().any(|m| m.text.starts_with("# Architecture") && m.category == "project" && m.pinned && m.project == "p1"));
        // Importing again imports nothing.
        let again = obsidian_import(&db, &dir).unwrap();
        assert_eq!(again.imported, 0);

        let _ = fs::remove_dir_all(&vault);
    }
}
