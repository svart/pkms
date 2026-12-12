# Large graph viewer

## Goal

Make the browser layout and display a synthetic graph of one million nodes
and five million links. Keep the CLI and the server independent of layout.
Measure time to settle, redraw cost and the limits of the test environment.
Baseline revision is `c6eafa9` on master.

## Design and sequence

1. Establish a repeatable worker baseline using the existing D3 path on a
   bounded input. Use identical input for the accelerated path.
2. Build the browser layout as a dependency-free Rust WASM module. Embed
   the release asset alongside the worker so ordinary builds stay offline.
   Keep worker revisions, dragging, physics, live updates and reduced motion.
3. Index positions in the browser. Draw aggregates at overview scale and
   resolve individual nodes as the camera zooms. Use WebGL2 where available.
   Keep Canvas and D3 usable independently of hardware and WASM support.
4. Review the worker and renderer independently, then exercise the served
   viewer. Test small graphs and the transition at 10,000 visible nodes.
5. Run the synthetic matrix and repository gates. Record timings, input
   shape, renderer, limitations and reproduction steps.

## Acceptance

Require finite settled coordinates, a usable overview, zoom and selection,
working fallback paths, and passing workspace and Chromium checks. Measure
10K, 100K and 1M nodes. Distinguish worker and drawing costs from loading
a real catalog. Check memory pressure and main-thread work before inferring
interactive performance. The browser continues to consume the existing
graph endpoint. Reader and CLI command behavior are outside this change.

Track acceptance in [todo.md](todo.md).
