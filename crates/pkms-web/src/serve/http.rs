use super::{
    assets,
    inline::{escape_html, percent_decode, percent_decode_url_path},
    markdown_html::declares_local_asset,
    render_markdown_html, render_note_html, render_preview_html, render_standalone_org_html,
};
use super::{
    navigation::note_href,
    page::{
        render_project_context, render_project_html, render_search_context, standalone_org_node,
    },
    project, workspace,
};
use crate::{
    FileFormat, FileTarget, Generation, InitialTarget, OpenTargetFn, ServerState, ViewerMethod,
    WebConfig,
};
use anyhow::{Context, Result};
use pkms_org::graph::{Graph, Node, resolve_file_link_path_with_home};
use pkms_org::parser::{Link, parse_note};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) struct ServeState<'a> {
    pub(crate) config: &'a WebConfig,
    pub(crate) graph: &'a Graph,
    pub(crate) workspace: Option<&'a Generation>,
    pub(crate) initial_target: Option<&'a InitialTarget>,
    pub(crate) open_target: OpenTargetFn,
    pub(crate) default_editor: &'a str,
}

enum Route<'a> {
    Root,
    Preview,
    Asset,
    MarkdownAsset,
    ProjectAsset,
    Favicon,
    Open,
    Workspace(&'a str),
    Font(&'a str),
    NotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HttpMethod {
    Get,
    Head,
    Post,
}

impl HttpMethod {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "GET" => Some(Self::Get),
            "HEAD" => Some(Self::Head),
            "POST" => Some(Self::Post),
            _ => None,
        }
    }
}

impl From<ViewerMethod> for HttpMethod {
    fn from(value: ViewerMethod) -> Self {
        match value {
            ViewerMethod::Get => Self::Get,
            ViewerMethod::Head => Self::Head,
            ViewerMethod::Post => Self::Post,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct HttpRequest<'a> {
    method: HttpMethod,
    path: &'a str,
    query: Option<&'a str>,
}

impl<'a> HttpRequest<'a> {
    fn parse(request_line: &'a str) -> Option<Self> {
        let mut parts = request_line.split_whitespace();
        let method = HttpMethod::parse(parts.next().unwrap_or_default())?;
        let target = parts.next().unwrap_or("/");
        let (path, query) = split_target(target);
        Some(Self {
            method,
            path,
            query,
        })
    }
}

pub(crate) fn log_request_error(err: &anyhow::Error) {
    if is_client_disconnect(err) {
        tracing::debug!(error = %err, "serve client disconnected before response completed");
    } else {
        tracing::warn!(error = %err, "serve request failed");
    }
}

pub(crate) fn log_connection_error(err: &io::Error) {
    if is_client_disconnect_kind(err.kind()) {
        tracing::debug!(error = %err, "serve client disconnected before request handling");
    } else {
        tracing::warn!(error = %err, "serve connection failed");
    }
}

pub(crate) fn is_client_disconnect(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|err| is_client_disconnect_kind(err.kind()))
    })
}

fn is_client_disconnect_kind(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
    )
}

pub(crate) fn handle_connection(mut stream: TcpStream, server: &ServerState<'_>) -> Result<()> {
    let address = stream.local_addr()?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?).take(16 * 1024);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let Some(request) = HttpRequest::parse(&request_line) else {
        return write_response(
            &mut stream,
            405,
            assets::ContentType::PlainText,
            b"Method not allowed",
        );
    };
    let Some(headers) = read_headers(&mut reader)? else {
        return write_response(
            &mut stream,
            400,
            assets::ContentType::PlainText,
            b"Invalid request headers",
        );
    };
    let generation = Arc::clone(&server.generation.read().expect("viewer generation lock"));
    let state = ServeState {
        config: server.config,
        graph: &generation.graph,
        workspace: server.linked.map(|_| generation.as_ref()),
        initial_target: server.initial_target.as_ref(),
        open_target: server.open_target,
        default_editor: server.default_editor,
    };

    let expected = address.to_string();
    let localhost = format!("localhost:{}", address.port());
    let trusted_host =
        headers.host == expected || (address.ip().is_loopback() && headers.host == localhost);
    let settings = request.path == "/workspace/graph-settings";
    let local_only_post = request.method == HttpMethod::Post
        && (settings || matches!(request.path, "/open" | "/workspace/refresh"));
    let local_post = address.ip().is_loopback()
        && trusted_host
        && headers.origin.strip_prefix("http://") == Some(headers.host.as_str())
        && (headers.site.is_empty() || headers.site == "same-origin");
    let response =
        if (address.ip().is_loopback() && !trusted_host) || (local_only_post && !local_post) {
            HttpResponse::status(403, "The request requires the local PKMS origin")
        } else if settings && address.ip().is_loopback() {
            match graph_settings_response(server, request.method, &headers, &mut reader) {
                Ok(response) => response,
                Err(error) => {
                    log_request_error(&error);
                    HttpResponse::status(500, "Could not read or save graph settings")
                }
            }
        } else if request.method == HttpMethod::Post
            && request.path == "/workspace/refresh"
            && server.linked.is_some()
        {
            match server.refresh() {
                Ok(true) => HttpResponse::text("Notes refreshed".into()),
                Ok(false) => HttpResponse::status(409, "A refresh is already running"),
                Err(error) => {
                    log_request_error(&error);
                    HttpResponse::status(
                        500,
                        "Refresh failed. The previous notes are still available.",
                    )
                }
            }
        } else {
            match response_for_request(&state, &request) {
                Ok(response) => response,
                Err(error) => {
                    log_request_error(&error);
                    HttpResponse::status(500, "The viewer could not complete this request")
                }
            }
        };

    if request.method == HttpMethod::Head {
        write_headers(
            &mut stream,
            response.status,
            response.content_type,
            response.body.len(),
        )
    } else {
        write_response(
            &mut stream,
            response.status,
            response.content_type,
            &response.body,
        )
    }
}

fn graph_settings_response(
    server: &ServerState<'_>,
    method: HttpMethod,
    headers: &RequestHeaders,
    reader: &mut impl Read,
) -> Result<HttpResponse> {
    let Some(settings) = server.graph_settings else {
        return Ok(HttpResponse::not_found(
            "Shared graph settings are unavailable",
        ));
    };
    if method == HttpMethod::Post {
        let Some(length) = headers
            .content_length
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= 8 * 1024)
        else {
            return Ok(HttpResponse::status(400, "Invalid graph settings length"));
        };
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let Ok(update) = serde_json::from_slice::<super::settings::SettingsUpdate>(&body) else {
            return Ok(HttpResponse::status(400, "Invalid graph settings"));
        };
        return HttpResponse::json(&settings.save(update)?);
    }
    HttpResponse::json(&serde_json::json!({
        "preferences": settings.read()?,
        "importLocal": settings.import_browser,
    }))
}

pub(crate) fn response_for_viewer_request(
    state: &ServeState<'_>,
    method: ViewerMethod,
    path: &str,
    query: Option<&str>,
) -> Result<HttpResponse> {
    let request = HttpRequest {
        method: method.into(),
        path,
        query,
    };
    response_for_request(state, &request)
}

fn response_for_request(state: &ServeState<'_>, request: &HttpRequest<'_>) -> Result<HttpResponse> {
    let route = route_for_path(request.path);
    if state
        .workspace
        .is_some_and(|generation| generation.project.is_some())
        && matches!(route, Route::Asset | Route::MarkdownAsset)
    {
        return Ok(HttpResponse::not_found("Route unavailable in project mode"));
    }
    match request.method {
        HttpMethod::Post => match route {
            Route::Open => open_response(state, request.query),
            _ => Ok(HttpResponse::method_not_allowed("Method not allowed")),
        },
        HttpMethod::Get | HttpMethod::Head => match route {
            Route::Root => render_response(state, request.query),
            Route::Workspace(path) => workspace_response(state, path, request.query),
            Route::Preview => preview_response(state, request.query),
            Route::Asset => asset_response(state, request.query),
            Route::MarkdownAsset => markdown_asset_response(state, request.query),
            Route::ProjectAsset => project_asset_response(state, request.query),
            Route::Favicon => Ok(assets::favicon_response()),
            Route::Open => Ok(HttpResponse::method_not_allowed("Method not allowed")),
            Route::Font(font_name) => Ok(assets::font_response(font_name)),
            Route::NotFound => Ok(HttpResponse::not_found("Not found")),
        },
    }
}

#[derive(Default)]
struct RequestHeaders {
    host: String,
    origin: String,
    site: String,
    content_length: String,
}

fn read_headers(reader: &mut impl BufRead) -> Result<Option<RequestHeaders>> {
    let mut headers = RequestHeaders::default();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line == "\r\n" || line == "\n" {
            return Ok(Some(headers));
        }
        let Some((name, value)) = line.split_once(':') else {
            return Ok(None);
        };
        let field = match name.to_ascii_lowercase().as_str() {
            "host" => &mut headers.host,
            "origin" => &mut headers.origin,
            "sec-fetch-site" => &mut headers.site,
            "content-length" => &mut headers.content_length,
            _ => continue,
        };
        if !field.is_empty() || value.trim().is_empty() {
            return Ok(None);
        }
        value.trim().clone_into(field);
    }
}

pub(crate) struct HttpResponse {
    pub(crate) status: u16,
    pub(crate) content_type: assets::ContentType,
    pub(crate) body: Vec<u8>,
}

impl HttpResponse {
    pub(super) fn html(body: String) -> Self {
        Self {
            status: 200,
            content_type: assets::ContentType::Html,
            body: body.into_bytes(),
        }
    }

    pub(super) fn not_found(message: &str) -> Self {
        Self {
            status: 404,
            content_type: assets::ContentType::PlainText,
            body: message.as_bytes().to_vec(),
        }
    }

    fn method_not_allowed(message: &str) -> Self {
        Self {
            status: 405,
            content_type: assets::ContentType::PlainText,
            body: message.as_bytes().to_vec(),
        }
    }

    fn status(status: u16, message: &str) -> Self {
        Self {
            status,
            ..Self::text(message.into())
        }
    }

    fn json(value: &impl serde::Serialize) -> Result<Self> {
        Ok(Self {
            status: 200,
            content_type: assets::ContentType::Json,
            body: serde_json::to_vec(value)?,
        })
    }

    pub(crate) fn text(message: String) -> Self {
        Self {
            status: 200,
            content_type: assets::ContentType::PlainText,
            body: message.into_bytes(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct AssetRequest {
    note_uuid: String,
    kind: assets::AssetKind,
    target: String,
}

struct ResolvedAsset {
    path: PathBuf,
    allowed: bool,
}

impl AssetRequest {
    fn from_query(query: Option<&str>) -> std::result::Result<Self, HttpResponse> {
        let Some(note_uuid) = query_param(query, "note") else {
            return Err(HttpResponse::not_found("Missing note"));
        };
        let Some(kind) = query_param(query, "kind") else {
            return Err(HttpResponse::not_found("Missing kind"));
        };
        let Some(target) = query_param(query, "target") else {
            return Err(HttpResponse::not_found("Missing target"));
        };
        let Some(kind) = assets::AssetKind::parse(&kind) else {
            return Err(HttpResponse::not_found("Unknown asset kind"));
        };
        Ok(Self {
            note_uuid,
            kind,
            target,
        })
    }

    fn resolve(&self, state: &ServeState<'_>, note: &Node) -> ResolvedAsset {
        match self.kind {
            assets::AssetKind::File => {
                let path = resolve_file_link_path_with_home(
                    &self.target,
                    &note.path,
                    state.config.resolved_db_root(),
                    state.config.org.home_dir.as_deref(),
                );
                let allowed = assets::is_db_asset_allowed(&path, state.config.resolved_db_root());
                ResolvedAsset { path, allowed }
            }
            assets::AssetKind::Attachment => {
                let path = assets::resolve_existing_attachment(
                    state.config.resolved_db_root(),
                    &note.uuid,
                    &self.target,
                );
                let allowed = assets::is_attachment_asset_allowed(
                    &path,
                    state.config.resolved_db_root(),
                    &note.uuid,
                );
                ResolvedAsset { path, allowed }
            }
        }
    }
}

fn workspace_response(
    state: &ServeState<'_>,
    path: &str,
    query: Option<&str>,
) -> Result<HttpResponse> {
    let Some(generation) = state.workspace else {
        return Ok(HttpResponse::not_found("Workspace unavailable"));
    };
    match path {
        "graph" => Ok(HttpResponse::html(workspace::graph_page())),
        "search" => {
            let navigation = generation.navigation();
            let input = query_param(query, "q").unwrap_or_default();
            if input.chars().count() > 200 {
                return Ok(HttpResponse::status(
                    400,
                    "Search is limited to 200 characters",
                ));
            }
            let scope = query_param(query, "scope").unwrap_or_else(|| "All".into());
            let note = query_param(query, "note");
            let source = query_param(query, "source");
            let limit = query_limit(query, 30, 100);
            HttpResponse::json(&navigation.search(
                &input,
                &scope,
                note.as_deref(),
                source.as_deref(),
                limit,
            ))
        }
        "sources" => HttpResponse::json(&generation.navigation().sources()),
        "context" => search_context_response(state, generation, query),
        "generation" => HttpResponse::json(&generation.id),
        "graph-data" => HttpResponse::json(&generation.navigation().graph()),
        "project-diagnostics" => match &generation.project {
            Some(project) => HttpResponse::json(&project.diagnostics),
            None => Ok(HttpResponse::not_found("Project unavailable")),
        },
        _ => Ok(workspace::asset(path).unwrap_or_else(|| HttpResponse::not_found("Not found"))),
    }
}

fn search_context_response(
    state: &ServeState<'_>,
    generation: &Generation,
    query: Option<&str>,
) -> Result<HttpResponse> {
    let unavailable = || HttpResponse::not_found("Search context unavailable. Search again.");
    if stale_location(generation, query) {
        return Ok(unavailable());
    }
    let line = section_line(generation, query);
    let rendered = if let Some(project) = &generation.project {
        let Some(document) = query_param(query, "file").and_then(|id| project.document(&id)) else {
            return Ok(unavailable());
        };
        render_project_context(state.graph, state.config, document, line)
    } else if let Some(requested) = query_param(query, "id") {
        let Some(node) = state.graph.node(&requested) else {
            return Ok(unavailable());
        };
        let heading = state.graph.heading_location(&node.uuid);
        let primary = heading
            .as_ref()
            .and_then(|location| state.graph.node(&location.primary_uuid))
            .unwrap_or(node);
        let content = note_content(state, &primary.path)?;
        let line = heading.map(|location| location.line_number).or(line);
        render_search_context(state.graph, state.config, primary, &content, line)
    } else {
        let Some(file) = query_param(query, "note")
            .and_then(|handle| generation.navigation().file_index(&handle))
            .and_then(|index| state.graph.files().get(index))
        else {
            return Ok(unavailable());
        };
        let content = file.raw_content.as_deref().unwrap_or_default();
        let node = standalone_org_node(&file.path, content);
        render_search_context(state.graph, state.config, &node, content, line)
    };
    Ok(rendered.map_or_else(unavailable, HttpResponse::html))
}

fn query_limit(query: Option<&str>, default: usize, maximum: usize) -> usize {
    query_param(query, "limit")
        .and_then(|limit| limit.parse().ok())
        .unwrap_or(default)
        .clamp(1, maximum)
}

fn render_response(state: &ServeState<'_>, query: Option<&str>) -> Result<HttpResponse> {
    if let Some(generation) = state.workspace
        && let Some(project) = &generation.project
    {
        return Ok(render_project_response(state, generation, project, query));
    }
    if let Some(requested) = query_param(query, "id") {
        return render_org_response(state, &requested, query);
    }
    if let Some(handle) = query_param(query, "note") {
        let Some((navigation, file)) = state.workspace.and_then(|generation| {
            Some((
                generation,
                state
                    .graph
                    .files()
                    .get(generation.navigation().file_index(&handle)?)?,
            ))
        }) else {
            return Ok(HttpResponse::not_found(
                "This search result expired. Search again to find the note.",
            ));
        };
        let base = format!("/?note={handle}");
        let html = render_standalone_org_html(
            state.graph,
            state.config,
            &file.path,
            &handle,
            file.raw_content.as_deref().unwrap_or_default(),
        );
        return Ok(HttpResponse::html(workspace::reader(
            &html,
            Some(&base),
            None,
            section_line(navigation, query),
            stale_location(navigation, query),
            Some(&editor_url(
                format!("/open?note={handle}"),
                navigation,
                section_line(navigation, query),
            )),
        )));
    }
    if let Some(requested) = query_param(query, "file") {
        let Some(target) = resolve_file_request(state, &requested) else {
            return Ok(HttpResponse::not_found("File not found"));
        };
        return render_file_response(state, &target);
    }
    match state.initial_target {
        #[cfg(test)]
        Some(InitialTarget::Org(uuid)) => render_org_response(state, uuid.as_str(), query),
        Some(InitialTarget::File(target)) => render_file_response(state, target),
        Some(InitialTarget::Project(_)) => Ok(HttpResponse::not_found("Project unavailable")),
        None if state.workspace.is_some() => Ok(HttpResponse::html(workspace::home())),
        None => Ok(HttpResponse::not_found("Missing target")),
    }
}

fn render_project_response(
    state: &ServeState<'_>,
    generation: &Generation,
    project: &project::Project,
    query: Option<&str>,
) -> HttpResponse {
    let mut id_line = None;
    let document = if let Some(file) = query_param(query, "file") {
        project.document(&file)
    } else if let Some(path) = query_param(query, "path") {
        let path = Path::new(&path);
        (!path.is_absolute())
            .then(|| generation.root.join(path))
            .and_then(|path| project.documents.values().find(|doc| doc.path == path))
    } else if let Some(id) = query_param(query, "id") {
        let mut matches = project
            .documents
            .values()
            .filter(|doc| doc.path.starts_with(&generation.root))
            .flat_map(|doc| {
                let id = id.as_str();
                doc.org_ids()
                    .filter(move |(uuid, _)| uuid.eq_ignore_ascii_case(id))
                    .map(move |(_, line)| (doc, line))
            });
        matches.next().and_then(|(doc, line)| {
            id_line = line;
            matches.next().is_none().then_some(doc)
        })
    } else if let Some(InitialTarget::Project(id)) = state.initial_target {
        project.document(id)
    } else {
        return HttpResponse::html(workspace::home());
    };
    let Some(document) = document else {
        return HttpResponse::not_found("Project document unavailable");
    };
    let base = project::href(&document.id);
    let line = section_line(generation, query).or(id_line);
    let editor = editor_url(
        format!("/open?{}", base.trim_start_matches("/?")),
        generation,
        line,
    );
    let location = line.and_then(|line| document.location_line(line));
    let page = render_project_html(state.graph, state.config, project, document, location);
    HttpResponse::html(workspace::reader(
        &page,
        Some(&base),
        Some(&document.id),
        location,
        stale_location(generation, query),
        Some(&editor),
    ))
}

fn project_asset_response(state: &ServeState<'_>, query: Option<&str>) -> Result<HttpResponse> {
    let asset = (|| {
        let project = state.workspace?.project.as_ref()?;
        let document = project.document(&query_param(query, "file")?)?;
        project::asset(project, document, &query_param(query, "target")?)
    })();
    Ok(match asset {
        Some((content_type, body)) => HttpResponse {
            status: 200,
            content_type,
            body,
        },
        None => HttpResponse::not_found("Project asset unavailable"),
    })
}

fn section_line(navigation: &Generation, query: Option<&str>) -> Option<usize> {
    if stale_location(navigation, query) {
        return None;
    }
    query_param(query, "line")?.parse().ok()
}

fn stale_location(navigation: &Generation, query: Option<&str>) -> bool {
    query_param(query, "generation").is_some_and(|value| value.parse() != Ok(navigation.id))
}

fn render_org_response(
    state: &ServeState<'_>,
    requested: &str,
    query: Option<&str>,
) -> Result<HttpResponse> {
    let Some(node) = state.graph.find_node(requested) else {
        return Ok(HttpResponse::not_found("Note not found"));
    };
    let location = state.graph.heading_location(&node.uuid);
    let primary = location
        .as_ref()
        .and_then(|location| state.graph.node(&location.primary_uuid))
        .unwrap_or(node);
    let content = note_content(state, &primary.path)?;
    let html = render_note_html(state.graph, state.config, primary, &content);
    let Some(generation) = state.workspace else {
        return Ok(HttpResponse::html(html));
    };
    let section = location
        .map(|location| location.line_number)
        .or_else(|| section_line(generation, query));
    let open = editor_url(
        format!("/open?id={}", super::inline::percent_encode(&node.uuid)),
        generation,
        section,
    );
    Ok(HttpResponse::html(workspace::reader(
        &html,
        Some(&note_href(&primary.uuid)),
        Some(&node.uuid),
        section,
        stale_location(generation, query),
        Some(&open),
    )))
}

fn editor_url(mut url: String, generation: &Generation, section: Option<usize>) -> String {
    if let Some(line) = section {
        use std::fmt::Write as _;
        let _ = write!(&mut url, "&line={line}&generation={}", generation.id);
    }
    url
}

fn note_content<'a>(state: &'a ServeState<'_>, path: &Path) -> Result<std::borrow::Cow<'a, str>> {
    if let Some(content) = state
        .workspace
        .and_then(|generation| {
            if let Some(navigation) = generation.index.get() {
                navigation
                    .path_index(path)
                    .and_then(|index| generation.graph.files().get(index))
            } else {
                generation.graph.file(path)
            }
        })
        .and_then(|file| file.raw_content.as_deref())
    {
        return Ok(std::borrow::Cow::Borrowed(content));
    }
    Ok(std::borrow::Cow::Owned(
        std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read {}", path.display()))?,
    ))
}

fn render_file_response(state: &ServeState<'_>, target: &FileTarget) -> Result<HttpResponse> {
    let content = std::fs::read_to_string(&target.path)
        .with_context(|| format!("Failed to read {}", target.path.display()))?;
    let html = match target.format {
        FileFormat::Markdown => render_markdown_html(&target.path, &target.request_path, &content),
        FileFormat::Org => render_standalone_org_html(
            state.graph,
            state.config,
            &target.path,
            &target.request_path,
            &content,
        ),
    };
    Ok(HttpResponse::html(if state.workspace.is_some() {
        workspace::reader(&html, None, None, None, false, None)
    } else {
        html
    }))
}

fn preview_response(state: &ServeState<'_>, query: Option<&str>) -> Result<HttpResponse> {
    if let Some(generation) = state.workspace
        && let Some(project) = &generation.project
    {
        let Some(document) = query_param(query, "file").and_then(|id| project.document(&id)) else {
            return Ok(HttpResponse::not_found("Project document unavailable"));
        };
        let line = section_line(generation, query);
        let section = line.and_then(|line| {
            document
                .sections
                .iter()
                .find(|section| section.line == line)
        });
        let title = section.map_or(document.title.as_str(), |section| section.title.as_str());
        let Some(body) = render_project_context(
            state.graph,
            state.config,
            document,
            section.map(|section| section.line),
        ) else {
            return Ok(HttpResponse::not_found("Project section unavailable"));
        };
        return Ok(HttpResponse::html(format!(
            "<section class=\"note-preview-content\"><header class=\"note-preview-header\"><h1>{}</h1></header><article class=\"note-body note-preview-body\">{body}</article></section>",
            escape_html(title),
        )));
    }

    let Some(requested) = query_param(query, "id") else {
        return Ok(HttpResponse::not_found("Missing id"));
    };
    let Some(node) = state.graph.find_node(&requested) else {
        return Ok(HttpResponse::not_found("Note not found"));
    };
    let content = note_content(state, &node.path)?;
    Ok(HttpResponse::html(render_preview_html(
        state.graph,
        state.config,
        node,
        &content,
    )))
}

fn asset_response(state: &ServeState<'_>, query: Option<&str>) -> Result<HttpResponse> {
    let request = match AssetRequest::from_query(query) {
        Ok(request) => request,
        Err(response) => return Ok(response),
    };
    let note = state.graph.resolve_target(&request.note_uuid)?;
    let content = note_content(state, &note.path)?;
    if !note_declares_asset_link(&content, request.kind, &request.target) {
        return Ok(HttpResponse::not_found("Asset not found"));
    }
    let asset = request.resolve(state, note);
    if !asset.allowed || !asset.path.is_file() {
        return Ok(HttpResponse::not_found("Asset not found"));
    }
    let body = std::fs::read(&asset.path)?;
    Ok(HttpResponse {
        status: 200,
        content_type: assets::mime_type(&asset.path),
        body,
    })
}

fn markdown_asset_response(state: &ServeState<'_>, query: Option<&str>) -> Result<HttpResponse> {
    let Some(source) = query_param(query, "file") else {
        return Ok(HttpResponse::not_found("Missing file"));
    };
    let Some(target) = query_param(query, "target") else {
        return Ok(HttpResponse::not_found("Missing target"));
    };
    let Some(source) = resolve_file_request(state, &source) else {
        return Ok(HttpResponse::not_found("Asset not found"));
    };
    if source.format != FileFormat::Markdown {
        return Ok(HttpResponse::not_found("Asset not found"));
    }
    let content = std::fs::read_to_string(&source.path)
        .with_context(|| format!("Failed to read {}", source.path.display()))?;
    if !declares_local_asset(&content, &target) {
        return Ok(HttpResponse::not_found("Asset not found"));
    }

    let decoded_target = percent_decode_url_path(&target);
    let requested = Path::new(&decoded_target);
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        source
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(requested)
    };
    let Ok(path) = std::fs::canonicalize(candidate) else {
        return Ok(HttpResponse::not_found("Asset not found"));
    };
    if !path.is_file() {
        return Ok(HttpResponse::not_found("Asset not found"));
    }

    Ok(HttpResponse {
        status: 200,
        content_type: assets::mime_type(&path),
        body: std::fs::read(path)?,
    })
}

fn note_declares_asset_link(content: &str, kind: assets::AssetKind, target: &str) -> bool {
    let parsed = parse_note(content);
    parsed
        .outgoing
        .iter()
        .chain(
            parsed
                .headings
                .iter()
                .flat_map(|heading| heading.outgoing.iter()),
        )
        .any(|link| match (kind, link) {
            (assets::AssetKind::File, Link::File(link_target)) => link_target.as_str() == target,
            (assets::AssetKind::Attachment, Link::Attachment(link_target)) => {
                link_target.as_str() == target
            }
            _ => false,
        })
}

pub(crate) fn open_response(state: &ServeState<'_>, query: Option<&str>) -> Result<HttpResponse> {
    if let Some(generation) = state.workspace
        && let Some(project) = &generation.project
    {
        let document = query_param(query, "file").and_then(|id| project.document(&id));
        let Some((document, path)) =
            document.and_then(|doc| Some((doc, project.editor_path(doc)?)))
        else {
            return Ok(HttpResponse::not_found("Project document unavailable"));
        };
        let line = section_line(generation, query)
            .filter(|&line| line > 0 && document.content.lines().nth(line - 1).is_some());
        (state.open_target)(
            state.graph,
            &path.to_string_lossy(),
            state.default_editor,
            line,
        )?;
        return Ok(HttpResponse::text(format!("Opened {}", document.title)));
    }
    if let Some(note_uuid) = query_param(query, "id") {
        let Some(node) = state.graph.node(&note_uuid) else {
            return Ok(HttpResponse::not_found("Note not found"));
        };
        if state.workspace.is_some() {
            let heading = state
                .graph
                .primary_uuid_for_heading(&node.uuid)
                .map(|_| node.uuid.as_str());
            return open_graph_file(state, &node.path, heading, query);
        }
        (state.open_target)(state.graph, &node.uuid, state.default_editor, Some(1))?;
        return Ok(HttpResponse::text(format!("Opened {}", node.title)));
    }
    if let Some(handle) = query_param(query, "note") {
        let Some(file) = state
            .workspace
            .and_then(|generation| generation.navigation().file_index(&handle))
            .and_then(|index| state.graph.files().get(index))
        else {
            return Ok(HttpResponse::not_found("Note no longer available"));
        };
        return open_graph_file(state, &file.path, None, query);
    }
    if let Some(file) = query_param(query, "file") {
        let Some(target) = resolve_file_request(state, &file) else {
            return Ok(HttpResponse::not_found("File not found"));
        };
        (state.open_target)(
            state.graph,
            &target.path.to_string_lossy(),
            state.default_editor,
            Some(1),
        )?;
        return Ok(HttpResponse::text(format!(
            "Opened {}",
            target.request_path
        )));
    }
    Ok(HttpResponse::not_found("Missing target"))
}

fn open_graph_file(
    state: &ServeState<'_>,
    path: &Path,
    heading_id: Option<&str>,
    query: Option<&str>,
) -> Result<HttpResponse> {
    let Some(generation) = state.workspace else {
        return Ok(HttpResponse::not_found("Workspace unavailable"));
    };
    let canonical = std::fs::canonicalize(path)?;
    if !assets::is_db_asset_allowed(&canonical, state.config.resolved_db_root()) {
        return Ok(HttpResponse::not_found("Note no longer available"));
    }
    let line = if let Some(id) = heading_id {
        let current = std::fs::read_to_string(&canonical)?;
        let parsed = parse_note(&current);
        let Some(heading) = parsed
            .headings
            .iter()
            .find(|heading| heading.uuid.as_deref() == Some(id))
        else {
            return Ok(HttpResponse::not_found("Heading no longer available"));
        };
        heading.line_number
    } else if let Some(line) = section_line(generation, query) {
        let live = std::fs::read_to_string(&canonical)?;
        let matched_line = generation.graph.file(path).is_some_and(|file| {
            file.raw_content.as_deref() == Some(&live)
                && file
                    .parsed
                    .headings
                    .iter()
                    .any(|heading| heading.line_number == line)
        });
        if matched_line { line } else { 1 }
    } else {
        1
    };
    (state.open_target)(
        state.graph,
        &canonical.to_string_lossy(),
        state.default_editor,
        Some(line),
    )?;
    Ok(HttpResponse::text("Opened note".into()))
}

pub(crate) fn resolve_file_target(config: &WebConfig, requested: &str) -> Result<FileTarget> {
    let requested_path = Path::new(requested);
    let db_candidate = config.resolved_db_root().join(requested_path);
    let candidate = if requested_path.is_absolute() {
        requested_path.to_path_buf()
    } else if db_candidate.exists() {
        db_candidate
    } else {
        requested_path.to_path_buf()
    };
    file_target_from_path(config, &candidate)
}

fn resolve_file_request(state: &ServeState<'_>, requested: &str) -> Option<FileTarget> {
    let target = resolve_file_target(state.config, requested).ok()?;
    if let Some(InitialTarget::File(initial)) = state.initial_target {
        return (initial.path == target.path).then_some(target);
    }
    #[cfg(test)]
    if state.workspace.is_none() && target.path.starts_with(state.config.resolved_db_root()) {
        return Some(target);
    }
    None
}

fn file_target_from_path(config: &WebConfig, candidate: &Path) -> Result<FileTarget> {
    let format = file_format(candidate)
        .ok_or_else(|| anyhow::anyhow!("Not a supported file: {}", candidate.display()))?;
    let root = std::fs::canonicalize(config.resolved_db_root()).with_context(|| {
        format!(
            "Failed to resolve db root '{}'",
            config.resolved_db_root().display()
        )
    })?;
    let path = std::fs::canonicalize(candidate)
        .with_context(|| format!("Failed to resolve file '{}'", candidate.display()))?;
    if !path.is_file() {
        anyhow::bail!("Not a file: {}", candidate.display());
    }
    let request_path = path.strip_prefix(&root).map_or_else(
        |_| path.to_string_lossy().into_owned(),
        |relative| relative.to_string_lossy().into_owned(),
    );
    Ok(FileTarget {
        path,
        request_path,
        format,
    })
}

fn file_format(path: &Path) -> Option<FileFormat> {
    path.extension().and_then(|extension| {
        let extension = extension.to_string_lossy();
        if extension.eq_ignore_ascii_case("org") {
            Some(FileFormat::Org)
        } else if extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        {
            Some(FileFormat::Markdown)
        } else {
            None
        }
    })
}

fn split_target(target: &str) -> (&str, Option<&str>) {
    match target.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (target, None),
    }
}

fn route_for_path(path: &str) -> Route<'_> {
    if let Some(font_name) = path.strip_prefix("/font/") {
        return Route::Font(font_name);
    }
    if let Some(path) = path.strip_prefix("/workspace/") {
        return Route::Workspace(path);
    }
    match path {
        "/" => Route::Root,
        "/preview" => Route::Preview,
        "/asset" => Route::Asset,
        "/markdown-asset" => Route::MarkdownAsset,
        "/project-asset" => Route::ProjectAsset,
        "/favicon.svg" => Route::Favicon,
        "/open" => Route::Open,
        _ => Route::NotFound,
    }
}

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    query?.split('&').find_map(|part| {
        let (k, v) = part.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: assets::ContentType,
    body: &[u8],
) -> Result<()> {
    write_headers(stream, status, content_type, body.len())?;
    stream.write_all(body)?;
    Ok(())
}

fn write_headers(
    stream: &mut TcpStream,
    status: u16,
    content_type: assets::ContentType,
    content_len: usize,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        _ => "Internal Server Error",
    };
    let sandbox = if content_type == assets::ContentType::Svg {
        "Content-Security-Policy: sandbox\r\n"
    } else {
        ""
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {content_len}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: same-origin\r\nCache-Control: no-store\r\n{sandbox}\r\n"
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_http_request_line() {
        let request = HttpRequest::parse("HEAD /asset?note=a&kind=file HTTP/1.1\r\n").unwrap();

        assert_eq!(request.method, HttpMethod::Head);
        assert_eq!(request.path, "/asset");
        assert_eq!(request.query, Some("note=a&kind=file"));
    }

    #[test]
    fn request_line_uses_second_token_as_target_and_defaults_when_absent() {
        let request = HttpRequest::parse("GET HTTP/1.1\r\n").unwrap();

        assert_eq!(request.method, HttpMethod::Get);
        assert_eq!(request.path, "HTTP/1.1");
        assert_eq!(request.query, None);

        let request = HttpRequest::parse("GET\r\n").unwrap();
        assert_eq!(request.path, "/");
    }

    #[test]
    fn rejects_unsupported_http_method() {
        assert!(HttpRequest::parse("DELETE / HTTP/1.1\r\n").is_none());
        assert!(HttpRequest::parse("\r\n").is_none());
    }

    #[test]
    fn asset_request_from_query_decodes_and_validates_kind() {
        let request = AssetRequest::from_query(Some(
            "note=alpha%201&kind=attachment&target=dir%2Fpic%20one.png",
        ))
        .ok()
        .unwrap();

        assert_eq!(request.note_uuid, "alpha 1");
        assert_eq!(request.kind, assets::AssetKind::Attachment);
        assert_eq!(request.target, "dir/pic one.png");
    }

    #[test]
    fn asset_request_from_query_preserves_missing_and_unknown_errors() {
        let missing = AssetRequest::from_query(Some("kind=file&target=x"))
            .err()
            .unwrap();
        assert_eq!(missing.status, 404);
        assert_eq!(String::from_utf8(missing.body).unwrap(), "Missing note");

        let unknown = AssetRequest::from_query(Some("note=n&kind=bad&target=x"))
            .err()
            .unwrap();
        assert_eq!(unknown.status, 404);
        assert_eq!(
            String::from_utf8(unknown.body).unwrap(),
            "Unknown asset kind"
        );
    }

    #[test]
    fn url_path_decoding_preserves_literal_plus_characters() {
        assert_eq!(
            percent_decode_url_path("assets%2Fpic%20one%2Btwo.png"),
            "assets/pic one+two.png"
        );
    }
}
