//! Host-function fixtures (01 §3.6 item 2, DEC-10; phase 07 task 11).
//!
//! Every function render-core exports has fixtures in
//! `tests/host/<interface>/<function>/<case>.in.json`, with the expected
//! results next to them in `<case>.out.json`. A case loads a snapshot
//! (`tests/host/_snapshots/<name>.json`, or none) into a fresh render-core
//! instance and makes a sequence of calls through wasmtime's dynamic API;
//! the out file holds one result per call. `UPDATE_GOLDEN=1` rewrites the
//! out files (CLAUDE.md).
//!
//! The meta-test enumerates render-core's exported functions from the
//! component itself and fails for any function without a fixture, unless
//! [`PENDING_FUNCTIONS`] names it with the phase that owns it. A pending
//! function that gains a fixture must leave the list, so it only shrinks;
//! it must be empty by phase 13.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use module_host::HostEngine;
use serde_json::{Map, Value, json};
use wasmtime::Store;
use wasmtime::component::types::ComponentItem;
use wasmtime::component::{Component, Instance, Linker, Type, Val};

/// Functions without fixtures yet, with the phase that adds them. They
/// return fixed values or `E-UNIMPLEMENTED` today.
const PENDING_FUNCTIONS: [(&str, &str); 11] = [
    ("content/markdown", "08"),
    ("content/annotated", "08"),
    ("content/plain-text", "08"),
    ("content/bibliography", "10"),
    ("editor/parse-entry", "08"),
    ("editor/serialize-entry", "08"),
    ("editor/render-preview", "08"),
    ("transclusion/embed", "11"),
    ("build/assemble-page", "12"),
    ("build/site-outputs", "12"),
    ("assets/resolve", "13"),
];

const PACKAGE: &str = "site:module/";
const VERSION: &str = "@0.1.0";

fn fixtures_dir() -> PathBuf {
    common::root().join("tests/host")
}

/// `<interface>/<function>` for every function render-core exports.
fn exported_functions(engine: &HostEngine, component: &Component) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (name, item) in component.component_type().exports(engine.engine()) {
        let ComponentItem::ComponentInstance(inst) = item.ty else {
            continue;
        };
        let iface = name
            .strip_prefix(PACKAGE)
            .and_then(|r| r.strip_suffix(VERSION))
            .unwrap_or_else(|| panic!("unexpected export {name}"));
        for (f, fi) in inst.exports(engine.engine()) {
            if matches!(fi.ty, ComponentItem::ComponentFunc(_)) {
                out.insert(format!("{iface}/{f}"));
            }
        }
    }
    out
}

/// The cases under `tests/host/<interface>/<function>/`.
fn cases(function: &str) -> Vec<PathBuf> {
    let dir = fixtures_dir().join(function);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".in.json"))
        .collect();
    v.sort();
    v
}

/// DEC-10: every exported function has a fixture or a pending entry with
/// its phase; pending entries are real functions without fixtures.
#[test]
fn dec10_every_function_has_a_fixture() {
    let h = HostEngine::new().unwrap();
    let component = common::render_core_component(&h);
    let functions = exported_functions(&h, &component);
    assert!(functions.contains("site/get"), "{functions:?}");
    let pending: BTreeSet<&str> = PENDING_FUNCTIONS.iter().map(|(f, _)| *f).collect();
    let mut problems = Vec::new();
    for f in &functions {
        let has = !cases(f).is_empty();
        match (has, pending.contains(f.as_str())) {
            (false, false) => problems.push(format!(
                "{f}: no fixture in tests/host/{f}/ (add one, or list it in PENDING_FUNCTIONS \
                 with its phase)"
            )),
            (true, true) => problems.push(format!(
                "{f}: has fixtures now; remove it from PENDING_FUNCTIONS"
            )),
            _ => {}
        }
    }
    for p in &pending {
        if !functions.contains(*p) {
            problems.push(format!("{p}: in PENDING_FUNCTIONS but not exported"));
        }
    }
    // Fixture folders must name real functions, so a renamed function can't
    // leave stale fixtures behind.
    for iface in std::fs::read_dir(fixtures_dir()).unwrap() {
        let iface = iface.unwrap();
        let iname = iface.file_name().to_string_lossy().into_owned();
        if iname.starts_with('_') || !iface.path().is_dir() {
            continue;
        }
        for f in std::fs::read_dir(iface.path()).unwrap() {
            let fname = f.unwrap().file_name().to_string_lossy().into_owned();
            let key = format!("{iname}/{fname}");
            if !functions.contains(&key) {
                problems.push(format!("tests/host/{key}: not an exported function"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// DEC-10: each fixture's results match, in a fresh render-core.
#[test]
fn dec10_host_fixtures() {
    let h = HostEngine::new().unwrap();
    let component = common::render_core_component(&h);
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut failures = Vec::new();
    let mut ran = 0;
    for f in exported_functions(&h, &component) {
        for case in cases(&f) {
            ran += 1;
            let input: Value = read_json(&case);
            let got = run_case(&h, &component, &input, &case);
            let out_path = PathBuf::from(case.to_string_lossy().replace(".in.json", ".out.json"));
            let text = format!("{}\n", serde_json::to_string_pretty(&got).unwrap());
            if update {
                std::fs::write(&out_path, &text).unwrap();
                continue;
            }
            match std::fs::read_to_string(&out_path) {
                Ok(want) if want == text => {}
                Ok(_) => failures.push(format!("{}: results differ:\n{text}", rel(&out_path))),
                Err(e) => failures.push(format!(
                    "{}: {e}; write it with UPDATE_GOLDEN=1 and review it",
                    rel(&out_path)
                )),
            }
        }
    }
    assert!(ran > 0, "no fixtures ran");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn rel(p: &Path) -> String {
    p.strip_prefix(common::root())
        .unwrap_or(p)
        .display()
        .to_string()
}

fn read_json(p: &Path) -> Value {
    let s = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Runs one case: `{"snapshot": name | null, "calls": [{"call":
/// "<interface>.<function>", "args": [...]}, ...]}`.
fn run_case(h: &HostEngine, component: &Component, input: &Value, case: &Path) -> Value {
    let mut store = Store::new(h.engine(), ());
    store.set_epoch_deadline(module_host::limits::MAX_DEADLINE_MS);
    let instance = Linker::<()>::new(h.engine())
        .instantiate(&mut store, component)
        .unwrap();
    if let Some(name) = input["snapshot"].as_str() {
        let snap = read_json(&fixtures_dir().join(format!("_snapshots/{name}.json")));
        let bytes = Val::List(
            serde_json::to_vec(&snap)
                .unwrap()
                .into_iter()
                .map(Val::U8)
                .collect(),
        );
        let r = call(&mut store, &instance, "snapshot", "load", vec![bytes]);
        assert!(
            matches!(r, Val::Result(Ok(_))),
            "{}: snapshot {name} refused: {r:?}",
            case.display()
        );
    }
    let calls = input["calls"]
        .as_array()
        .unwrap_or_else(|| panic!("{}: no \"calls\"", case.display()));
    let mut results = Vec::new();
    for c in calls {
        let name = c["call"].as_str().unwrap();
        let (iface, func) = name.split_once('.').unwrap_or_else(|| {
            panic!("{}: call {name:?} isn't interface.function", case.display())
        });
        let ty = func_type(&mut store, &instance, iface, func);
        let args = c["args"].as_array().cloned().unwrap_or_default();
        assert_eq!(
            args.len(),
            ty.len(),
            "{}: {name} takes {} args",
            case.display(),
            ty.len()
        );
        let params = args
            .iter()
            .zip(&ty)
            .map(|(a, t)| {
                to_val(a, t).unwrap_or_else(|e| panic!("{}: {name}: {e}", case.display()))
            })
            .collect();
        let r = call(&mut store, &instance, iface, func, params);
        results.push(json!({"call": name, "result": from_val(&r)}));
    }
    Value::Array(results)
}

fn func_index(
    store: &mut Store<()>,
    instance: &Instance,
    iface: &str,
    func: &str,
) -> wasmtime::component::Func {
    let i = instance
        .get_export_index(&mut *store, None, &format!("{PACKAGE}{iface}{VERSION}"))
        .unwrap_or_else(|| panic!("no interface {iface}"));
    let f = instance
        .get_export_index(&mut *store, Some(&i), func)
        .unwrap_or_else(|| panic!("no function {iface}.{func}"));
    instance.get_func(&mut *store, f).unwrap()
}

fn func_type(store: &mut Store<()>, instance: &Instance, iface: &str, func: &str) -> Vec<Type> {
    let f = func_index(store, instance, iface, func);
    f.ty(&*store).params().map(|(_, t)| t).collect()
}

fn call(
    store: &mut Store<()>,
    instance: &Instance,
    iface: &str,
    func: &str,
    params: Vec<Val>,
) -> Val {
    let f = func_index(store, instance, iface, func);
    let n = f.ty(&*store).results().len();
    let mut results = vec![Val::Bool(false); n];
    f.call(&mut *store, &params, &mut results)
        .unwrap_or_else(|e| panic!("{iface}.{func} trapped: {e:?}"));
    results.pop().unwrap_or(Val::Tuple(Vec::new()))
}

/// JSON to a WIT value of type `t`. Records are objects keyed by field
/// name; options are `null` or the value; results are `{"ok": v}` or
/// `{"err": e}`; enums are strings; `list<u8>` is `{"json": v}` (the
/// value serialized), `{"utf8": "..."}` or an array of bytes.
fn to_val(v: &Value, t: &Type) -> Result<Val, String> {
    let bad = || format!("{v} doesn't fit {t:?}");
    Ok(match t {
        Type::Bool => Val::Bool(v.as_bool().ok_or_else(bad)?),
        Type::U8 => Val::U8(
            v.as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(bad)?,
        ),
        Type::U32 => Val::U32(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(bad)?,
        ),
        Type::U64 => Val::U64(v.as_u64().ok_or_else(bad)?),
        Type::Float64 => Val::Float64(v.as_f64().ok_or_else(bad)?),
        Type::String => Val::String(v.as_str().ok_or_else(bad)?.to_owned()),
        Type::List(l) if l.ty() == Type::U8 => {
            let bytes = if let Some(j) = v.get("json") {
                serde_json::to_vec(j).map_err(|e| e.to_string())?
            } else if let Some(s) = v.get("utf8").and_then(Value::as_str) {
                s.as_bytes().to_vec()
            } else {
                let arr = v.as_array().ok_or_else(bad)?;
                arr.iter()
                    .map(|b| {
                        b.as_u64()
                            .and_then(|n| u8::try_from(n).ok())
                            .ok_or_else(bad)
                    })
                    .collect::<Result<_, _>>()?
            };
            Val::List(bytes.into_iter().map(Val::U8).collect())
        }
        Type::List(l) => Val::List(
            v.as_array()
                .ok_or_else(bad)?
                .iter()
                .map(|x| to_val(x, &l.ty()))
                .collect::<Result<_, _>>()?,
        ),
        Type::Record(r) => {
            let obj = v.as_object().ok_or_else(bad)?;
            let mut fields = Vec::new();
            for f in r.fields() {
                let x = obj.get(f.name).unwrap_or(&Value::Null);
                fields.push((f.name.to_owned(), to_val(x, &f.ty)?));
            }
            if let Some(extra) = obj
                .keys()
                .find(|k| !r.fields().any(|f| f.name == k.as_str()))
            {
                return Err(format!("unknown field {extra:?} in {v}"));
            }
            Val::Record(fields)
        }
        Type::Tuple(tt) => {
            let arr = v.as_array().ok_or_else(bad)?;
            if arr.len() != tt.types().len() {
                return Err(bad());
            }
            Val::Tuple(
                arr.iter()
                    .zip(tt.types())
                    .map(|(x, t)| to_val(x, &t))
                    .collect::<Result<_, _>>()?,
            )
        }
        Type::Option(o) => Val::Option(match v {
            Value::Null => None,
            x => Some(Box::new(to_val(x, &o.ty())?)),
        }),
        Type::Result(r) => {
            let side = |x: Option<&Value>, t: Option<Type>| -> Result<Option<Box<Val>>, String> {
                match (x, t) {
                    (_, None) => Ok(None),
                    (Some(x), Some(t)) => Ok(Some(Box::new(to_val(x, &t)?))),
                    (None, Some(_)) => Err(bad()),
                }
            };
            if let Some(x) = v.get("ok") {
                Val::Result(Ok(side(Some(x), r.ok())?))
            } else if let Some(x) = v.get("err") {
                Val::Result(Err(side(Some(x), r.err())?))
            } else {
                return Err(bad());
            }
        }
        Type::Enum(e) => {
            let s = v.as_str().ok_or_else(bad)?;
            if !e.names().any(|n| n == s) {
                return Err(bad());
            }
            Val::Enum(s.to_owned())
        }
        _ => return Err(format!("type {t:?} isn't supported by the fixture runner")),
    })
}

/// A WIT value as JSON, the inverse of [`to_val`] (`list<u8>` as
/// `{"utf8": ...}` when it is UTF-8).
fn from_val(v: &Val) -> Value {
    match v {
        Val::Bool(b) => json!(b),
        Val::U8(n) => json!(n),
        Val::U32(n) => json!(n),
        Val::U64(n) => json!(n),
        Val::S32(n) => json!(n),
        Val::S64(n) => json!(n),
        Val::Float64(x) => json!(x),
        Val::String(s) => json!(s),
        Val::List(items) if !items.is_empty() && items.iter().all(|i| matches!(i, Val::U8(_))) => {
            let bytes: Vec<u8> = items
                .iter()
                .map(|i| if let Val::U8(b) = i { *b } else { 0 })
                .collect();
            match String::from_utf8(bytes) {
                Ok(s) => json!({"utf8": s}),
                Err(e) => json!(e.into_bytes()),
            }
        }
        Val::List(items) | Val::Tuple(items) => Value::Array(items.iter().map(from_val).collect()),
        Val::Record(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), from_val(v)))
                .collect::<Map<_, _>>(),
        ),
        Val::Option(o) => o.as_deref().map_or(Value::Null, from_val),
        Val::Result(Ok(x)) => json!({"ok": x.as_deref().map_or(Value::Null, from_val)}),
        Val::Result(Err(x)) => json!({"err": x.as_deref().map_or(Value::Null, from_val)}),
        Val::Enum(s) => json!(s),
        other => json!(format!("{other:?}")),
    }
}
