# Crate pkms-md

`pkms-md` provides the Markdown scanner used by the viewer and project
inventory. It exposes headings with one-based source lines, link and image
destinations, and parser events with byte offsets into the source.

The project parser mode recognizes explicit heading IDs. Both modes enable
footnotes, strikethrough, tables, and checkbox rendering syntax. Markdown
checkboxes remain document content.

`pkms-web` owns HTML rendering, highlighting, and URL rewriting.
