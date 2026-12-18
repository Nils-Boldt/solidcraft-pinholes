wit_bindgen::generate!({ path: "wit", world: "command-dialog-plugin" });

use craft::plugin::commands;
use craft::plugin::types::{FieldFailure, PluginError};
use craft::plugin::user_storage;
use exports::craft::plugin::dialog_provider;
use exports::craft::plugin::entry::Guest;
use serde_json::{Map, Value, json};

struct Plugin;

/// How far a cylinder runs past a face it opens, in millimetres.
const RUN_ON: f64 = 0.1;
/// How far neighbouring cylinders overlap, so the three cuts are one void.
const OVERLAP: f64 = 0.001;

const END_DIAMETER: &str = "pinhole_end_diameter";
const END_DEPTH: &str = "pinhole_end_depth";
const BORE_DIAMETER: &str = "pinhole_bore_diameter";
const DEPTH_NAME: &str = "pinhole_depth";
const LAST_KEY: &str = "last";
const ALL_POINTS_KEY: &str = "all_points";
const SIZE_FIELDS: [&str; 4] = ["end_diameter", "end_depth", "bore_diameter", "depth"];
const SIZE_NAMES: [&str; 4] = [END_DIAMETER, END_DEPTH, BORE_DIAMETER, DEPTH_NAME];

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        match entry.as_str() {
            "pinhole" => cut_pinhole(&params),
            _ => Err(invalid("entry", format!("no entry `{entry}`"))),
        }
    }
}

impl dialog_provider::Guest for Plugin {
    fn update_fields(entry: String, values: String) -> Result<String, PluginError> {
        if entry != "pinhole" {
            return Ok("{}".into());
        }
        let values: Value = serde_json::from_str(&values).unwrap_or_else(|_| json!({}));
        Ok(prefill(&values).to_string())
    }
}

enum Placement<'a> {
    Face { body: &'a str, position: [f64; 3] },
    Sketch { sketch: u64, points: Vec<String> },
    /// Every point placed in the sketch, not the corners of its lines and curves.
    AllInSketch { sketch: u64 },
}

#[derive(Clone, Copy)]
struct Profile {
    end_diameter: f64,
    end_depth: f64,
    bore_diameter: f64,
    depth: f64,
}

/// Length expressions stored on the three cylinders. Document parameters, or millimetre literals.
struct Lengths {
    end_diameter: String,
    end_depth: String,
    bore_diameter: String,
    depth: String,
}

struct Site {
    body: String,
    origin: [f64; 3],
    /// Unit direction from the entry face into the material.
    direction: [f64; 3],
    label: String,
    point: String,
}

fn cut_pinhole(params: &Value) -> Result<String, PluginError> {
    let job = job(params)?;
    let placement = placement(params)?;
    let use_parameters = job.use_document_parameters;
    // Names already in the design are left as they are, formulas included. A missing name is
    // created from the dialog, then the cut uses whatever those parameters evaluate to.
    let profile = if use_parameters && !job.parameters_present {
        ensure_parameters(&job.profile)?;
        evaluated_profile()?
    } else {
        job.profile
    };
    let lengths = lengths(&profile, use_parameters);
    let sites = sites(&placement)?;
    let mut made = Vec::with_capacity(sites.len());
    for site in &sites {
        let features = cut_site(site, &profile, &lengths)?;
        let name = format!("Pinhole{}", site.label);
        let id = folder(&name, &features, &[])?;
        made.push((name, id));
    }
    // Several pinholes in one run sit in one folder, so the timeline stays one row until it is opened.
    let run = if made.len() > 1 {
        let children: Vec<u64> = made.iter().map(|(_, id)| *id).collect();
        Some(folder("Pinholes", &[], &children)?)
    } else {
        None
    };
    let mut reply = json!({
        "bore_diameter": profile.bore_diameter,
        "end_diameter": profile.end_diameter,
        "end_depth": profile.end_depth,
        "depth": profile.depth,
        "folders": folder_tree(&made, run.is_some())
    });
    if use_parameters {
        reply["parameters"] = json!({
            "end_diameter": END_DIAMETER,
            "end_depth": END_DEPTH,
            "bore_diameter": BORE_DIAMETER,
            "depth": DEPTH_NAME
        });
    }
    remember(&profile, sketch_all_points(params)?)?;
    match placement {
        Placement::Face { body, .. } => {
            reply["body"] = json!(body);
        }
        Placement::Sketch { sketch, points } => {
            reply["sketch"] = json!(sketch);
            reply["points"] = json!(points);
        }
        Placement::AllInSketch { sketch } => {
            reply["sketch"] = json!(sketch);
            reply["points"] = json!(sites.iter().map(|site| site.point.clone()).collect::<Vec<_>>());
        }
    }
    Ok(reply.to_string())
}

fn sites(placement: &Placement<'_>) -> Result<Vec<Site>, PluginError> {
    match placement {
        Placement::Face { body, position } => {
            let normal = face_normal(body, *position)?;
            let direction = unit(scale(normal, -1.0)).ok_or_else(|| invalid("face", "the face has no normal"))?;
            Ok(vec![Site {
                body: (*body).to_string(),
                origin: *position,
                direction,
                label: String::new(),
                point: String::new(),
            }])
        }
        Placement::Sketch { sketch, points } => {
            let inspected = run_json("sketch.inspect", &json!({ "sketch": sketch }))?;
            let direction = sketch_direction(&inspected, "points")?;
            let listed = inspected.get("points").and_then(Value::as_array).ok_or_else(|| invalid("points", "the sketch has no points"))?;
            let mut sites = Vec::with_capacity(points.len());
            for (index, id) in points.iter().enumerate() {
                let world = listed
                    .iter()
                    .find(|point| point.get("id").and_then(Value::as_str) == Some(id))
                    .and_then(|point| vec3(point.get("world")))
                    .ok_or_else(|| invalid("points", format!("no sketch point `{id}`")))?;
                let body = body_entered_at(world, direction)?.ok_or_else(|| invalid("points", "the sketch point is not on the face the pinhole enters"))?;
                let label = if index == 0 { String::new() } else { format!(" {}", index + 1) };
                sites.push(Site { body, origin: world, direction, label, point: id.clone() });
            }
            Ok(sites)
        }
        Placement::AllInSketch { sketch } => sites_in_sketch(*sketch),
    }
}

/// One pinhole at every site the Hole tool drills when the sketch is given and no points are
/// named. A site that does not lie on the face the pinhole enters is left out.
fn sites_in_sketch(sketch: u64) -> Result<Vec<Site>, PluginError> {
    let ids = hole_sketch_points(sketch)?;
    let inspected = run_json("sketch.inspect", &json!({ "sketch": sketch }))?;
    let direction = sketch_direction(&inspected, "sketch")?;
    let listed = inspected.get("points").and_then(Value::as_array).ok_or_else(|| invalid("sketch", "the sketch has no points"))?;
    let mut sites = Vec::new();
    for id in ids {
        let world = listed
            .iter()
            .find(|point| point.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .and_then(|point| vec3(point.get("world")))
            .ok_or_else(|| invalid("sketch", format!("sketch point `{id}` has no position")))?;
        let Some(body) = body_entered_at(world, direction)? else { continue };
        let label = if sites.is_empty() { String::new() } else { format!(" {}", sites.len() + 1) };
        sites.push(Site { body, origin: world, direction, label, point: id });
    }
    if sites.is_empty() {
        return Err(invalid("sketch", "no placed point lies on the face the pinhole enters"));
    }
    Ok(sites)
}

/// Point ids from All Sketch Points: `solid.hole` with the sketch and no `points`.
/// The hole is removed before the pinholes are cut. The plugin run is one transaction.
fn hole_sketch_points(sketch: u64) -> Result<Vec<String>, PluginError> {
    let made = run_json("solid.hole", &json!({ "sketch": sketch, "diameter": 1, "depth": 1, "name": "Pinhole sites" }))?;
    let feature = made.get("feature").and_then(Value::as_u64).ok_or_else(|| invalid("sketch", "the hole sites have no feature"))?;
    let inspected = run_json("timeline.inspect", &json!({ "feature": feature }));
    let deleted = run_json("timeline.delete", &json!({ "feature": feature }));
    let inspected = inspected?;
    deleted?;
    let ids = inspected
        .pointer("/definition/points/ids")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("sketch", "the sketch's hole sites have no point list"))?;
    let ids: Vec<String> = ids.iter().filter_map(|id| id.as_str().filter(|id| !id.is_empty()).map(str::to_string)).collect();
    if ids.is_empty() {
        return Err(invalid("sketch", "the sketch has no points or circle centres to drill at"));
    }
    Ok(ids)
}

/// Drill direction for a sketch: opposite its plane normal, the side the Hole tool uses.
fn sketch_direction(sketch: &Value, field: &str) -> Result<[f64; 3], PluginError> {
    let plane = sketch.get("world_plane").ok_or_else(|| invalid(field, "the sketch has no plane"))?;
    let x = vec3(plane.get("x_dir")).ok_or_else(|| invalid(field, "the sketch plane has no x axis"))?;
    let y = vec3(plane.get("y_dir")).ok_or_else(|| invalid(field, "the sketch plane has no y axis"))?;
    unit(scale(cross(x, y), -1.0)).ok_or_else(|| invalid(field, "the sketch plane has no normal"))
}

fn lengths(profile: &Profile, document: bool) -> Lengths {
    if document {
        Lengths {
            end_diameter: END_DIAMETER.to_string(),
            end_depth: END_DEPTH.to_string(),
            bore_diameter: BORE_DIAMETER.to_string(),
            depth: DEPTH_NAME.to_string(),
        }
    } else {
        Lengths {
            end_diameter: format!("{} mm", num(profile.end_diameter)),
            end_depth: format!("{} mm", num(profile.end_depth)),
            bore_diameter: format!("{} mm", num(profile.bore_diameter)),
            depth: format!("{} mm", num(profile.depth)),
        }
    }
}

fn cut_site(site: &Site, profile: &Profile, lengths: &Lengths) -> Result<Vec<u64>, PluginError> {
    let d = site.direction;
    let opens = end_opens(&site.body, add(site.origin, scale(d, profile.depth)), d)?;
    let run_on = format!("{} mm", num(RUN_ON));
    let overlap = format!("{} mm", num(OVERLAP));
    let entry = cylinder(
        &format!("Pinhole entry{}", site.label),
        &lengths.end_diameter,
        base_along(site.origin, d, &format!("-{run_on}")),
        d,
        &format!("{run_on} + {}", lengths.end_depth),
        &site.body,
    )?;
    let bore = cylinder(
        &format!("Pinhole bore{}", site.label),
        &lengths.bore_diameter,
        base_along(site.origin, d, &format!("{} - {overlap}", lengths.end_depth)),
        d,
        &format!("{} - {} - {} + {} mm", lengths.depth, lengths.end_depth, lengths.end_depth, num(OVERLAP + OVERLAP)),
        &site.body,
    )?;
    let inner_height = if opens { format!("{} + {run_on}", lengths.end_depth) } else { lengths.end_depth.clone() };
    let inner = cylinder(
        &format!("Pinhole inner{}", site.label),
        &lengths.end_diameter,
        base_along(site.origin, d, &format!("{} - {}", lengths.depth, lengths.end_depth)),
        d,
        &inner_height,
        &site.body,
    )?;
    Ok(vec![entry, bore, inner])
}

/// A point shifted `along` (a length expression) in `direction` from `origin`.
fn base_along(origin: [f64; 3], direction: [f64; 3], along: &str) -> Value {
    let coords: Vec<String> = origin
        .iter()
        .zip(direction)
        .map(|(origin, direction)| {
            if direction.abs() < 1.0e-9 {
                format!("{} mm", num(*origin))
            } else {
                format!("{} mm + ({}) * ({along})", num(*origin), num(direction))
            }
        })
        .collect();
    Value::Array(coords.into_iter().map(Value::String).collect())
}

/// The inner end lies on a face, or past it, so the inner seat has to open that face.
fn end_opens(body: &str, end: [f64; 3], direction: [f64; 3]) -> Result<bool, PluginError> {
    if classify(body, end)? != "inside" {
        return Ok(true);
    }
    // A point recorded just inside the face is still the exit.
    Ok(classify(body, add(end, scale(direction, 1.0e-4)))? != "inside")
}

fn cylinder(name: &str, diameter: &str, base: Value, axis: [f64; 3], height: &str, body: &str) -> Result<u64, PluginError> {
    let reply = run_json(
        "solid.cylinder",
        &json!({
            "name": name,
            "diameter": diameter,
            "height": height,
            "base": base,
            "axis": axis,
            "operation": "cut",
            "targets": [body]
        }),
    )?;
    reply.get("feature").and_then(Value::as_u64).ok_or_else(|| invalid("pinhole", "the cut has no feature"))
}

/// A timeline folder named `name`. `features` are the cuts it holds. `groups` are folders it holds.
fn folder(name: &str, features: &[u64], groups: &[u64]) -> Result<u64, PluginError> {
    let mut args = json!({ "name": name });
    if !features.is_empty() {
        args["features"] = json!(features);
    }
    if !groups.is_empty() {
        args["groups"] = json!(groups);
    }
    let reply = run_json("timeline.group", &args)?;
    reply.get("group").and_then(Value::as_u64).ok_or_else(|| invalid("pinhole", "the folder has no id"))
}

/// The run folder first, when this run cut more than one pinhole, then one folder per pinhole.
fn folder_tree(made: &[(String, u64)], run: bool) -> Value {
    let mut folders = Vec::with_capacity(made.len() + usize::from(run));
    if run {
        folders.push(json!({ "name": "Pinholes", "parent": null }));
    }
    for (name, _) in made {
        let parent = if run { json!("Pinholes") } else { Value::Null };
        folders.push(json!({ "name": name, "parent": parent }));
    }
    Value::Array(folders)
}

fn face_normal(body: &str, point: [f64; 3]) -> Result<[f64; 3], PluginError> {
    let (_, normal) = face_on(body, point)?;
    Ok(normal)
}

/// The face under `point`, and its outward normal.
fn face_on(body: &str, point: [f64; 3]) -> Result<(String, [f64; 3]), PluginError> {
    let row = classify_row(body, point)?;
    if row.get("class").and_then(Value::as_str) != Some("on") {
        return Err(invalid("face", "the picked point is not on the body"));
    }
    let face = row
        .get("face")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| invalid("face", "the face has no name"))?
        .to_string();
    let normal = vec3(row.get("normal")).ok_or_else(|| invalid("face", "the face has no normal"))?;
    Ok((face, normal))
}

/// The body whose face the pinhole enters at `point`. `None` when the point is not on that face.
fn body_entered_at(point: [f64; 3], direction: [f64; 3]) -> Result<Option<String>, PluginError> {
    let names = body_names()?;
    let mut best: Option<(String, f64)> = None;
    for name in names {
        let row = classify_row(&name, point)?;
        if row.get("class").and_then(Value::as_str) != Some("on") {
            continue;
        }
        let Some(normal) = vec3(row.get("normal")) else { continue };
        let score = dot(normal, direction);
        if best.as_ref().is_none_or(|(_, previous)| score < *previous) {
            best = Some((name, score));
        }
    }
    match best {
        Some((body, score)) if score < -0.5 => Ok(Some(body)),
        _ => Ok(None),
    }
}

fn classify(body: &str, point: [f64; 3]) -> Result<String, PluginError> {
    let row = classify_row(body, point)?;
    row.get("class")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| invalid("face", "the point could not be classified"))
}

fn classify_row(body: &str, point: [f64; 3]) -> Result<Value, PluginError> {
    classify_rows(body, &[point])?
        .into_iter()
        .next()
        .ok_or_else(|| invalid("face", "the point could not be classified"))
}

/// `inspect.classify_points` takes at most 256 points in one call.
fn classify_rows(body: &str, points: &[[f64; 3]]) -> Result<Vec<Value>, PluginError> {
    let mut rows = Vec::with_capacity(points.len());
    for chunk in points.chunks(256) {
        if chunk.is_empty() {
            continue;
        }
        let reply = run_json("inspect.classify_points", &json!({ "body": body, "points": chunk }))?;
        let got = reply
            .get("results")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("face", "the point could not be classified"))?;
        if got.len() != chunk.len() {
            return Err(invalid("face", "the point could not be classified"));
        }
        rows.extend(got.iter().cloned());
    }
    Ok(rows)
}

fn body_names() -> Result<Vec<String>, PluginError> {
    let reply = run_json("document.inspect", &json!({ "timeline": false, "bodies": "names" }))?;
    let names = reply
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("points", "the design has no bodies"))?;
    let names: Vec<String> = names.iter().filter_map(|name| name.as_str().map(str::to_string)).collect();
    if names.is_empty() {
        return Err(invalid("points", "the design has no bodies"));
    }
    Ok(names)
}

fn run_json(command: &str, args: &Value) -> Result<Value, PluginError> {
    let reply = commands::run(command, &args.to_string())?;
    serde_json::from_str(&reply).map_err(|e| invalid(command, e))
}

fn placement(params: &Value) -> Result<Placement<'_>, PluginError> {
    let all_points = flag(params, "all_points")?;
    match params.get("place") {
        None | Some(Value::Null) if all_points => all_in_sketch(params),
        None | Some(Value::Null) => sketch_points(params),
        Some(Value::String(place)) if place == "face" => face_point(params),
        Some(Value::String(place)) if place == "sketch" && all_points => all_in_sketch(params),
        Some(Value::String(place)) if place == "sketch" => sketch_points(params),
        Some(_) => Err(invalid("place", "must be face or sketch")),
    }
}

fn select_items(params: &Value) -> Result<&Vec<Value>, PluginError> {
    params.get("select").and_then(Value::as_array).ok_or_else(|| invalid("select", "pick a face or sketch points"))
}

fn face_point(params: &Value) -> Result<Placement<'_>, PluginError> {
    let faces: Vec<&Value> = select_items(params)?.iter().filter(|item| item.get("type").and_then(Value::as_str) == Some("face")).collect();
    let [face] = faces.as_slice() else {
        return Err(invalid(
            "select",
            if faces.is_empty() { "pick the face the pinhole starts on" } else { "pick one face" },
        ));
    };
    let body = face
        .get("body")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| invalid("select", "the picked face has no body"))?;
    let point = face
        .get("point")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("select", "the picked face has no point"))?;
    if point.len() != 3 {
        return Err(invalid("select", "the picked point must be [x, y, z]"));
    }
    let mut position = [0.0; 3];
    for (slot, coord) in position.iter_mut().zip(point) {
        *slot = coord.as_f64().filter(|n| n.is_finite()).ok_or_else(|| invalid("select", "the picked point must be finite millimetres"))?;
    }
    Ok(Placement::Face { body, position })
}

fn all_in_sketch(params: &Value) -> Result<Placement<'_>, PluginError> {
    let mut sketch = None;
    for item in select_items(params)? {
        let Some(id) = sketch_named_by(item)? else { continue };
        match sketch {
            None => sketch = Some(id),
            Some(first) if first != id => return Err(invalid("select", "pick points from one sketch")),
            Some(_) => {}
        }
    }
    let sketch = sketch.ok_or_else(|| invalid("select", "pick a point or a curve of the sketch"))?;
    Ok(Placement::AllInSketch { sketch })
}

/// The sketch a pick names. A face names none. `None` means this pick is not sketch geometry.
fn sketch_named_by(item: &Value) -> Result<Option<u64>, PluginError> {
    match item.get("type").and_then(Value::as_str) {
        Some("face") => Ok(None),
        Some("feature") => item
            .get("id")
            .and_then(Value::as_u64)
            .map(Some)
            .ok_or_else(|| invalid("select", "the pick names no sketch")),
        Some("external_sketch_point") | Some("external_sketch_curve") => item
            .get("sketch")
            .and_then(Value::as_u64)
            .map(Some)
            .ok_or_else(|| invalid("select", "the pick names no sketch")),
        _ => Err(invalid("select", "pick a face, or a point or a curve of the sketch")),
    }
}

fn sketch_points(params: &Value) -> Result<Placement<'_>, PluginError> {
    let mut sketch = None;
    let mut points = Vec::new();
    for item in select_items(params)? {
        if item.get("type").and_then(Value::as_str) != Some("external_sketch_point") {
            continue;
        }
        let id = item
            .get("sketch")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("select", "the sketch point names no sketch"))?;
        match sketch {
            None => sketch = Some(id),
            Some(first) if first != id => return Err(invalid("select", "pick points from one sketch")),
            Some(_) => {}
        }
        let name = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| invalid("select", "the sketch point has no id"))?;
        if points.iter().any(|kept: &String| kept == name) {
            return Err(invalid("select", "pick each sketch point once"));
        }
        points.push(name.to_string());
    }
    let sketch = sketch.ok_or_else(|| invalid("select", "pick at least one sketch point"))?;
    Ok(Placement::Sketch { sketch, points })
}

/// `Some` when this run places on a sketch, so the All Sketch Points box can be kept.
fn sketch_all_points(params: &Value) -> Result<Option<bool>, PluginError> {
    match params.get("place") {
        Some(Value::String(place)) if place == "face" => Ok(None),
        _ => Ok(Some(flag(params, "all_points")?)),
    }
}

fn length(params: &Value, field: &str, default: f64) -> Result<f64, PluginError> {
    match params.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => n.as_f64().filter(|n| n.is_finite()).ok_or_else(|| invalid(field, "must be a finite number of millimetres")),
        Some(_) => Err(invalid(field, "must be a number of millimetres")),
    }
}

fn vec3(value: Option<&Value>) -> Option<[f64; 3]> {
    let coords = value?.as_array()?;
    if coords.len() != 3 {
        return None;
    }
    let mut point = [0.0; 3];
    for (slot, coord) in point.iter_mut().zip(coords) {
        *slot = coord.as_f64().filter(|n| n.is_finite())?;
    }
    Some(point)
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], factor: f64) -> [f64; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if length.is_finite() && length > 1.0e-12 { Some(scale(a, 1.0 / length)) } else { None }
}

fn num(n: f64) -> String {
    serde_json::Number::from_f64(n).map(|n| n.to_string()).unwrap_or_else(|| "0".into())
}

struct Job {
    profile: Profile,
    use_document_parameters: bool,
    /// All four names already exist, so the cut uses their values and leaves their formulas.
    parameters_present: bool,
}

fn job(params: &Value) -> Result<Job, PluginError> {
    let use_document_parameters = match params.get("use_document_parameters") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(on)) => *on,
        Some(_) => return Err(invalid("use_document_parameters", "must be on or off")),
    };
    // The typed sizes are ignored once every name exists: a number left on a greyed row is not the cut.
    if use_document_parameters && names_present(&parameter_rows()?) {
        return Ok(Job { profile: evaluated_profile()?, use_document_parameters, parameters_present: true });
    }
    Ok(Job { profile: profile(params)?, use_document_parameters, parameters_present: false })
}

fn flag(params: &Value, field: &str) -> Result<bool, PluginError> {
    match params.get(field) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(invalid(field, "must be on or off")),
    }
}

fn profile(params: &Value) -> Result<Profile, PluginError> {
    let profile = Profile {
        end_diameter: length(params, "end_diameter", 6.2)?,
        end_depth: length(params, "end_depth", 0.82)?,
        bore_diameter: length(params, "bore_diameter", 4.8)?,
        depth: length(params, "depth", 8.0)?,
    };
    check_profile(&profile)?;
    Ok(profile)
}

fn profile_from_sizes(sizes: &Map<String, Value>) -> Result<Profile, PluginError> {
    let number = |field: &str| {
        sizes
            .get(field)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .ok_or_else(|| invalid("last", "the stored sizes are damaged"))
    };
    let profile = Profile {
        end_diameter: number("end_diameter")?,
        end_depth: number("end_depth")?,
        bore_diameter: number("bore_diameter")?,
        depth: number("depth")?,
    };
    check_profile(&profile)?;
    Ok(profile)
}

fn check_profile(profile: &Profile) -> Result<(), PluginError> {
    if !(profile.bore_diameter > 0.0) {
        return Err(invalid("bore_diameter", "the bore diameter must be greater than 0"));
    }
    if !(profile.end_diameter > profile.bore_diameter) {
        return Err(invalid("end_diameter", "the end diameter must be wider than the bore"));
    }
    if !(profile.end_depth > 0.0) {
        return Err(invalid("end_depth", "each end seat must be deeper than 0"));
    }
    if !(profile.end_depth + profile.end_depth + 0.001 < profile.depth) {
        return Err(invalid("depth", "the two end seats must be shorter than the hole"));
    }
    Ok(())
}

fn sizes_json(profile: &Profile) -> Value {
    json!({
        "end_diameter": profile.end_diameter,
        "end_depth": profile.end_depth,
        "bore_diameter": profile.bore_diameter,
        "depth": profile.depth
    })
}

fn ensure_parameters(profile: &Profile) -> Result<(), PluginError> {
    let wanted = [
        (END_DIAMETER, profile.end_diameter, "Diameter of both pinhole seats."),
        (END_DEPTH, profile.end_depth, "Depth of each pinhole seat."),
        (BORE_DIAMETER, profile.bore_diameter, "Diameter of the pinhole bore."),
        (DEPTH_NAME, profile.depth, "Length of the pinhole from the entry face."),
    ];
    let listed = run_json("parameters.list", &json!({}))?;
    let rows = listed.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut changes = Map::new();
    for (name, mm, comment) in wanted {
        let expression = format!("{} mm", num(mm));
        match rows.iter().find(|row| row.get("name").and_then(Value::as_str) == Some(name)) {
            None => {
                run_json(
                    "parameters.add",
                    &json!({
                        "name": name,
                        "expression": expression,
                        "unit": "mm",
                        "favorite": true,
                        "comment": comment
                    }),
                )?;
            }
            Some(row) => {
                let current = row.get("value").and_then(Value::as_f64).filter(|n| n.is_finite());
                if current.is_none() {
                    return Err(invalid(name, format!("`{name}` exists and is not a length")));
                }
                if current.is_some_and(|value| (value - mm).abs() > 1.0e-6) {
                    changes.insert(name.to_string(), Value::String(expression));
                }
            }
        }
    }
    if !changes.is_empty() {
        run_json("parameters.change", &json!({ "changes": changes }))?;
    }
    Ok(())
}

fn evaluated_profile() -> Result<Profile, PluginError> {
    let profile = Profile {
        end_diameter: evaluate_length(END_DIAMETER)?,
        end_depth: evaluate_length(END_DEPTH)?,
        bore_diameter: evaluate_length(BORE_DIAMETER)?,
        depth: evaluate_length(DEPTH_NAME)?,
    };
    check_profile(&profile)?;
    Ok(profile)
}

fn evaluate_length(name: &str) -> Result<f64, PluginError> {
    let reply = run_json("expr.evaluate", &json!({ "expression": name, "kind": "length" }))?;
    if reply.get("kind").and_then(Value::as_str) != Some("length") {
        return Err(invalid(name, format!("`{name}` exists and is not a length")));
    }
    reply
        .get("value")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .ok_or_else(|| invalid(name, format!("`{name}` exists and is not a length")))
}

fn remember(profile: &Profile, all_points: Option<bool>) -> Result<(), PluginError> {
    user_storage::set(LAST_KEY, &sizes_json(profile).to_string())?;
    if let Some(on) = all_points {
        user_storage::set(ALL_POINTS_KEY, &json!(on).to_string())?;
    }
    // The dialog hook cannot write. A successful cut drops an old preset library.
    let _ = user_storage::remove("templates")?;
    Ok(())
}

fn parameter_rows() -> Result<Vec<Value>, PluginError> {
    let listed = run_json("parameters.list", &json!({}))?;
    Ok(listed.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default())
}

fn parameter_row<'a>(rows: &'a [Value], name: &str) -> Option<&'a Value> {
    rows.iter().find(|row| row.get("name").and_then(Value::as_str) == Some(name))
}

/// Present means every name exists. One or three is not present.
fn names_present(rows: &[Value]) -> bool {
    SIZE_NAMES.iter().all(|name| parameter_row(rows, name).is_some())
}

fn prefill(values: &Value) -> Value {
    let mut patch = json!({});
    let document = values.get("use_document_parameters").and_then(Value::as_bool).unwrap_or(true);
    if document {
        if let Some(lengths) = document_sizes() {
            lock_sizes(&mut patch, lengths);
            patch["use_document_parameters"] = json!({ "hint": "The four sizes are this design's parameters." });
        } else {
            fill_last(&mut patch);
        }
    } else {
        // Off does not read the document parameters. The sizes are the last cut, or the schema defaults.
        fill_last(&mut patch);
    }
    if let Some(on) = stored_all_points() {
        patch["all_points"] = json!({ "default": on });
    }
    patch
}

fn fill_last(patch: &mut Value) {
    if let Some(profile) = last_sizes() {
        write_sizes(patch, &profile);
    } else {
        // No stored profile: leave the schema defaults, and clear a lock from an earlier reply.
        for field in SIZE_FIELDS {
            patch[field] = json!({ "enabled": true });
        }
    }
}

fn stored_all_points() -> Option<bool> {
    let text = user_storage::get(ALL_POINTS_KEY).ok()??;
    serde_json::from_str(&text).ok()
}

/// Last-use suggestion. `default` keeps a size the user has typed, and a value a script supplied.
fn write_sizes(patch: &mut Value, profile: &Profile) {
    for (field, number) in [
        ("end_diameter", profile.end_diameter),
        ("end_depth", profile.end_depth),
        ("bore_diameter", profile.bore_diameter),
        ("depth", profile.depth),
    ] {
        patch[field] = json!({ "default": number, "enabled": true });
    }
}

fn lock_sizes(patch: &mut Value, lengths: [Option<f64>; 4]) {
    for (field, length) in SIZE_FIELDS.iter().zip(lengths) {
        let mut row = Map::new();
        row.insert("enabled".into(), Value::Bool(false));
        // exclusiveMinimum is 0. A non-positive length still locks the row, but sending it
        // would drop the whole hook reply, so that number is left unset.
        if let Some(n) = length.filter(|n| *n > 0.0) {
            row.insert("value".into(), json!(n));
        }
        patch[*field] = Value::Object(row);
    }
}

/// All four names, or nothing. Each length is the evaluated millimetres when that name is a
/// finite length, including a length the seat check will refuse. `None` in a slot is a name
/// that exists and is not a length: the row locks without a number.
fn document_sizes() -> Option<[Option<f64>; 4]> {
    let rows = parameter_rows().ok()?;
    if !names_present(&rows) {
        return None;
    }
    Some(SIZE_NAMES.map(|name| parameter_row(&rows, name).and_then(finite_length)))
}

fn finite_length(row: &Value) -> Option<f64> {
    let unit = row.get("unit").and_then(Value::as_str).unwrap_or("");
    if !is_length_unit(unit) {
        return None;
    }
    // `parameters.list` reports `value` in millimetres for a length.
    row.get("value").and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn is_length_unit(unit: &str) -> bool {
    // An omitted unit evaluates as a length. Anything else here is a length unit, so an angle
    // or a text parameter is not shown as millimetres.
    matches!(unit, "" | "mm" | "cm" | "m" | "um" | "µm" | "μm" | "in" | "inch" | "ft" | "yd" | "km" | "mil" | "nm")
}

fn last_sizes() -> Option<Profile> {
    let text = user_storage::get(LAST_KEY).ok()??;
    let value: Value = serde_json::from_str(&text).ok()?;
    let sizes = value.as_object()?;
    profile_from_sizes(sizes).ok()
}

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.to_string() })
}

export!(Plugin);
