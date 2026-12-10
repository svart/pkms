use super::catalog::{Catalog, Destination, Document};
use pkms_org::{graph::resolve_file_link_path_with_home, parser::Link};
use serde::Serialize;
use std::{
    collections::HashMap,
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
    collect_with_scope(catalog, home, FileScope::Local)
}

#[cfg(feature = "web")]
pub(super) fn collect_for_web<'a>(catalog: &'a Catalog<'a>, home: Option<&Path>) -> Vec<Edge<'a>> {
    collect_with_scope(catalog, home, FileScope::Workspace)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileScope {
    Local,
    #[cfg(feature = "web")]
    Workspace,
}

fn collect_with_scope<'a>(
    catalog: &'a Catalog<'a>,
    home: Option<&Path>,
    scope: FileScope,
) -> Vec<Edge<'a>> {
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
        let project = &catalog.projects[doc.source.name.as_str()];
        for located in pkms_org::parser::parse_link_destinations(&doc.text) {
            let line = located.line;
            let declared = &doc.text[located.destination];
            let target = match &located.link {
                Link::Internal(id) => match ids.get(&(doc.source.root.as_path(), id.as_str())) {
                    Some(Some((target, line))) => Ok(target.destination(*line, Some(id))),
                    Some(None) => Err("ambiguous Org ID in the owning source"),
                    None => Err("Org ID unavailable in the owning source"),
                },
                Link::File(raw) => {
                    let pdf = raw.strip_prefix("pdf:");
                    let file = pdf.unwrap_or(raw);
                    if pkms_org::link_check::is_ssh_file_target(file) {
                        continue;
                    }
                    let (file_path, section, org_search) =
                        if let Some((path, section)) = file.split_once("::") {
                            (path, Some(section), true)
                        } else if let Some((path, section)) = file.split_once('#') {
                            (path, Some(section), false)
                        } else {
                            (file, None, false)
                        };
                    let file_path = pkms_db::project::percent_decode_url_path(file_path);
                    let explicit = (scope == FileScope::Local)
                        .then(|| explicit_path(&file_path, home))
                        .flatten();
                    let explicit_local = explicit.is_some();
                    let candidate = explicit.unwrap_or_else(|| {
                        resolve_file_link_path_with_home(
                            &file_path,
                            &doc.path,
                            &doc.source.root,
                            home,
                        )
                    });
                    let path = candidate.canonicalize().ok().or_else(|| {
                        project
                            .file_link_candidate(&doc.path, true, declared)
                            .ok()
                            .flatten()
                            .map(|location| location.path)
                    });
                    if pdf.is_some()
                        && raw
                            .split_once("::")
                            .is_some_and(|(_, page)| !page.is_empty())
                        && pdf_fragment(raw).is_none()
                    {
                        edges.push(declared_edge(
                            doc,
                            line,
                            declared.to_owned(),
                            Err("invalid PDF page"),
                        ));
                        continue;
                    }
                    if let Some(path) = path.as_deref()
                        && (project.contains_local_file(path)
                            || scope == FileScope::Local && (path.is_file() || path.is_dir()))
                        && !paths.contains_key(path)
                    {
                        edges.push(local_asset_edge(
                            doc, line, declared, path, section, org_search,
                        ));
                        continue;
                    }
                    if let Some(asset) = project_asset(catalog, doc, declared) {
                        edges.push(local_asset_edge(
                            doc,
                            line,
                            declared,
                            &asset.path,
                            section,
                            org_search,
                        ));
                        continue;
                    }
                    path.as_deref()
                        .and_then(|path| paths.get(path).copied())
                        .ok_or(if path.is_none() && candidate.is_symlink() {
                            "symlink target missing or inaccessible"
                        } else if (explicit_local || scope == FileScope::Local) && path.is_none() {
                            "target missing or inaccessible"
                        } else {
                            "file is outside the visible document inventory"
                        })
                        .and_then(|dest| file_destination(catalog, dest, section, org_search))
                }
                Link::Attachment(raw) => {
                    let declared = declared.to_owned();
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
            edges.push(declared_edge(doc, line, declared.to_owned(), target));
        }
    }
    project_edges(catalog, &paths, &mut edges, home, scope);
    edges
}

fn explicit_path(path: &str, home: Option<&Path>) -> Option<PathBuf> {
    if path == "~" {
        return home.map(Path::to_path_buf);
    }
    if let Some(relative) = path.strip_prefix("~/") {
        return home.map(|home| home.join(relative.trim_start_matches('/')));
    }
    let path = Path::new(path);
    path.is_absolute().then(|| path.to_owned())
}

fn asset_edge<'a>(doc: &'a Document<'a>, line: usize, target: String, asset: Asset) -> Edge<'a> {
    Edge {
        kind: "asset",
        issue: None,
        asset: Some(asset),
        ..declared_edge(doc, line, target, Err("asset unavailable"))
    }
}

fn pdf_fragment(raw: &str) -> Option<String> {
    let page = raw.split_once("::").or_else(|| raw.split_once("#page="))?.1;
    pkms_org::link_check::pdf_page_number(page.trim_start_matches("page="))
        .map(|page| format!("page={page}"))
}

fn local_asset_edge<'a>(
    doc: &'a Document<'a>,
    line: usize,
    target: &str,
    path: &Path,
    section: Option<&str>,
    org_search: bool,
) -> Edge<'a> {
    let pdf = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    if let Some(section) = section.filter(|section| !section.is_empty())
        && !pdf
    {
        let section = pkms_db::project::percent_decode_url_path(section);
        let found = !path.is_dir()
            && pkms_db::project::local_document_section_exists(path, &section, org_search)
                .unwrap_or_else(|| {
                    !org_search || pkms_org::link_check::file_link_line_spec_exists(path, &section)
                });
        if !found {
            return declared_edge(doc, line, target.to_owned(), Err("section missing"));
        }
    }
    asset_edge(
        doc,
        line,
        target.to_owned(),
        Asset {
            path: path.to_owned(),
            fragment: section.filter(|_| pdf).and_then(|section| {
                pkms_org::link_check::pdf_page_number(section.trim_start_matches("page="))
                    .map(|page| format!("page={page}"))
            }),
        },
    )
}

fn attachment_asset(doc: &Document<'_>, raw: &str, line: usize) -> Option<Asset> {
    use std::path::Component;
    let owner = doc
        .owning_id_heading(line)
        .and_then(|heading| heading.uuid.as_deref())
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

fn project_asset(catalog: &Catalog<'_>, doc: &Document<'_>, raw: &str) -> Option<Asset> {
    let project = catalog.projects.get(doc.source.name.as_str())?;
    let (path, fragment) =
        project.asset_location(doc.path.strip_prefix(&doc.source.root).ok()?.to_str()?, raw)?;
    doc.source.includes(path).then(|| Asset {
        path: path.to_owned(),
        fragment: fragment.map(str::to_owned),
    })
}

pub(super) fn is_org(doc: &Document<'_>) -> bool {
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

fn explicit_markdown_path<'a>(
    target: &'a str,
    home: Option<&Path>,
) -> Option<(PathBuf, Option<&'a str>)> {
    let target = target.strip_prefix("file:").unwrap_or(target);
    let target = if target.starts_with("///") {
        &target[2..]
    } else {
        target
    };
    if target.starts_with("//") || target.starts_with("/ssh:") {
        return None;
    }
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| (path, Some(fragment)));
    let path = explicit_path(&pkms_db::project::percent_decode_url_path(path), home)?;
    Some((path, fragment))
}

fn file_destination<'a>(
    catalog: &'a Catalog<'a>,
    doc: &'a Document<'a>,
    fragment: Option<&str>,
    org_search: bool,
) -> Result<Destination<'a>, &'static str> {
    let Some(fragment) = fragment.filter(|section| !section.is_empty()) else {
        return Ok(doc.destination(1, None));
    };
    let location = catalog
        .projects
        .get(doc.source.name.as_str())
        .and_then(|project| {
            project.section_location(
                doc.path.strip_prefix(&doc.source.root).ok()?.to_str()?,
                fragment,
                org_search,
            )
        })
        .ok_or("section missing")?;
    let mut destination = doc.destination(location.line, None);
    destination.included_anchor = location.included_anchor;
    Ok(destination)
}

fn project_edges<'a>(
    catalog: &'a Catalog<'a>,
    paths: &HashMap<&Path, &'a Document<'a>>,
    edges: &mut Vec<Edge<'a>>,
    home: Option<&Path>,
    scope: FileScope,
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
        if is_org(doc) {
            continue;
        }
        for (raw, line) in project.file_declarations(relative) {
            if let Some((path, fragment)) = project.asset_location(relative, raw)
                && doc.source.includes(path)
            {
                let asset = Asset {
                    path: path.to_owned(),
                    fragment: fragment.map(str::to_owned),
                };
                edges.push(asset_edge(doc, line, raw.to_owned(), asset));
            } else {
                let candidate = project.file_link_candidate(&doc.path, false, raw);
                let explicit = (scope == FileScope::Local)
                    .then(|| explicit_markdown_path(raw, home))
                    .flatten();
                let target = match (candidate, explicit) {
                    (Ok(Some(candidate)), _) if paths.contains_key(candidate.path.as_path()) => {
                        file_destination(
                            catalog,
                            paths[candidate.path.as_path()],
                            candidate.fragment,
                            false,
                        )
                    }
                    (Ok(Some(candidate)), _)
                        if scope == FileScope::Local
                            && (candidate.path.is_file() || candidate.path.is_dir()) =>
                    {
                        edges.push(local_asset_edge(
                            doc,
                            line,
                            raw,
                            &candidate.path,
                            candidate.fragment,
                            false,
                        ));
                        continue;
                    }
                    (_, Some((path, fragment))) => match path.canonicalize() {
                        Ok(path) => {
                            if let Some(dest) = paths.get(path.as_path()) {
                                file_destination(catalog, dest, fragment, false)
                            } else if path.is_file() || path.is_dir() {
                                edges
                                    .push(local_asset_edge(doc, line, raw, &path, fragment, false));
                                continue;
                            } else {
                                Err("target is not a file or directory")
                            }
                        }
                        Err(_) if path.is_symlink() => {
                            Err("symlink target missing or inaccessible")
                        }
                        Err(_) => Err("target missing or inaccessible"),
                    },
                    (Ok(Some(_)), None) => Err("file is outside the visible document inventory"),
                    (Ok(None), None) => continue,
                    (Err(reason), None) => Err(reason),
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

pub(super) fn shortest_path<'a>(
    edges: &'a [Edge<'a>],
    from: &'a Destination<'a>,
    to: &Path,
) -> Vec<&'a Destination<'a>> {
    let endpoints = edges
        .iter()
        .filter_map(|edge| Some((&edge.source, edge.target.as_ref()?)));
    pkms_db::project::graph::shortest_path(endpoints, from, to, |location| location.path)
}
