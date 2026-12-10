use super::{Diagnostic, Document, Evidence, Link, Project, Relation, RelationKind};
use std::path::{Path, PathBuf};

pub struct LinkedDocument<'a> {
    pub reference: String,
    pub source: &'a str,
    pub root: &'a Path,
    pub document: &'a Document,
}

#[derive(Clone, Copy)]
pub enum LinkedTarget<'a> {
    Document {
        reference: &'a str,
        line: Option<usize>,
    },
    Asset {
        path: &'a Path,
        fragment: Option<&'a str>,
    },
}

impl Project {
    /// Build a viewer from documents and links already selected by the caller.
    pub fn from_linked_documents(documents: Vec<LinkedDocument<'_>>) -> Self {
        let documents = documents
            .into_iter()
            .map(|input| {
                let mut document = input.document.clone();
                document.id = input.reference;
                document.linked_root = Some(input.root.to_owned());
                document.linked_source = Some(input.source.to_owned());
                document.links.clear();
                document.source_anchors.clear();
                (document.id.clone(), document)
            })
            .collect();

        Self {
            documents,
            relations: Vec::new(),
            diagnostics: Vec::new(),
            root: PathBuf::new(),
            linked_aliases: Default::default(),
            file_aliases: Default::default(),
            available: Default::default(),
        }
    }

    pub fn add_linked_alias(&mut self, alias: String, reference: &str) {
        if self.documents.contains_key(reference) && !self.documents.contains_key(&alias) {
            self.linked_aliases.insert(alias, reference.to_owned());
        }
    }

    pub fn add_linked_target(&mut self, source: &str, declared: &str, target: LinkedTarget<'_>) {
        let link = match target {
            LinkedTarget::Document { reference, line }
                if self.documents.contains_key(reference) =>
            {
                if source != reference {
                    self.relations.push(Relation {
                        source: source.to_owned(),
                        target: reference.to_owned(),
                        kind: RelationKind::Link,
                        evidence: None,
                    });
                }
                Link::Document {
                    id: reference.to_owned(),
                    line,
                }
            }
            LinkedTarget::Asset { path, fragment } => Link::Asset {
                path: path.to_owned(),
                fragment: fragment.map(str::to_owned),
            },
            LinkedTarget::Document { .. } => return,
        };
        if let Some(doc) = self.documents.get_mut(source) {
            doc.links.insert(declared.to_owned(), link);
        }
    }

    pub fn add_linked_relation(
        &mut self,
        source: &str,
        target: &str,
        kind: &str,
        evidence: Option<(&str, usize, &str)>,
    ) {
        let kind = match kind {
            "citation" => RelationKind::Citation,
            "bibliography" => RelationKind::Bibliography,
            _ => return,
        };
        if self.documents.contains_key(source) && self.documents.contains_key(target) {
            self.relations.push(Relation {
                source: source.to_owned(),
                target: target.to_owned(),
                kind,
                evidence: evidence
                    .filter(|(path, _, _)| self.documents.contains_key(*path))
                    .map(|(path, line, text)| Evidence {
                        path: path.to_owned(),
                        line,
                        text: text.to_owned(),
                    }),
            });
        }
    }

    pub fn finish_linked_view(&mut self) {
        self.collect_source_anchors();
    }

    pub fn add_linked_diagnostic(
        &mut self,
        source: &str,
        target: &str,
        line: usize,
        reason: &'static str,
    ) {
        self.diagnostics.push(Diagnostic {
            source: source.to_owned(),
            target: target.to_owned(),
            line: Some(line),
            reason,
        });
    }
}
