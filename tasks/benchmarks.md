# Browser graph benchmark

Run from the repository root with Chromium and Python 3 installed.
The benchmark serves the source assets on loopback and uses a fresh
browser profile per case. Rebuild the WASM asset after Rust edits.

```bash
scripts/build-web-layout.sh --check
python3 scripts/benchmark-web-graph.py
python3 scripts/benchmark-web-graph.py --layout wasm --frames 3 \
  --browser-arg=--use-angle=swiftshader --browser-arg=--enable-unsafe-swiftshader
```

The fixture starts nodes on a spiral and connects each to five other
nodes at fixed offsets, with wraparound. It checks movement, finite
coordinates, overview pixels and a hit on node zero after zooming.
Timing starts when the fixture creates the worker. After settling, it
samples 36 animation frame intervals while moving from the fitted view
to node zero and back at 1200 × 720. Frame intervals include browser
scheduling. The JSON lines also report CPU submission time.

## Results

One run on an Intel Core i7-1260P with 31 GiB RAM, Arch Linux, Chromium
159.0.8154.58 headless and Rust 1.100.1. Chromium selected Canvas 2D.
All timings are milliseconds, rounded. The overview column includes
aggregation and drawing submission after the initial spatial index build.

| Nodes | Edges | Solver | First snapshot | Settled | Overview | Frame p50 | Frame p95 |
|---:|---:|---|---:|---:|---:|---:|---:|
| 10,000 | 50,000 | D3 | 314 | 39,981 | 17 | 17 | 17 |
| 10,000 | 50,000 | WASM | 53 | 65 | 11 | 17 | 50 |
| 100,000 | 500,000 | WASM | 169 | 291 | 35 | 33 | 67 |
| 1,000,000 | 5,000,000 | WASM | 1,628 | 3,400 | 235 | 17 | 550 |

The D3 case forces the fallback by withholding the WASM asset. D3 ran
240 ticks. The multilevel solver approximates repulsion using nearby
cells and applies fewer iterations at finer levels. The layouts and
stopping rules differ. These timings compare the two implementations
as shipped and cannot isolate a language speedup. Host load affects
results, especially the D3 case, which overlapped other checks.

The million-node overview drew 298 points and 659 connections. Zoom
transitions can still block the main thread while it groups nodes and
counts connections. The 95th percentile is based on just 36 intervals.
The three-frame SwiftShader smoke run verified WebGL2 and Canvas pixels
and picking at 10K, 100K and 1M. An earlier full SwiftShader trial timed out at 180 s
before link aggregation was bounded. Hardware GPU performance is unverified.

## Scope

The matrix starts with typed arrays. A separate local smoke probe injected
one million node objects and five million links into the served viewer
at the fetch response boundary, using reduced motion and Canvas 2D.
Browser projection took 3.45 s. The next animation frame after settling
arrived at 8.03 s from injection and keyboard selection succeeded. This
probe excludes catalog I/O, network transfer and JSON decoding. A real
million-document catalog has additional costs, including metadata and
the complete graph response. The repository browser test exercises
actual catalog refresh and filtering with a 10,000-heading fixture.
