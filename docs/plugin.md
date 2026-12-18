# Pinhole plugin

A command plugin. One run cuts three cylinders per point and is one undo step. It does not add a Hole type.

The footer button is **Cut**. Placement, Select and All Sketch Points come first. Use document parameters sits just above the four sizes. There are no folded sections.

| Field | Default | Role |
| --- | --- | --- |
| Placement | Sketch | Face or Sketch. Select stays the active pick when this changes, and the pick already in Select stays. |
| Select | picked | A face, or sketch points. On a face, click the face the pinhole starts on. On a sketch, pick one or more points from that sketch. With All Sketch Points on, a point or a curve of the sketch is enough. Changing Placement or All Sketch Points keeps this pick, and Select stays active. |
| All Sketch Points | last sketch placement, otherwise off | Shown for Sketch. One pinhole at each site the Hole tool's All Sketch Points would drill that lies on the face the pinhole enters, perpendicular to the sketch. A site that does not lie on that face is left out. A sketch placement keeps the box for the next time the dialog opens. |
| Use document parameters | on | Omitted means on. When on, the four sizes are the document parameters. If this design already has all four, the size fields show those values and cannot be edited, and this cut does not change them. If it does not, the size fields start from the last cut and this cut creates the parameters. When off, this cut stores the millimetre numbers and does not read, create, or change those parameters. |
| End diameter | 6.2 | Both seats. Must be wider than the bore. |
| End depth | 0.82 | Each seat. The entry seat is measured from the entry face, the inner seat back from the depth. |
| Bore diameter | 4.8 | The middle cylinder. |
| Depth | 8 | Length of the pinhole from the entry face. The bore length is depth minus two end depths. The same depth is used for every point. |

The four sizes have three states.

With Use document parameters on, and this design already has `pinhole_end_diameter`, `pinhole_end_depth`, `pinhole_bore_diameter` and `pinhole_depth`, the four fields are locked to those evaluated lengths. A length greater than 0 is shown even when the seat check will refuse it. A non-positive length locks its row and leaves the number unset, because the size field only accepts a number greater than 0. A name that exists and is not a length does the same. The cut then refuses and changes nothing. The checkbox hint is "The four sizes are this design's parameters." This cut does not create or change the parameters. A formula in the parameter table is left as it is. A number typed before the rows locked can stay on a greyed row; the cut uses the parameters.

With Use document parameters on, and one of those names missing, the fields stay editable. They start from the last successful cut, in any design. With nothing saved yet, they stay at the defaults above. This cut creates the missing names, as favourites, and updates an existing length whose value differs from the dialog. A name that already exists as something other than a length is refused.

With Use document parameters off, the fields are editable in the same way, and the dialog does not read the document parameters. The cut stores the millimetre numbers and does not read, create, or change the four parameters. The reply leaves out `parameters`.

A size the user has typed stays on screen, and a value supplied by a script stays. Last-used sizes live in the user profile under `last`, shared by every design, not in the design. The All Sketch Points box lives there too, under `all_points`. A sketch placement stores the box; a face placement leaves it as it was. An old preset library under `templates` is removed on the next successful cut.

With Use document parameters on, the three cylinders store expressions in those four names: the diameters, the seat and bore lengths, and the base shifted along the cut axis. Editing a parameter rebuilds every pinhole in that design that was cut this way. A formula belongs in the parameter table (`4.8 mm + clearance`).

The 0.1 mm overrun that opens a far face is chosen once, when the hole is cut. A later depth change moves the seats along the original axis. It does not turn a blind hole into a through hole, or the reverse.

The inner end may lie inside the body. On a wall thicker than the depth, the inner seat is a floor in the material. On a wall the depth reaches or passes, the inner seat opens the far face. Seats that meet are refused before the cut. A picked sketch point that is not on the face the pinhole enters is refused before the cut. Picked points from two sketches are refused before the cut. All Sketch Points uses the same sites as the Hole tool's All Sketch Points, leaves out a site that is not on that face, and cuts the ones that remain. If none remain, the run is refused before the cut. If the sketch has no such sites, the Hole tool's message is shown.

Each point is one timeline folder, `Pinhole`, holding the three cuts `Pinhole entry`, `Pinhole bore`, and `Pinhole inner`. A later point in the same run is numbered from 2, folder and cuts alike. Two or more points in one run also sit in a folder named `Pinholes`.

## Build

`rust-toolchain.toml` at the repo root selects Rust 1.88 and the `wasm32-unknown-unknown` target. `wit-bindgen` 0.63 needs that compiler. `wasm-tools` 1.258.3 matches Rust 1.87 if that is the compiler on `PATH` outside this repo; 1.264 and newer ask for Rust 1.88.

```sh
cargo install wasm-tools --version 1.258.3 --locked
cargo build --release --target wasm32-unknown-unknown --manifest-path src/pinhole-src/Cargo.toml
wasm-tools component new src/pinhole-src/target/wasm32-unknown-unknown/release/pinhole_src.wasm -o src/pinhole/pinhole.wasm
solidcraft-cli plugin check src/pinhole
solidcraft-cli plugin test src/pinhole --require-cases
```

`src/pinhole-src/wit/plugin.wit` is copied from SolidCraft (`crates/craft-plugin/wit/plugin.wit`) and remains under SolidCraft's MIT or Apache-2.0 license. Replace it when that contract changes, then rebuild.

## Install

Zip the manifest, the component, and the ribbon icon, without `tests/` and without source:

```sh
cd src/pinhole && zip -r ../../pinhole.zip plugin.json pinhole.wasm icons/pinhole.svg && cd ../..
```

In SolidCraft, open Preferences > Plugins, choose Install plugin, and pick `pinhole.zip`. The entry is on the Model ribbon and in the Plugins menu. Install is documented as desktop only.

Try the tool on a scrap plate before cutting a robot part.
