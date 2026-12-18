# Pinhole for SolidCraft

A [SolidCraft](https://github.com/tangency-labs/solidcraft) plugin that cuts a pinhole: a seat, a narrower bore, and a seat at the inner end. A 3D-printed robot part can then join to compatible construction pins.

![A plate, two pinholes, a section through the seats and bore, then wider seats after the end-diameter parameter changes](docs/demo.gif)

## Install

Download `pinhole.zip` from the [latest release](https://github.com/Nils-Boldt/solidcraft-pinholes/releases/latest).

In SolidCraft, open **Preferences > Plugins**, choose **Install plugin**, and pick `pinhole.zip`. The command is on the Model ribbon and in the Plugins menu. Install is desktop only.

The zip holds `plugin.json`, `pinhole.wasm`, and `icons/pinhole.svg`. Tests and source stay out of it.

To pack that zip from this repo:

```sh
cd src/pinhole && zip -r ../../pinhole.zip plugin.json pinhole.wasm icons/pinhole.svg && cd ../..
```

## Use

Open **Pinhole** and press **Cut**. One run cuts three cylinders at each chosen point and is one undo step.

| Field | Default | Role |
| --- | --- | --- |
| Placement | Sketch | Face or Sketch. The pick already in Select stays when this changes. |
| Select | picked | On a face, click the face the pinhole starts on. On a sketch, pick one or more points from that sketch. |
| All Sketch Points | off | Shown for Sketch. One pinhole at each site the Hole tool would drill that lies on the face the pinhole enters. |
| Use document parameters | on | When on, the four sizes are the document parameters `pinhole_end_diameter`, `pinhole_end_depth`, `pinhole_bore_diameter`, and `pinhole_depth`. When off, this cut stores the millimetre numbers. |
| End diameter | 6.2 mm | Both seats. Must be wider than the bore. |
| End depth | 0.82 mm | Each seat. |
| Bore diameter | 4.8 mm | The middle cylinder. |
| Depth | 8 mm | Length from the entry face. The same depth is used for every point. |

The inner end may lie inside the body. On a wall thicker than the depth, the inner seat is a floor in the material. On a wall the depth reaches or passes, the inner seat opens the far face.

Each point is one timeline folder, `Pinhole`, holding `Pinhole entry`, `Pinhole bore`, and `Pinhole inner`.

Field behaviour, the parameter cases, and what the cut refuses are in [docs/plugin.md](docs/plugin.md). Try the tool on a scrap plate before cutting a robot part.

## Build

Rust 1.88 and the commands in [docs/plugin.md](docs/plugin.md) rebuild `src/pinhole/pinhole.wasm`.

## License

MIT. See [LICENSE](LICENSE).

`src/pinhole-src/wit/plugin.wit` is copied from SolidCraft (`crates/craft-plugin/wit/plugin.wit`) and remains under [SolidCraft's MIT or Apache-2.0 license](https://github.com/tangency-labs/solidcraft).
