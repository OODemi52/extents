# Third-Party Notices

Extents' original source code is licensed under the MIT License. Distributed
Extents builds also include third-party software that remains subject to its
own license terms.

## Rawler

Extents uses Rawler for RAW image decoding and metadata extraction. Rawler is
licensed under the GNU Lesser General Public License, version 2.1
(`LGPL-2.1`). Rawler is compiled into the Rust application binaries currently
distributed by Extents.

The exact Rawler version used by a build is recorded in
`src-tauri/Cargo.lock`. Each Extents binary release provides:

- A copy of the LGPL-2.1 license.
- The corresponding Rawler source archive for the resolved version.
- The exact Extents source used to produce the release.
- Instructions for rebuilding Extents with a modified Rawler source tree.

Rawler source and project information:

- <https://github.com/dnglab/dnglab>
- <https://crates.io/crates/rawler>

The source tree contains `legal/LGPL-2.1.txt` and `legal/RELINKING.md`.
In the application and release files, look for `RAWLER-LGPL-2.1.txt` and
`RAWLER-RELINKING.md`.

## Inter

The editor uses [Inter](https://github.com/rsms/inter), copyright (c) 2016
The Inter Project Authors. The SIL Open Font License 1.1 is included as
`public/Inter-OFL.txt` in the source tree and `Inter-OFL.txt` in the
application's legal resources and release files.

## CIE spectral locus

The chromaticity plots use the International Commission on Illumination's
*Colour-matching functions of CIE 1931 standard colorimetric observer*
(CIE, Vienna, 2019). Extents converts the published XYZ functions into xy
coordinates at five-nanometre intervals from 360 to 830 nm. The resulting
`spectral-locus.json` coordinate data is distributed under the same
Creative Commons Attribution-ShareAlike 4.0 International license.
[Original dataset](https://doi.org/10.25039/CIE.DS.xvudnb9b) ·
[License](https://creativecommons.org/licenses/by-sa/4.0/)

## Little CMS

Extents uses Little CMS and its Rust bindings to interpret embedded raster
color profiles. Both are distributed under the MIT License.

Little CMS copyright (c) 1998–2026 Marti Maria Saguer.

Copyright (c) Kornel Lesiński

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

[Little CMS](https://www.littlecms.com/) · [Rust bindings](https://github.com/kornelski/rust-lcms2)

## Other Components

Extents includes additional third-party Rust and JavaScript dependencies under
their respective licenses. The package manifests and lockfiles record the exact
dependency graph used for each release. No third-party license grants any rights
to the Extents name, branding, or artwork.
