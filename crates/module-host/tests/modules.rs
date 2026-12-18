//! Test modules in the module host (phase 07 acceptance; 01 §4.2–§4.4;
//! 04 M8, M9; DEC-9, DEC-16, S04).
//!
//! Needs `target/test-modules/<id>/` from `cargo xtask test-modules
//! --build-only` and `target/render-core.wasm` from `cargo xtask
//! build-wasm`; a missing one fails with that instruction (decision G).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use model::effective::fold;
use model::{Diagnostic, Manifest, ModuleId, Origin};
use module_host::codes::{
    E_AUX_NAME, E_BUDGET, E_BUDGET_BUILD, E_BUDGET_DEADLINE, E_BUDGET_MEMORY, E_BUDGET_RETURN,
    E_HOST_BUSY, E_MODULE_DEPTH, E_MODULE_IMPORTS, E_MODULE_TRAP,
};
use module_host::linker::bindings::site::module::types::Instance;
use module_host::linker::{BuildBudget, LoadedModule, ModuleHost, ModuleSpec};
use module_host::pool::{CallPool, QUEUE_CAPACITY};
use module_host::{HostEngine, HostError};
use wasmtime::component::Component;

fn module_dir(id: &str) -> PathBuf {
    let dir = common::root().join("target/test-modules").join(id);
    assert!(
        dir.join("renderer.wasm").is_file(),
        "{}: missing. Build the test modules first with `cargo xtask test-modules \
         --build-only` (`cargo xtask test-modules` and `cargo xtask ci` do this).",
        dir.display()
    );
    dir
}

fn manifest(id: &str) -> Manifest {
    let text = std::fs::read_to_string(module_dir(id).join("module.toml")).unwrap();
    Manifest::parse(&text).unwrap_or_else(|d| panic!("{id}: {d:?}"))
}

fn component(h: &HostEngine, id: &str) -> Component {
    Component::new(
        h.engine(),
        std::fs::read(module_dir(id).join("renderer.wasm")).unwrap(),
    )
    .unwrap()
}

struct Fixture {
    h: HostEngine,
    host: ModuleHost,
}

impl Fixture {
    fn new() -> Self {
        Self::on(common::call_pool())
    }

    /// The fixture site on a host whose calls run on `pool`.
    fn on(pool: Arc<CallPool>) -> Self {
        let h = HostEngine::new().unwrap();
        let rc = common::render_core(&h);
        let host = ModuleHost::new(&h, rc, pool);
        host.render_core()
            .unwrap()
            .load_snapshot(&common::small_site())
            .unwrap()
            .unwrap();
        Self { h, host }
    }

    /// Loads `id` and its ancestors from their manifests, the deadline
    /// folded per 01 §2.4. `check` false skips the chain-length check.
    fn load(&self, id: &str, check: bool) -> Result<Arc<LoadedModule>, Box<Diagnostic>> {
        let mut chain = vec![manifest(id)];
        while let Some(p) = chain.last().unwrap().module.parent.clone() {
            chain.push(manifest(p.id.as_str()));
        }
        let refs: Vec<&Manifest> = chain.iter().collect();
        // A chain fold refuses (too deep) still reaches the host, whose
        // own check is what this file tests.
        let deadline_ms = fold(&refs).map_or(chain[0].limits.deadline_ms(), |e| e.deadline_ms);
        let parent = match &chain[0].module.parent {
            Some(p) => Some(self.load(p.id.as_str(), check)?),
            None => None,
        };
        let c = component(&self.h, id);
        let spec = ModuleSpec {
            id: chain[0].module.id.clone(),
            deadline_ms,
            capabilities: &chain[0].capabilities.imports,
            component: &c,
            parent,
        };
        if check {
            self.host.load(spec)
        } else {
            self.host.load_without_chain_check(spec)
        }
    }
}

fn inst(id: &str) -> Instance {
    Instance {
        id: id.to_owned(),
        path: format!("blog/{id}"),
        header: format!("{{\"id\":\"{id}\"}}"),
        sections: vec![
            ("title".to_owned(), "Hello".to_owned()),
            ("body".to_owned(), "Text.".to_owned()),
        ],
    }
}

fn codes(ds: &[Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

fn module(id: &str) -> Origin {
    Origin::Module(ModuleId::parse(id).unwrap())
}

/// 01 §4.2: t.echo renders through forwarded imports.
#[test]
fn m2_echo_renders() {
    let f = Fixture::new();
    let echo = f.load("t.echo", true).unwrap();
    let out = f
        .host
        .render(&echo, &inst("e1"), &BuildBudget::start())
        .unwrap();
    let page = out
        .value
        .as_ref()
        .and_then(|o| o.page.as_ref())
        .unwrap_or_else(|| panic!("{:?}", out.diagnostics));
    assert!(page.main.contains("data-renders=\"1\""), "{}", page.main);
}

/// 01 §4.4 rule 5: every top-level call gets a fresh instance, so the
/// guest's render counter never passes 1.
#[test]
fn m9_fresh_instance_per_call() {
    let f = Fixture::new();
    let echo = f.load("t.echo", true).unwrap();
    for _ in 0..3 {
        let out = f
            .host
            .render(&echo, &inst("e1"), &BuildBudget::start())
            .unwrap();
        let main = &out.value.unwrap().page.unwrap().main;
        assert!(main.contains("data-renders=\"1\""), "{main}");
    }
}

/// DEC-9: t.child delegates to t.echo through `parent.render`, in the
/// parent's own Store; its diagnostics are attributed to each module.
#[test]
fn dec9_child_delegates_to_parent() {
    let f = Fixture::new();
    let child = f.load("t.child", true).unwrap();
    assert_eq!(child.chain_len(), 2);
    let out = f
        .host
        .render(&child, &inst("e1"), &BuildBudget::start())
        .unwrap();
    let page = out
        .value
        .as_ref()
        .and_then(|o| o.page.as_ref())
        .unwrap_or_else(|| panic!("{:?}", out.diagnostics));
    assert!(
        page.main
            .starts_with("<div class=\"child\"><article data-renders=\"1\">"),
        "{}",
        page.main
    );
    // t.echo's report, made in the parent's frame, is the parent's.
    assert_eq!(codes(&out.diagnostics), ["W-ECHO"]);
    assert_eq!(out.diagnostics[0].origin, module("t.echo"));
}

/// 01 §4.2: a root's `parent.*` is an error returned to the guest, which
/// may fall back; it doesn't fail the call by itself.
#[test]
fn m5_root_parent_call_gets_the_stub() {
    let f = Fixture::new();
    let root = f.load("t.deep-1", true).unwrap();
    let out = f
        .host
        .render(&root, &inst("e1"), &BuildBudget::start())
        .unwrap();
    let main = &out.value.unwrap().page.unwrap().main;
    assert_eq!(main, "<p class=\"deep-base\">blog/e1</p>");
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
}

/// Decision C, 04 M9: bytes returned to the guest are capped per call;
/// past the cap the module stops with E-BUDGET-RETURN. (t.echo receives
/// 32 bytes: its `site.get` summary.)
#[test]
fn m9_returned_bytes_are_capped() {
    for (limit, ok) in [(16, false), (4096, true)] {
        let h = HostEngine::new().unwrap();
        let host = common::module_host(&h).with_return_limit(limit);
        host.render_core()
            .unwrap()
            .load_snapshot(&common::small_site())
            .unwrap()
            .unwrap();
        let f = Fixture { h, host };
        let echo = f.load("t.echo", true).unwrap();
        let out = f
            .host
            .render(&echo, &inst("e1"), &BuildBudget::start())
            .unwrap();
        assert_eq!(out.value.is_some(), ok, "{limit}: {:?}", out.diagnostics);
        assert_eq!(
            codes(&out.diagnostics).contains(&E_BUDGET_RETURN),
            !ok,
            "{limit}: {:?}",
            out.diagnostics
        );
    }
}

/// 04 M9, DEC-16: t.loop is interrupted within its deadline + 10%.
#[test]
fn m9_loop_hits_the_deadline() {
    let f = Fixture::new();
    let deadline = manifest("t.loop").limits.deadline_ms();
    let m = f.load("t.loop", true).unwrap();
    let t = Instant::now();
    let out = f
        .host
        .render(&m, &inst("e1"), &BuildBudget::start())
        .unwrap();
    let ms = t.elapsed().as_millis();
    assert!(out.value.is_none());
    assert_eq!(codes(&out.diagnostics), [E_BUDGET_DEADLINE]);
    let d = &out.diagnostics[0];
    assert!(
        d.message.contains("t.loop") && d.message.contains("e1"),
        "{d:?}"
    );
    eprintln!("t.loop stopped after {ms} ms (deadline {deadline} ms)");
    let max = u128::from(deadline) * 11 / 10;
    assert!(ms <= max, "{ms} ms for a {deadline} ms deadline");
    assert!(ms + 5 >= u128::from(deadline), "{ms} ms: stopped too early");
    // The host recovers: the next call works.
    let echo = f.load("t.echo", true).unwrap();
    let ok = f
        .host
        .render(&echo, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(ok.value.is_some(), "{:?}", ok.diagnostics);
}

/// 04 M9: the build time limit caps the call and is reported as such.
#[test]
fn m9_build_time_limit() {
    let f = Fixture::new();
    let m = f.load("t.loop", true).unwrap();
    let out = f
        .host
        .render(&m, &inst("e1"), &BuildBudget::with_limit_ms(100))
        .unwrap();
    assert_eq!(codes(&out.diagnostics), [E_BUDGET_BUILD]);
    let out = f
        .host
        .render(&m, &inst("e1"), &BuildBudget::with_limit_ms(0))
        .unwrap();
    assert_eq!(codes(&out.diagnostics), [E_BUDGET_BUILD]);
}

/// 01 §4.3 (DEC-16, S04): t.alloc grows past 256 MiB and gets
/// E-BUDGET-MEMORY, naming the module and the instance.
#[test]
fn m9_alloc_hits_the_memory_limit() {
    let f = Fixture::new();
    let m = f.load("t.alloc", true).unwrap();
    let out = f
        .host
        .render(&m, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(out.value.is_none());
    assert_eq!(codes(&out.diagnostics), [E_BUDGET_MEMORY]);
    let d = &out.diagnostics[0];
    assert!(
        d.message.contains("t.alloc") && d.message.contains("e1"),
        "{d:?}"
    );
}

/// 01 §4.2: t.badimport imports an interface its manifest doesn't list:
/// refused at load, and a forced link can't instantiate it either.
#[test]
fn t4_7_badimport_refused_and_unlinkable() {
    let f = Fixture::new();
    let e = f.load("t.badimport", true).unwrap_err();
    assert_eq!(e.code, E_MODULE_IMPORTS);
    let m = manifest("t.badimport");
    let c = component(&f.h, "t.badimport");
    let forced = f
        .host
        .load_forced(ModuleSpec {
            id: m.module.id.clone(),
            deadline_ms: 2000,
            capabilities: &m.capabilities.imports,
            component: &c,
            parent: None,
        })
        .unwrap_err();
    assert_eq!(forced.code, E_MODULE_IMPORTS);
    assert!(forced.message.contains("can't be linked"), "{forced:?}");
}

/// 01 §3.5, §4.2 (phase 06 review, T4.7): render-core's own interfaces
/// are never linkable, whatever the manifest says.
#[test]
fn t4_7_rcimport_refused_and_unlinkable() {
    let f = Fixture::new();
    let e = f.load("t.rcimport", true).unwrap_err();
    assert_eq!(e.code, E_MODULE_IMPORTS);
    assert!(e.message.contains("render-core's own interface"), "{e:?}");
    let m = manifest("t.rcimport");
    let c = component(&f.h, "t.rcimport");
    let forced = f
        .host
        .load_forced(ModuleSpec {
            id: m.module.id.clone(),
            deadline_ms: 2000,
            capabilities: &m.capabilities.imports,
            component: &c,
            parent: None,
        })
        .unwrap_err();
    assert!(forced.message.contains("can't be linked"), "{forced:?}");
}

/// 01 §2.6, 04 M8 (T4.3): t.badaux returns `../../.github/x.yml`.
#[test]
fn m8_badaux_refused() {
    let f = Fixture::new();
    let m = f.load("t.badaux", true).unwrap();
    let out = f
        .host
        .render(&m, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(out.value.is_none());
    assert!(
        codes(&out.diagnostics).contains(&E_AUX_NAME),
        "{:?}",
        out.diagnostics
    );
}

fn big(spec: &str) -> Instance {
    Instance {
        sections: vec![("spec".to_owned(), spec.to_owned())],
        ..inst("e1")
    }
}

/// 04 M9, plan-13 G: a `main` of exactly 16 MiB passes the render
/// boundary and one byte more is refused there with `E-BUDGET`, naming the
/// module and the instance; render-core never sees the output.
#[test]
fn m9_output_main_over_cap_refused() {
    let f = Fixture::new();
    let m = f.load("t.big", true).unwrap();
    let budget = BuildBudget::start();
    let at = f.host.render(&m, &big("main=16777216"), &budget).unwrap();
    assert_eq!(
        at.value.and_then(|o| o.page).map(|p| p.main.len()),
        Some(16 << 20)
    );
    let over = f.host.render(&m, &big("main=16777217"), &budget).unwrap();
    assert!(over.value.is_none());
    assert_eq!(
        codes(&over.diagnostics),
        [E_BUDGET],
        "{:?}",
        over.diagnostics
    );
    let d = &over.diagnostics[0];
    assert!(d.message.contains("t.big (e1)"), "{d:?}");
    assert_eq!(d.origin, Origin::Host);
}

/// 04 M9, plan-13 G: 64 aux files pass; 65, one of 16 MiB and a byte, or
/// 64 MiB and more in all are each refused with `E-BUDGET`.
#[test]
fn m9_output_aux_caps_refused() {
    let f = Fixture::new();
    let m = f.load("t.big", true).unwrap();
    let budget = BuildBudget::start();
    let ok = f
        .host
        .render(&m, &big("aux=64 aux-bytes=1"), &budget)
        .unwrap();
    assert_eq!(
        ok.value.map(|o| o.aux_files.len()),
        Some(64),
        "{:?}",
        ok.diagnostics
    );
    for (spec, says) in [
        ("aux=65 aux-bytes=1", "65 aux files"),
        ("aux=1 aux-bytes=16777217", "\"a0.txt\" of 16777217 bytes"),
        ("aux=5 aux-bytes=13631488", "68157440 bytes in all"),
    ] {
        let out = f.host.render(&m, &big(spec), &budget).unwrap();
        assert!(out.value.is_none(), "{spec}");
        assert_eq!(
            codes(&out.diagnostics),
            [E_BUDGET],
            "{spec}: {:?}",
            out.diagnostics
        );
        assert!(
            out.diagnostics[0].message.contains(says),
            "{spec}: {:?}",
            out.diagnostics
        );
    }
}

/// 04 M9, plan-13 F: a `build.*` call with no build time left doesn't
/// run; one that outlives what is left stops with `E-BUDGET-BUILD`,
/// naming the call and the entry, and render-core works afterwards.
#[test]
fn m9_build_call_stops_at_the_build_limit() {
    let f = Fixture::new();
    let mut ran = false;
    let none = f
        .host
        .build_call(
            &BuildBudget::with_limit_ms(0),
            "build.fragments",
            Some("e1"),
            |rc, s| {
                ran = true;
                rc.site_module_build().call_publish_view(s)
            },
        )
        .unwrap();
    assert!(!ran);
    assert_eq!(none.map(|_| ()).unwrap_err().code, E_BUDGET_BUILD);

    let text = "*a* ".repeat(250_000);
    let slow = f
        .host
        .build_call(
            &BuildBudget::with_limit_ms(5),
            "build.assemble-page",
            Some("e1"),
            |rc, s| {
                rc.site_module_content().call_plain_text(
                    s,
                    &text,
                    module_host::rc::bindings::exports::site::module::content::Profile::Block,
                )
            },
        )
        .unwrap();
    let d = slow.map(|_| ()).unwrap_err();
    assert_eq!(d.code, E_BUDGET_BUILD, "{d:?}");
    assert!(d.message.contains("build.assemble-page for e1"), "{d:?}");

    let after = f
        .host
        .build_call(
            &BuildBudget::start(),
            "build.publish-view",
            None,
            |rc, s| {
                rc.site_module_content().call_plain_text(
                    s,
                    "*b*",
                    module_host::rc::bindings::exports::site::module::content::Profile::Block,
                )
            },
        )
        .unwrap();
    assert_eq!(after.unwrap(), "b");
}

/// 04 M9, plan-13 F (phase 13 security review): a `build.*` call that
/// outlives its own deadline, with the build's time left, stops with
/// `E-BUDGET-DEADLINE` naming the call and the entry, and render-core works
/// afterwards.
#[test]
fn m9_build_call_stops_at_its_own_deadline() {
    let f = Fixture::new();
    let text = "*a* ".repeat(250_000);
    let slow = f
        .host
        .build_call(
            &BuildBudget::with_limit_ms(300_000).with_call_limit_ms(5),
            "build.assemble-page",
            Some("e1"),
            |rc, s| {
                rc.site_module_content().call_plain_text(
                    s,
                    &text,
                    module_host::rc::bindings::exports::site::module::content::Profile::Block,
                )
            },
        )
        .unwrap();
    let d = slow.map(|_| ()).unwrap_err();
    assert_eq!(d.code, E_BUDGET_DEADLINE, "{d:?}");
    assert!(d.message.contains("build.assemble-page for e1"), "{d:?}");
    let after = f
        .host
        .build_call(
            &BuildBudget::start(),
            "build.publish-view",
            None,
            |rc, s| {
                rc.site_module_content().call_plain_text(
                    s,
                    "*b*",
                    module_host::rc::bindings::exports::site::module::content::Profile::Block,
                )
            },
        )
        .unwrap();
    assert_eq!(after.unwrap(), "b");
}

/// A5 (phase 12): t.contrib loads with its contributions, and its render
/// gives `feed.xml` and no page, as `core.feed` will (01 §2.6).
#[test]
fn a5_contrib_renders_an_aux_file_and_no_page() {
    let f = Fixture::new();
    let m = f.load("t.contrib", true).unwrap();
    let out = f
        .host
        .render(&m, &inst("e1"), &BuildBudget::start())
        .unwrap();
    let value = out
        .value
        .as_ref()
        .unwrap_or_else(|| panic!("{:?}", out.diagnostics));
    assert!(value.page.is_none());
    let names: Vec<&str> = value.aux_files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["feed.xml"]);
    assert_eq!(manifest("t.contrib").contributions.len(), 5);
}

/// 01 §4.4 rule 4: a chain of 9 is refused at load, and if forced, the
/// call stack returns E-MODULE-DEPTH as data: an error, never a trap.
#[test]
fn m5_deep_chain_is_an_error_not_a_trap() {
    let f = Fixture::new();
    let e = f.load("t.deep-9", true).unwrap_err();
    assert_eq!(e.code, E_MODULE_DEPTH);
    let deep = f.load("t.deep-9", false).unwrap();
    assert_eq!(deep.chain_len(), 9);
    let out = f
        .host
        .render(&deep, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(out.value.is_none(), "{:?}", out.diagnostics);
    // One diagnostic, from the host's call stack: the modules passing it
    // up don't duplicate it, and nothing trapped.
    assert_eq!(codes(&out.diagnostics), [E_MODULE_DEPTH]);
    assert_eq!(out.diagnostics[0].origin, Origin::Host);
    // A chain of 8 renders.
    let eight = f.load("t.deep-8", true).unwrap();
    let out = f
        .host
        .render(&eight, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(out.value.is_some(), "{:?}", out.diagnostics);
}

/// 04 M9 (security review): the epoch ticker lives as long as any host
/// that sets deadlines, so dropping the `HostEngine` the caller built
/// can't leave `t.loop` running forever.
#[test]
fn m9_ticker_outlives_the_host_engine() {
    let h = HostEngine::new().unwrap();
    let host = common::module_host(&h);
    let m = manifest("t.loop");
    let c = component(&h, "t.loop");
    let looping = host
        .load(ModuleSpec {
            id: m.module.id.clone(),
            deadline_ms: 200,
            capabilities: &m.capabilities.imports,
            component: &c,
            parent: None,
        })
        .unwrap();
    drop(h);
    // On its own thread, so a missing ticker fails here, not at the job's
    // timeout.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let out = host.render(&looping, &inst("e1"), &BuildBudget::start());
        tx.send(out).ok();
    });
    let out = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("t.loop ran on for 30 s: no epoch ticker")
        .unwrap();
    assert_eq!(codes(&out.diagnostics), [E_BUDGET_DEADLINE]);
}

/// Decision C (phase 07 security review 2, low 3): time spent waiting for
/// another call on the same host counts against the build.
#[test]
fn m9_waiting_for_the_gate_counts_against_the_build() {
    let f = Fixture::new();
    let echo = f.load("t.echo", true).unwrap();
    let budget = BuildBudget::with_limit_ms(300);
    let out = std::thread::scope(|s| {
        let held = f.host.render_core().unwrap();
        let host = &f.host;
        let (echo, budget) = (&echo, &budget);
        let waiting = s.spawn(move || host.render(echo, &inst("e1"), budget).unwrap());
        std::thread::sleep(Duration::from_millis(600));
        drop(held);
        waiting.join().unwrap()
    });
    assert_eq!(codes(&out.diagnostics), [E_BUDGET_BUILD]);
}

/// 04 M9 (phase 07 security review 2): a component compiled on another
/// engine is refused, since its Stores wouldn't get this host's ticker.
#[test]
fn m9_component_from_another_engine_refused() {
    let f = Fixture::new();
    let other = HostEngine::new().unwrap();
    let m = manifest("t.echo");
    let c = component(&other, "t.echo");
    let refused = f
        .host
        .load(ModuleSpec {
            id: m.module.id.clone(),
            deadline_ms: 2000,
            capabilities: &m.capabilities.imports,
            component: &c,
            parent: None,
        })
        .unwrap_err();
    assert_eq!(refused.code, E_MODULE_IMPORTS);
    assert!(refused.message.contains("another engine"), "{refused:?}");
}

/// 04 M9, DEC-20 D2 (security review): concurrent top-level calls on one
/// host are serialized, so each call's diagnostics stay its own.
#[test]
fn m9_concurrent_calls_keep_their_frames() {
    let f = Fixture::new();
    let echo = f.load("t.echo", true).unwrap();
    let child = f.load("t.child", true).unwrap();
    std::thread::scope(|s| {
        for (k, m) in [&echo, &child, &echo, &child].into_iter().enumerate() {
            let host = &f.host;
            s.spawn(move || {
                for i in 0..25 {
                    let id = format!("c{k}x{i}");
                    let out = host.render(m, &inst(&id), &BuildBudget::start()).unwrap();
                    assert!(!out.failed(), "{id}: {:?}", out.diagnostics);
                    assert_eq!(codes(&out.diagnostics), ["W-ECHO"], "{id}");
                    let d = &out.diagnostics[0];
                    assert_eq!(d.entry.as_ref().map(|e| e.as_str()), Some(id.as_str()));
                    assert!(d.message.ends_with(&format!("blog/{id}")), "{d:?}");
                }
            });
        }
    });
}

/// DEC-16, S04 (security review): a module that uses its whole budget
/// doesn't make render-core trap on the way out; render-core's Store is
/// never rebuilt.
#[test]
fn m9_module_deadline_leaves_render_core_alone() {
    let f = Fixture::new();
    let m = f.load("t.loop", true).unwrap();
    for _ in 0..5 {
        let out = f
            .host
            .render(&m, &inst("e1"), &BuildBudget::start())
            .unwrap();
        assert_eq!(codes(&out.diagnostics), [E_BUDGET_DEADLINE]);
        assert!(!out.diagnostics[0].message.contains("render-core stopped"));
    }
    assert_eq!(f.host.render_core().unwrap().rebuilds(), 0);
}

/// 04 M9 (security review): a full chain of 8 nested Stores runs on a
/// call-pool worker without overflowing its native stack. A call made on
/// a worker runs there: with the host's one worker busy running the
/// caller, waiting for another would never end (DEC-22).
#[test]
fn m9_full_chain_on_a_pool_worker() {
    let pool = Arc::new(CallPool::with_workers(1).unwrap());
    let f = Arc::new(Fixture::on(Arc::clone(&pool)));
    let eight = f.load("t.deep-8", true).unwrap();
    let f2 = Arc::clone(&f);
    let (tx, rx) = mpsc::channel();
    pool.submit(move || {
        let out = f2
            .host
            .render(&eight, &inst("e1"), &BuildBudget::start())
            .unwrap();
        tx.send(out).unwrap();
    })
    .unwrap();
    let out = rx
        .recv_timeout(Duration::from_secs(60))
        .expect("a call made on the pool's only worker never finished");
    assert!(!out.failed(), "{:?}", out.diagnostics);
    let main = out.value.unwrap().page.unwrap().main;
    assert_eq!(main.matches("<div class=\"deep\">").count(), 7, "{main}");
}

/// 04 M9, DEC-22 (phase 08 security review): a pool worker never waits
/// for a host's gate, because the gate's holder may be waiting for that
/// worker. With one worker, a job that waited for the gate while its
/// holder waited for the job would never end; the job's calls are refused
/// at once with `PoolBusy` instead, and run once the gate is free.
#[test]
fn m9_a_worker_never_waits_for_the_gate() {
    let pool = Arc::new(CallPool::with_workers(1).unwrap());
    let f = Arc::new(Fixture::on(Arc::clone(&pool)));
    let (busy, free) = (
        f.load("t.echo", true).unwrap(),
        f.load("t.echo", true).unwrap(),
    );
    let held = f.host.render_core().unwrap();
    let (tx, rx) = mpsc::channel();
    let f2 = Arc::clone(&f);
    pool.submit(move || {
        let render = f2.host.render(&busy, &inst("e1"), &BuildBudget::start());
        let rc = f2.host.render_core().map(|_| ());
        tx.send((render.map(|_| ()), rc)).unwrap();
    })
    .unwrap();
    let (render, rc) = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("a pool worker waited for the gate its holder kept");
    assert!(matches!(render, Err(HostError::PoolBusy)), "{render:?}");
    assert!(matches!(rc, Err(HostError::PoolBusy)), "{rc:?}");
    drop(held);
    let (tx, rx) = mpsc::channel();
    let f2 = Arc::clone(&f);
    pool.submit(move || {
        let out = f2.host.render(&free, &inst("e1"), &BuildBudget::start());
        tx.send(out.map(|o| o.failed())).unwrap();
    })
    .unwrap();
    let failed = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(matches!(failed, Ok(false)), "{failed:?}");
}

/// 04 M9, DEC-22 "Process model": the public API runs every top-level
/// call on the pool, so the deepest allowed chain completes, and a forced
/// deeper one is refused as data, even when the caller's thread has a
/// stack far too small for a chain of nested Stores.
#[test]
fn m9_deepest_chain_from_a_small_stack() {
    const SMALL_STACK: usize = 64 << 10;
    let f = Fixture::new();
    let eight = f.load("t.deep-8", true).unwrap();
    let nine = f.load("t.deep-9", false).unwrap();
    let (eight_out, nine_out) = std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("small-stack".into())
            .stack_size(SMALL_STACK)
            .spawn_scoped(s, || {
                let budget = BuildBudget::start();
                let eight_out = f.host.render(&eight, &inst("e1"), &budget).unwrap();
                let nine_out = f.host.render(&nine, &inst("e1"), &budget).unwrap();
                (eight_out, nine_out)
            })
            .unwrap()
            .join()
            .unwrap()
    });
    assert!(!eight_out.failed(), "{:?}", eight_out.diagnostics);
    let main = eight_out.value.unwrap().page.unwrap().main;
    assert_eq!(main.matches("<div class=\"deep\">").count(), 7, "{main}");
    assert!(nine_out.value.is_none());
    assert_eq!(codes(&nine_out.diagnostics), [E_MODULE_DEPTH]);
}

/// 01 §1.1, DEC-22: a top-level call goes through the pool's bounded
/// queue; when it is full the call is refused at once with the pool's
/// own `PoolBusy`, and the host works again once the queue drains.
#[test]
fn m9_full_pool_refuses_a_top_level_call() {
    let pool = Arc::new(CallPool::with_workers(1).unwrap());
    let f = Fixture::on(Arc::clone(&pool));
    let echo = f.load("t.echo", true).unwrap();
    // Compiled before the clock starts: compiling isn't the refusal being
    // timed, and in a loaded test run it alone took 7.8 s.
    let echo_component = component(&f.h, "t.echo");
    let (release, wait) = mpsc::channel::<()>();
    let (started, is_running) = mpsc::channel::<()>();
    let blocker = pool
        .submit(move || {
            started.send(()).unwrap();
            wait.recv().unwrap();
        })
        .unwrap();
    is_running.recv_timeout(Duration::from_secs(5)).unwrap();
    let queued: Vec<_> = (0..QUEUE_CAPACITY)
        .map(|_| pool.submit(|| ()).unwrap())
        .collect();
    let t = Instant::now();
    let refused = f.host.render(&echo, &inst("e1"), &BuildBudget::start());
    assert!(matches!(refused, Err(HostError::PoolBusy)), "{refused:?}");
    let described = f.host.describe(&echo, &BuildBudget::start());
    assert!(
        matches!(described, Err(HostError::PoolBusy)),
        "{described:?}"
    );
    // Install's describe reports a busy pool as E-HOST-BUSY, from the
    // host: nothing trapped (PR #20 proposal 19).
    let refused = f
        .host
        .describe_package(&echo_component, &manifest("t.echo"))
        .unwrap_err();
    assert_eq!(codes(&refused), [E_HOST_BUSY]);
    assert_eq!(refused[0].origin, Origin::Host);
    assert!(refused[0].message.contains("busy"), "{refused:?}");
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    release.send(()).unwrap();
    blocker.join().unwrap();
    for h in queued {
        h.join().unwrap();
    }
    let out = f
        .host
        .render(&echo, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(!out.failed(), "{:?}", out.diagnostics);
}

/// 04 M9 (PR #20 proposal 19): only a busy pool is `E-HOST-BUSY` at
/// install. A host that failed closed after a panic stays `E-MODULE-TRAP`,
/// so its user is never told to try again.
#[test]
fn m9_failed_closed_host_is_not_busy_at_install() {
    let f = Fixture::new();
    std::thread::scope(|s| {
        let poisoner = s.spawn(|| {
            let _held = f.host.render_core().unwrap();
            panic!("poison the host's gate (test)");
        });
        assert!(poisoner.join().is_err());
    });
    let refused = f
        .host
        .describe_package(&component(&f.h, "t.echo"), &manifest("t.echo"))
        .unwrap_err();
    assert_eq!(codes(&refused), [E_MODULE_TRAP]);
    assert!(!refused[0].message.contains("busy"), "{refused:?}");
}

/// 01 §4.3 "Crash" (security review): if a rebuild can't replay the
/// snapshot, render-core refuses calls until the host loads one again,
/// rather than serving an empty site.
#[test]
fn m9_failed_replay_fails_closed() {
    let f = Fixture::new();
    {
        let mut rc = f.host.render_core().unwrap();
        rc.spoil_snapshot_for_test();
        rc.start_top_level(0);
        rc.invoke(|b, s| b.site_module_build().call_publish_view(s))
            .unwrap_err();
        assert!(rc.lost());
    }
    let echo = f.load("t.echo", true).unwrap();
    let out = f
        .host
        .render(&echo, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(out.failed());
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("load the snapshot again")),
        "{:?}",
        out.diagnostics
    );
    f.host
        .render_core()
        .unwrap()
        .load_snapshot(&common::small_site())
        .unwrap()
        .unwrap();
    let ok = f
        .host
        .render(&echo, &inst("e1"), &BuildBudget::start())
        .unwrap();
    assert!(!ok.failed(), "{:?}", ok.diagnostics);
}
