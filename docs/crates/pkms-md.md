# Crate pkms-md

`pkms-md` provides the Markdown scanner used by the viewer and project
inventory. It exposes headings with one-based source lines, link and image
destinations, and parser events with byte offsets into the source.
The edit module creates native headings and uses the same anchor assignment as
the inventory. The links module reports separate byte spans for each link use
and its editable destination. Uses of a reference link share the destination
span in its definition.

The project parser mode recognizes explicit heading IDs. Both modes enable
footnotes, strikethrough, tables, and checkbox rendering syntax. Markdown
checkboxes remain document content.

`pkms-web` owns HTML rendering, highlighting, and URL rewriting.
