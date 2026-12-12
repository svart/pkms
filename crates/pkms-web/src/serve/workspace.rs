use super::assets::ContentType;
use super::inline::{escape_html, percent_encode};
use super::page::THEME_BUTTON;
use super::{HttpResponse, page_css};

const SEARCH_ICON: &str = r#"<circle cx="11" cy="11" r="6"/><path d="m16 16 4 4"/>"#;
const GRAPH_ICON: &str = r#"<path d="m8 10 8-4M8 14l8 4m2-10v8"/><circle cx="6" cy="12" r="2"/><circle cx="18" cy="5" r="2"/><circle cx="18" cy="19" r="2"/>"#;
const NEIGHBORS_ICON: &str = r#"<path d="m12 10 0-4m-2 7-4 3m8-3 4 3"/><circle cx="12" cy="12" r="2"/><circle cx="12" cy="4" r="2"/><circle cx="4" cy="18" r="2"/><circle cx="20" cy="18" r="2"/>"#;
const SETTINGS_ICON: &str = r#"<path d="M4 6h16M4 12h16M4 18h16"/><circle cx="8" cy="6" r="2" fill="var(--surface)"/><circle cx="16" cy="12" r="2" fill="var(--surface)"/><circle cx="11" cy="18" r="2" fill="var(--surface)"/>"#;
const BACK_ICON: &str = r#"<path d="m11 5-7 7 7 7M4 12h16"/>"#;

fn icon(paths: &str) -> String {
    format!(
        r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{paths}</svg>"#
    )
}

fn icon_button(label: &str, attrs: &str, paths: &str) -> String {
    let icon = icon(paths);
    format!(
        r#"<button type="button" class="workspace-icon" aria-label="{label}" data-tooltip="{label}" {attrs}>{icon}</button>"#
    )
}

fn icon_link(label: &str, href: &str, attrs: &str, paths: &str) -> String {
    let icon = icon(paths);
    format!(
        r#"<a class="workspace-icon" href="{href}" aria-label="{label}" data-tooltip="{label}" {attrs}>{icon}</a>"#
    )
}

fn theme_icon() -> String {
    THEME_BUTTON.replace(
        r#"class="theme-toggle""#,
        r#"class="theme-toggle workspace-icon" aria-label="Theme" data-tooltip="Theme""#,
    )
}

const PALETTE: &str = r#"
<dialog class="launcher" aria-labelledby="launcher-title">
  <form method="dialog" class="launcher-header">
    <label for="launcher-query" id="launcher-title">Search notes</label>
    <div class="launcher-scopes" role="group" aria-label="Search scope"></div>
    <button type="submit" class="workspace-button" aria-label="Close search">Close</button>
  </form>
  <input id="launcher-query" type="search" maxlength="200" autofocus
    placeholder="Find a note, heading, or phrase…" role="combobox"
    aria-expanded="false" aria-controls="launcher-results" aria-autocomplete="list"
    autocomplete="off" spellcheck="false">
  <p class="launcher-status" role="status"></p>
  <ul id="launcher-results" role="listbox" aria-label="Results"></ul>
  <footer class="launcher-footer">
    <label><input type="checkbox" id="launcher-context" aria-controls="launcher-preview"> Context</label>
    <label class="workspace-source" hidden>Source
      <select id="launcher-source"><option value="">All sources</option></select>
    </label>
  </footer>
  <aside id="launcher-preview" class="launcher-preview note-body" aria-label="Result context" tabindex="0" hidden></aside>
</dialog>
<p class="workspace-status" role="status" hidden></p>
<script defer src="/workspace/palette.js"></script>
<script defer src="/workspace/navigation.js"></script>
"#;

pub(super) fn reader(
    html: &str,
    note: Option<&str>,
    focus: Option<&str>,
    section: Option<usize>,
    stale: bool,
    open: Option<&str>,
) -> String {
    let graph = focus.map_or_else(
        || "/workspace/graph".to_owned(),
        |focus| format!("/workspace/graph?focus={}", percent_encode(focus)),
    );
    let section = section.map_or_else(String::new, |line| format!("h-{line}"));
    let search = icon_button("Search", "data-search-open", SEARCH_ICON);
    let graph = icon_link("Focus graph", &graph, "data-current-graph", GRAPH_ICON);
    let controls = format!(r#"<div class="note-actions">{search}{graph}"#);
    let html = html.replacen(r#"<div class="note-actions">"#, &controls, 1);
    let html = if let Some(open) = open {
        replace_open_url(html, open)
    } else {
        html
    };
    let html = html
        .replacen(THEME_BUTTON, &theme_icon(), 1)
        .replacen(
            r#"<button type="button" class="open-note-button" "#,
            r#"<button type="button" class="open-note-button workspace-icon" aria-label="Open in Emacs" data-tooltip="Open in Emacs" "#,
            1,
        )
        .replacen(
            ">Open in Emacs</button>",
            r#"><img src="/workspace/emacs.svg" alt=""></button>"#,
            1,
        );
    let page = html.replacen(
        "</head>",
        r#"<link rel="stylesheet" href="/workspace/style.css"></head>"#,
        1,
    );
    let info = format!(
        r#"<span id="workspace-note" data-note="{}" data-section="{section}" data-stale="{stale}" hidden></span>"#,
        escape_html(note.unwrap_or_default())
    );
    page.replacen("</body>", &format!("{info}{PALETTE}</body>"), 1)
}

fn replace_open_url(mut html: String, open: &str) -> String {
    if let Some((start, end)) = html.find("data-open-url=\"").and_then(|start| {
        let start = start + "data-open-url=\"".len();
        Some((start, start + html[start..].find('"')?))
    }) {
        html.replace_range(start..end, &escape_html(open));
    }
    html
}

pub(super) fn home() -> String {
    shell(
        "Notes",
        &format!(
            r#"
      <main class="workspace-home">
        <h1>Notes</h1>
        <button class="home-search" type="button" data-search-open>
          <span>Search notes</span><kbd>Ctrl Shift Space</kbd>
        </button>
        <a class="workspace-button" href="/workspace/graph">Explore graph</a> {THEME_BUTTON}
        <section class="home-recents" hidden><h2>Recent notes</h2><ul></ul></section>
      </main>"#
        ),
        "",
    )
}

pub(super) fn graph_page() -> String {
    let search = icon_button("Search", "data-search-open", SEARCH_ICON);
    let theme = theme_icon();
    let mode = icon_button("Neighbors", "data-graph-mode", NEIGHBORS_ICON);
    let full_icon = icon(GRAPH_ICON);
    let neighbor_icon = icon(NEIGHBORS_ICON);
    let settings = icon_button(
        "Graph settings",
        r#"data-graph-settings popovertarget="graph-settings""#,
        SETTINGS_ICON,
    );
    let back = icon_link("Back to note", "/", "data-graph-back", BACK_ICON);
    let content = format!(
        r#"
      <main class="graph-workspace" aria-label="Note graph">
        <canvas class="graph-canvas" tabindex="0" aria-label="Note graph" aria-describedby="graph-keys"></canvas>
        <p class="workspace-sr-only" id="graph-keys">Use the arrow keys to select a node, Enter to open its note, and Escape to clear selection.</p>
        <div class="graph-back">{back}</div>
        <div class="graph-actions">{search}{theme}{mode}{settings}</div>
        <template data-graph-full-icon>{full_icon}</template>
        <template data-graph-neighbor-icon>{neighbor_icon}</template>
        <p class="workspace-status" data-graph-error role="status" hidden></p>
        <p class="graph-selection" data-graph-selection aria-live="polite"></p>
        <div id="graph-settings" class="graph-settings" popover role="region" aria-labelledby="graph-settings-title">
          <div class="graph-settings-controls">
            <h2 id="graph-settings-title">Graph settings</h2>
            <label class="workspace-source" hidden>Source
              <select id="graph-source"><option value="">All sources</option></select>
            </label>
            <fieldset>
              <legend>Nodes</legend>
              <label><input type="radio" name="graph-nodes" value="all" checked> Notes and subnotes</label>
              <label><input type="radio" name="graph-nodes" value="notes"> Notes only</label>
            </fieldset>
            <label><input type="checkbox" name="graph-dailies"> Show daily notes</label>
            <fieldset class="graph-link-settings">
              <legend>Links</legend>
              <div class="graph-link-row"><span>Ordinary links</span>
                <button class="graph-link-swatch" type="button" data-link-color="ordinary" aria-label="Ordinary link color" aria-haspopup="dialog"></button>
              </div>
              <div class="graph-link-row"><label><input type="checkbox" name="graph-arrows" checked> Arrows</label></div>
              <div class="graph-link-row" data-graph-index hidden>
                <label><input type="checkbox" name="graph-index" checked> Project index</label>
                <button class="graph-link-swatch" type="button" data-link-color="citation" aria-label="Project index link color" aria-haspopup="dialog"></button>
              </div>
              <div class="graph-link-row" data-graph-bibliography hidden>
                <label><input type="checkbox" name="graph-bibliography"> Biblio links</label>
                <button class="graph-link-swatch" type="button" data-link-color="bibliography" aria-label="Bibliography link color" aria-haspopup="dialog"></button>
              </div>
            </fieldset>
            <fieldset>
              <legend>Node coloring</legend>
              <label><input type="radio" name="graph-coloring" value="degree" checked> Degree</label>
              <label><input type="radio" name="graph-coloring" value="groups"> Groups</label>
            </fieldset>
            <fieldset class="graph-physics graph-sliders" data-settings-group="physics">
              <legend>Physics</legend>
              <div class="graph-slider">
                <label for="graph-repulsion">Repulsion</label><output for="graph-repulsion"></output>
                <input id="graph-repulsion" name="repulsion" type="range" min="0" max="2000" step="10" value="910">
              </div>
              <div class="graph-slider">
                <label for="graph-link-strength">Link strength</label><output for="graph-link-strength"></output>
                <input id="graph-link-strength" name="linkStrength" type="range" min="0" max="0.50" step="0.01" value="0.06">
              </div>
              <div class="graph-slider">
                <label for="graph-gravity">Gravity</label><output for="graph-gravity"></output>
                <input id="graph-gravity" name="gravity" type="range" min="0" max="0.12" step="0.001" value="0.01">
              </div>
              <div class="graph-slider">
                <label for="graph-settling">Settling speed</label><output for="graph-settling"></output>
                <input id="graph-settling" name="settling" type="range" min="0.004" max="0.08" step="0.001" value="0.016">
              </div>
              <button class="workspace-button" type="button" data-reset-physics>Reset physics</button>
            </fieldset>
            <fieldset class="graph-sliders" data-settings-group="labels">
              <legend>Node names</legend>
              <div class="graph-slider">
                <label for="graph-label-zoom">Show names at zoom</label><output for="graph-label-zoom"></output>
                <input id="graph-label-zoom" name="zoom" type="range" min="0" max="5" step="0.05" value="1.10">
              </div>
              <div class="graph-slider">
                <label for="graph-label-length">Characters to keep</label><output for="graph-label-length"></output>
                <input id="graph-label-length" name="length" type="range" min="4" max="120" step="1" value="42">
              </div>
            </fieldset>
            <fieldset class="graph-sliders" data-settings-group="view">
              <legend>Navigation</legend>
              <div class="graph-slider">
                <label for="graph-scroll-sensitivity">Scroll zoom sensitivity</label><output for="graph-scroll-sensitivity"></output>
                <input id="graph-scroll-sensitivity" name="scrollSensitivity" type="range" min="5" max="100" step="5" value="25">
              </div>
            </fieldset>
          </div>
          <dialog class="graph-color-dialog" aria-labelledby="graph-color-title">
            <form method="dialog">
              <header>
                <h2 id="graph-color-title">Link color</h2>
                <button class="workspace-button" type="button" data-color-default>Default</button>
              </header>
              <label for="graph-color-picker">Color picker</label>
              <input type="color" id="graph-color-picker">
              <label for="graph-color-code">RGB color code</label>
              <input id="graph-color-code" type="text" placeholder="&#35;RRGGBB or R, G, B" spellcheck="false" autocomplete="off" required autofocus>
              <footer>
                <button class="workspace-button" type="submit">Apply</button>
                <button class="workspace-button" type="button" data-color-cancel>Cancel</button>
              </footer>
            </form>
          </dialog>
        </div>
      </main>"#
    );
    shell("Graph", &content, "")
}

fn shell(title: &str, main: &str, script: &str) -> String {
    let theme = include_str!("theme.js");
    let css = page_css();
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · PKMS</title><link rel="icon" href="/favicon.svg" type="image/svg+xml">
<script>{theme}</script><style>{css}</style><link rel="stylesheet" href="/workspace/style.css">
</head><body class="workspace-shell">{main}{PALETTE}{script}</body></html>"#
    )
}

pub(super) fn asset(path: &str) -> Option<HttpResponse> {
    let (content_type, body) = match path {
        "style.css" => (ContentType::Css, include_bytes!("workspace.css").as_slice()),
        "navigation.js" => (
            ContentType::JavaScript,
            include_bytes!("workspace-nav.js").as_slice(),
        ),
        "reader.js" => (
            ContentType::JavaScript,
            include_bytes!("page.js").as_slice(),
        ),
        "graph-layout.wasm" => (
            ContentType::Wasm,
            include_bytes!("graph-layout.wasm").as_slice(),
        ),
        "graph-renderer.js" => (
            ContentType::JavaScript,
            include_bytes!("graph-renderer.js").as_slice(),
        ),
        "graph-worker.js" => (
            ContentType::JavaScript,
            include_bytes!("graph-worker.js").as_slice(),
        ),
        "palette.js" => (
            ContentType::JavaScript,
            include_bytes!("palette.js").as_slice(),
        ),
        "d3-force.js" => (
            ContentType::JavaScript,
            include_bytes!("vendor/d3-force.js").as_slice(),
        ),
        "d3-force-license" => (
            ContentType::PlainText,
            include_bytes!("vendor/D3-LICENSES.txt").as_slice(),
        ),
        "graph.js" => (
            ContentType::JavaScript,
            include_bytes!("graph.js").as_slice(),
        ),
        "emacs.svg" => (ContentType::Svg, include_bytes!("emacs.svg").as_slice()),
        "emacs-icon-license" => (
            ContentType::PlainText,
            include_bytes!("LICENSE-Emacs-Icon.txt").as_slice(),
        ),
        _ => return None,
    };
    Some(HttpResponse {
        status: 200,
        content_type,
        body: body.to_vec(),
    })
}
