# ifPDF View

ifPDF View is a free, open-source viewer of production PDF for print, with quality control: separations, total ink coverage, densities and measuring. It is a native desktop application written in Rust for macOS, Windows and Linux, built on ifPDF Engine.

## Download

The official build for macOS, Windows and Linux is at <https://ifpdf.app>. It is not a straight build of this repository: it also contains closed-source tools and comes under its own license. For open code only, build View from this source: see "Building" below.

## What changed

Every update of this repository, with its commit: [CHANGELOG.md](CHANGELOG.md), in Russian [CHANGELOG.ru.md](CHANGELOG.ru.md).

## Report a problem

In View, choose Help › Report a Problem…: describe the problem, then choose what goes with it: a snapshot of the window, your own pictures, and the PDF only when you tick it. Then press Send, or Save Zip… and upload the zip at <https://report.ifpdf.app/>. Reports are private: only you and the people who sort reports see them, and you get a number and a link to follow yours. There is no public issue tracker here, and pull requests are not taken.

## License

Copyright 2026 Fisyuk Ilya. ifPDF View is published under the GNU Affero General Public License, version 3 only (AGPL-3.0-only); the text is in `LICENSE`. Whoever builds a program on View publishes that program's code under AGPL-3.0 or takes another license from the author.

The ifPDF logo is not under this license: © 2026 Fisyuk Ilya, all rights reserved; it may be used unchanged to refer to ifPDF.

View is built on ifPDF Engine, <https://github.com/fisyuk/if-pdf-engine>, under Apache-2.0.

## Building

Rust 1.100 or later, then:

```sh
cargo build --release -p ifpdf-view
```

The program is `target/release/ifpdf-view` (`ifpdf-view.exe` on Windows). Cargo fetches ifPDF Engine from its public repository. On Linux the build needs a C compiler, `pkg-config` and the fontconfig headers; on Ubuntu, `sudo apt-get install build-essential pkg-config git libfontconfig1-dev`.
