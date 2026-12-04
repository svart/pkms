use std::io::Write;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::NoteCreationConfig;
use crate::commands::new::NewOptions;
use crate::project::{Format, Project};

#[derive(Serialize)]
pub struct MarkdownOutput {
    pub format: &'static str,
    pub filename: String,
    pub path: PathBuf,
    pub title: String,
    pub created: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<MarkdownSection>,
}

#[derive(Serialize)]
pub struct MarkdownSection {
    pub title: String,
    pub line: usize,
    pub anchor: String,
}

pub fn find_markdown_heading_target(
    config: &NoteCreationConfig,
    target: &str,
) -> Result<Option<PathBuf>> {
    let root = &config.org.db_root;
    let project = Project::scan_with_rules(root, &[], &config.org.ignore_patterns)?;
    let relative = Path::new(target)
        .strip_prefix(root)
        .unwrap_or(Path::new(target));
    if let Some(doc) = relative.to_str().and_then(|path| project.document(path)) {
        return Ok((doc.format == Format::Markdown).then(|| doc.path.clone()));
    }
    let mut matches = project.documents.values().filter(|doc| doc.title == target);
    let Some(doc) = matches.next() else {
        return Ok(None);
    };
    ensure!(
        matches.next().is_none(),
        "Ambiguous note title '{target}'. Use an exact file path."
    );
    Ok((doc.format == Format::Markdown).then(|| doc.path.clone()))
}

pub fn execute(
    config: &NoteCreationConfig,
    opts: &NewOptions,
    existing: Option<&Path>,
) -> Result<MarkdownOutput> {
    ensure!(
        opts.tags.is_none() && opts.aliases.is_none(),
        "Markdown supports headings and content. Remove --tags and --aliases."
    );
    let root = config.org.db_root.canonicalize()?;
    if let Some(title) = &opts.heading {
        ensure!(opts.create, "--heading requires --create");
        let path = existing.context("Select an existing Markdown document by path or title")?;
        ensure!(
            path.starts_with(&root) && path.canonicalize()? == path,
            "Markdown path must be inside the project"
        );
        let mut source = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        source.lock()?;
        let original = std::io::read_to_string(&mut source)?;
        let (updated, heading, anchor) = pkms_md::edit::append_section(&original, title)
            .context("Cannot append a Markdown heading. Use a single-line title and close any open code block.")?;
        let parent = path.parent().context("Markdown document has no parent")?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        staged
            .as_file()
            .set_permissions(source.metadata()?.permissions())?;
        staged.write_all(updated.as_bytes())?;
        ensure!(
            path.canonicalize()? == path && std::fs::read_to_string(path)? == original,
            "Markdown document changed before the heading could be written"
        );
        staged.persist(path)?;
        let line = heading.line_number;
        return Ok(output(
            path.to_owned(),
            opts,
            Some(MarkdownSection {
                title: heading.title,
                line,
                anchor,
            }),
        ));
    }

    let heading = pkms_md::edit::heading(&opts.title, 1)
        .context("Provide a non-empty, single-line Markdown title")?;
    let slug = super::new::title_to_slug(&opts.title);
    let relative = config
        .new_notes_dir
        .strip_prefix(&config.org.db_root)
        .context("Markdown notes directory must be inside the project")?;
    let directory = owned_directory(&root, relative)?;
    let path = directory.join(format!("{slug}.md"));
    if opts.create {
        std::fs::create_dir_all(&directory)?;
        owned_directory(&root, relative)?;
        let mut staged = tempfile::NamedTempFile::new_in(&directory)?;
        writeln!(staged, "{heading}")?;
        if let Some(body) = &opts.body {
            writeln!(staged)?;
            staged.write_all(body.as_bytes())?;
            if !body.is_empty() && !body.ends_with('\n') {
                writeln!(staged)?;
            }
        }
        staged
            .persist_noclobber(&path)
            .with_context(|| format!("Cannot create {}", path.display()))?;
    }
    Ok(output(path, opts, None))
}

fn owned_directory(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            anyhow::bail!("Markdown notes directory must be inside the project");
        };
        path.push(name);
        match path.symlink_metadata() {
            Ok(metadata) => ensure!(
                metadata.is_dir(),
                "Unsafe Markdown directory {}",
                path.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

fn output(path: PathBuf, opts: &NewOptions, heading: Option<MarkdownSection>) -> MarkdownOutput {
    MarkdownOutput {
        format: "markdown",
        filename: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path,
        title: opts.title.clone(),
        created: opts.create,
        heading,
    }
}
