use super::catalog::{Catalog, Destination, Document};
use pkms_org::{graph::resolve_file_link_path_with_home, parser::Link};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub(super) struct Edge<'a> {
    pub source: Destination<'a>,
    pub kind: &'static str,
    pub declared_target: String,
    pub target: Option<Destination<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Destination<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<Asset>,
}

#[derive(Serialize)]
pub(super) struct Asset {
    pub path: PathBuf,
    pub fragment: Option<String>,
}

type Location<'a> = (&'a Document<'a>, usize);

pub(super) fn collect<'a>(catalog: &'a Catalog<'a>, home: Option<&Path>) -> Vec<Edge<'a>> {
    let documents = &catalog.documents;
    let mut ids = HashMap::<(&Path, &str), Option<Location<'a>>>::new();
    let mut paths = HashMap::new();
    for doc in documents {
        paths.entry(doc.path.as_path()).or_insert(doc);
        for (id, line) in doc.id_entries() {
            ids.entry((&doc.source.root, id))
                .and_modify(|previous| {
                    if previous.is_some_and(|(other, other_line)| {
                        other.path != doc.path || other_line != line
                    }) {
                        *previous = None;
                    }
                })
                .or_insert(Some((doc, line)));
        }
    }

    let mut edges = Vec::new();
    let mut seen_files = std::collections::HashSet::new();
    for doc in documents {
        if !seen_files.insert((&doc.source.root, &doc.path)) {
            continue;
        }
        if !is_org(doc) {
            continue;
        }
        for (line, link) in pkms_org::parser::parse_located_links(&doc.text) {
            let (declared_target, target) = match &link {
                Link::Internal(id) => {
                    let target = match ids.get(&(doc.source.root.as_path(), id.as_str())) {
                        Some(Some((target, line))) => Ok(target.destination(*line, Some(id))),
                        Some(None) => Err("ambiguous Org ID in the owning source"),
                        None => Err("Org ID unavailable in the owning source"),
                    };
                    (format!("id:{id}"), target)
                }
                Link::File(raw) => {
                    let pdf = raw.strip_prefix("pdf:");
                    let file = pdf.unwrap_or(raw);
                    if pkms_org::link_check::is_ssh_file_target(file) {
                        continue;
                    }
                    let declared = if pdf.is_some() || raw.starts_with("org:") {
                        raw.to_string()
                    } else {
                        format!("file:{raw}")
                    };
                    let (file_path, section, org_search) =
                        if let Some((path, section)) = file.split_once("::") {
                            (path, Some(section), true)
                        } else if let Some((path, section)) = file.split_once('#') {
                            (path, Some(section), false)
                        } else {
                            (file, None, false)
                        };
                    let path = resolve_file_link_path_with_home(
                        file_path,
                        &doc.path,
                        &doc.source.root,
                        home,
                    )
                    .canonicalize()
                    .ok();
                    if pdf.is_some()
                        && raw
                            .split_once("::")
                            .is_some_and(|(_, page)| !page.is_empty())
                        && pdf_fragment(raw).is_none()
                    {
                        edges.push(declared_edge(doc, line, declared, Err("invalid PDF page")));
                        continue;
                    }
                    #[cfg(feature = "web")]
                    if project_asset(catalog, doc, &declared).is_some() {
                        continue;
                    }
                    if doc.source.kind == crate::config::workspace::SourceKind::Org
                        && let Some(path) = path.as_deref()
                        && !paths.contains_key(path)
                        && let Some(asset) = local_asset(doc, path, raw)
                    {
                        edges.push(asset_edge(doc, line, declared, asset));
                        continue;
                    }
                    let target = path
                        .as_deref()
                        .and_then(|path| paths.get(path).copied())
                        .ok_or("file is outside the visible document inventory")
                        .and_then(|dest| {
                            let line = section
                                .filter(|value| !value.is_empty())
                                .map_or(Some(1), |section| {
                                    section_line(catalog, dest, section, org_search)
                                });
                            line.map(|line| dest.destination(line, None))
                                .ok_or("section missing")
                        });
                    (declared, target)
                }
                Link::Attachment(raw) => {
                    let declared = format!("attachment:{raw}");
                    if let Some(asset) = attachment_asset(doc, raw, line) {
                        edges.push(asset_edge(doc, line, declared, asset));
                    } else {
                        edges.push(declared_edge(
                            doc,
                            line,
                            declared,
                            Err("attachment unavailable in the owning source"),
                        ));
                    }
                    continue;
                }
                _ => continue,
            };
            edges.push(declared_edge(doc, line, declared_target, target));
        }
    }
    #[cfg(feature = "web")]
    project_edges(catalog, &paths, &mut edges);
    edges
}

fn asset_edge<'a>(doc: &'a Document<'a>, line: usize, target: String, asset: Asset) -> Edge<'a> {
    Edge {
        kind: "asset",
        issue: None,
        asset: Some(asset),
        ..declared_edge(doc, line, target, Err("asset unavailable"))
    }
}

fn local_asset(doc: &Document<'_>, path: &Path, raw: &str) -> Option<Asset> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if path.starts_with(&doc.source.root)
        && doc.source.includes(path)
        && path.is_file()
        && matches!(
            extension.as_str(),
            "pdf" | "png" | "jpeg" | "jpg" | "gif" | "svg" | "webp" | "avif" | "json"
        )
    {
        Some(Asset {
            path: path.to_owned(),
            fragment: (extension == "pdf").then(|| pdf_fragment(raw)).flatten(),
        })
    } else {
        None
    }
}

fn pdf_fragment(raw: &str) -> Option<String> {
    let page = raw.split_once("::").or_else(|| raw.split_once("#page="))?.1;
    pkms_org::link_check::pdf_page_number(page.trim_start_matches("page="))
        .map(|page| format!("page={page}"))
}

fn attachment_asset(doc: &Document<'_>, raw: &str, line: usize) -> Option<Asset> {
    use std::path::Component;
    let headings = &doc.org.headings[..doc.org.headings.partition_point(|h| h.line_number <= line)];
    let mut level = usize::MAX;
    let owner = headings
        .iter()
        .rev()
        .find_map(|heading| {
            if heading.level >= level {
                return None;
            }
            level = heading.level;
            heading.uuid.as_deref()
        })
        .or_else(|| doc.org.uuids.first().map(|id| id.as_str()))?;
    if !matches!(
        Path::new(owner).components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) {
        return None;
    }
    let (target, _) = pkms_org::link_check::split_file_link_line_spec(raw);
    if !Path::new(target)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let attachments = doc.source.root.join(".attach");
    let legacy = attachments.join(owner);
    let bucket = owner
        .split_at_checked(2)
        .filter(|(_, suffix)| !suffix.is_empty())
        .map(|(prefix, suffix)| attachments.join(prefix).join(suffix));
    bucket.into_iter().chain([legacy]).find_map(|root| {
        let canonical = root.join(target).canonicalize().ok()?;
        (canonical.starts_with(&root) && canonical.is_file()).then(|| Asset {
            fragment: canonical
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                .then(|| pdf_fragment(raw))
                .flatten(),
            path: canonical,
        })
    })
}

#[cfg(feature = "web")]
fn project_asset(catalog: &Catalog<'_>, doc: &Document<'_>, raw: &str) -> Option<Asset> {
    let project = catalog.projects.get(doc.source.name.as_str())?;
    let (path, fragment) =
        project.asset_location(doc.path.strip_prefix(&doc.source.root).ok()?.to_str()?, raw)?;
    doc.source.includes(path).then(|| Asset {
        path: path.to_owned(),
        fragment: fragment.map(str::to_owned),
    })
}

fn is_org(doc: &Document<'_>) -> bool {
    doc.path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("org"))
}

fn declared_edge<'a>(
    doc: &'a Document<'a>,
    line: usize,
    declared_target: String,
    target: Result<Destination<'a>, &'static str>,
) -> Edge<'a> {
    let (target, issue) = match target {
        Ok(target) => (Some(target), None),
        Err(issue) => (None, Some(issue)),
    };
    Edge {
        source: doc.destination(line, None),
        kind: "link",
        declared_target,
        target,
        issue,
        evidence: None,
        evidence_text: None,
        asset: None,
    }
}

#[cfg(feature = "web")]
fn project_edges<'a>(
    catalog: &'a Catalog<'a>,
    paths: &HashMap<&Path, &'a Document<'a>>,
    edges: &mut Vec<Edge<'a>>,
) {
    let mut by_source = HashMap::new();
    for doc in &catalog.documents {
        let Some(project) = catalog.projects.get(doc.source.name.as_str()) else {
            continue;
        };
        let Some(relative) = doc
            .path
            .strip_prefix(&doc.source.root)
            .ok()
            .and_then(Path::to_str)
        else {
            continue;
        };
        by_source.insert((doc.source.name.as_str(), relative), doc);
        for (raw, line) in project.file_declarations(relative) {
            if let Some((path, fragment)) = project.asset_location(relative, raw)
                && doc.source.includes(path)
            {
                let asset = Asset {
                    path: path.to_owned(),
                    fragment: fragment.map(str::to_owned),
                };
                edges.push(asset_edge(doc, line, raw.to_owned(), asset));
            } else if !is_org(doc) {
                let target = match pkms_web::local_link_candidate(&doc.path, false, raw) {
                    Ok(Some(candidate)) => paths
                        .get(candidate.path.as_path())
                        .ok_or("file is outside the visible document inventory")
                        .and_then(|dest| {
                            let line = candidate
                                .fragment
                                .filter(|section| !section.is_empty())
                                .map_or(Some(1), |section| {
                                    section_line(catalog, dest, section, candidate.org_search)
                                });
                            line.map(|line| dest.destination(line, None))
                                .ok_or("section missing")
                        }),
                    Ok(None) => continue,
                    Err(reason) => Err(reason),
                };
                edges.push(declared_edge(doc, line, raw.to_owned(), target));
            }
        }
    }
    for (&name, project) in &catalog.projects {
        for relation in project.overlay_links() {
            let (Some(source), Some(target)) = (
                by_source.get(&(name, relation.source)),
                by_source.get(&(name, relation.target)),
            ) else {
                continue;
            };
            let evidence =
                relation
                    .evidence_path
                    .zip(relation.evidence_line)
                    .and_then(|(path, line)| {
                        Some(by_source.get(&(name, path))?.destination(line, None))
                    });
            let evidence_text = evidence.as_ref().and(relation.evidence);
            edges.push(Edge {
                source: source.destination(relation.source_line.unwrap_or(1), None),
                kind: relation.kind,
                declared_target: relation.target.to_owned(),
                target: Some(target.destination(1, None)),
                issue: None,
                evidence,
                evidence_text,
                asset: None,
            });
        }
    }
}

fn section_line(
    catalog: &Catalog<'_>,
    doc: &Document<'_>,
    section: &str,
    org_search: bool,
) -> Option<usize> {
    #[cfg(feature = "web")]
    if let Some(project) = catalog.projects.get(doc.source.name.as_str()) {
        return project.section_line(
            doc.path.strip_prefix(&doc.source.root).ok()?.to_str()?,
            section,
            org_search,
        );
    }
    let _ = catalog;
    if org_search
        && let Some(pattern) = section
            .strip_prefix('/')
            .and_then(|text| text.strip_suffix('/'))
    {
        return pkms_org::parser::find_regexp_line(&doc.text, pattern);
    }
    if org_search && let Ok(line) = section.parse::<usize>() {
        return doc.text.lines().nth(line.checked_sub(1)?).map(|_| line);
    }
    let heading = section.trim_start_matches(['*', '#']);
    if !org_search || section.starts_with('#') {
        let locations = doc.text.lines().enumerate().filter_map(|(index, line)| {
            let (property, value) = line.trim().strip_prefix(':')?.split_once(':')?;
            (property.eq_ignore_ascii_case("CUSTOM_ID") && value.trim() == heading)
                .then_some(index + 1)
        });
        for line in locations {
            if let Some(owner) = doc
                .org
                .headings
                .iter()
                .rev()
                .find(|entry| entry.line_number <= line)
            {
                return Some(owner.line_number);
            }
        }
    }
    if let Some(found) = doc
        .org
        .headings
        .iter()
        .find(|candidate| candidate.title == heading)
    {
        return Some(found.line_number);
    }
    if !org_search || section.starts_with('*') {
        return None;
    }
    doc.text
        .lines()
        .position(|line| line.contains(section))
        .map(|line| line + 1)
}

pub(super) fn shortest_path<'a>(
    edges: &'a [Edge<'a>],
    from: &'a Destination<'a>,
    to: &Path,
) -> Vec<&'a Destination<'a>> {
    let mut adjacency: HashMap<&Path, Vec<&Destination<'_>>> = HashMap::new();
    for edge in edges {
        if let Some(target) = &edge.target {
            adjacency.entry(edge.source.path).or_default().push(target);
            adjacency.entry(target.path).or_default().push(&edge.source);
        }
    }

    let mut queue = VecDeque::from([from]);
    let mut parent = HashMap::from([(from.path, None)]);
    while let Some(location) = queue.pop_front() {
        if location.path == to {
            let mut route = vec![location];
            let mut path = location.path;
            while let Some(previous) = parent[path] {
                route.push(previous);
                path = previous.path;
            }
            route.reverse();
            return route;
        }
        if let Some(neighbors) = adjacency.get(location.path) {
            for neighbor in neighbors {
                if let Entry::Vacant(entry) = parent.entry(neighbor.path) {
                    entry.insert(Some(location));
                    queue.push_back(neighbor);
                }
            }
        }
    }
    Vec::new()
}
