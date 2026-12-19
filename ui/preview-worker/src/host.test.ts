// The preview's module host over fake glue (01 §2.4, §4.2–§4.4, §7.3;
// DEC-9, DEC-10, DEC-20 D2; 04 M9).

import { describe, expect, it } from "vitest";

import {
  type Call,
  type Glue,
  type Loaded,
  ModuleHost,
  type RenderCoreExports,
  Stopped,
  type WitDiagnostic,
  type WitInstance,
  type WitOutput,
  attributeFrame,
  auxNameProblem,
  load,
  outputProblems,
  returnedBytes,
} from "./host";
import type { BundleModule } from "./worker-protocol";

type Imports = Record<string, Record<string, (...a: never[]) => unknown>>;
type Behaviour = (imports: Imports, inst: WitInstance) => WitOutput;

const INST: WitInstance = { id: "e1", path: "blog/e1", header: "{}", sections: [] };
const OUT: WitOutput = { page: { main: "<p>x</p>" }, auxFiles: [] };

function warn(code: string): WitDiagnostic {
  return { severity: "warning", code, message: code };
}

function fakeRc(): { rc: RenderCoreExports; log: string[]; pending: WitDiagnostic[] } {
  const log: string[] = [];
  const pending: WitDiagnostic[] = [];
  const rc = {
    snapshot: {
      load: () => undefined,
      applyDelta: () => undefined,
      enterCall: (c: { moduleId: string; instance?: string }) => {
        log.push(`enter ${c.moduleId} ${c.instance ?? "-"}`);
      },
      exitCall: () => {
        log.push("exit");
        return pending.splice(0);
      },
    },
    build: {
      instance: () => INST,
      assemblePage: () => ({ path: "", html: "", plan: "null", resources: [], warnings: [] }),
    },
    site: { get: () => ({ module: "t.child@0" }) },
    content: {
      markdown: (s: string) => `<p>${s}</p>`,
      annotated: () => ({ numbers: '{"n":1}' }),
      boom: () => {
        throw new RangeError("Maximum call stack size exceeded");
      },
      refuse: () => {
        throw Object.assign(new Error("refused"), { payload: [warn("W-".padEnd(100, "x"))] });
      },
    },
    assets: { resolve: () => ({ url: "x.png" }) },
    transclusion: {},
    diagnostics: {
      report: (d: WitDiagnostic) => {
        pending.push(d);
      },
    },
  };
  return { rc, log, pending };
}

/** A fake component whose `render` runs `behaviour`, counting instances
 *  and recording the import keys it was given. */
function fakeGlue(behaviour: Behaviour, stats: { instances: number; keys: string[][] }): Glue {
  return {
    instantiate: (_get, imports) => {
      stats.instances += 1;
      stats.keys.push(Object.keys(imports).sort());
      const i = imports as Imports;
      return {
        renderer: {
          describe: () => "{}",
          validate: () => [],
          render: (inst: WitInstance) => behaviour(i, inst),
        },
      };
    },
  };
}

function loaded(id: string, parent: Loaded | null, imports: string[] = ["site:module/parent"]): Loaded {
  return { id, deadlineMs: 2000, glue: { js: `${id}.js`, core: {} }, imports, parent };
}

function setup(glues: Record<string, Behaviour>, returnLimit?: number) {
  const { rc, log, pending } = fakeRc();
  const stats = { instances: 0, keys: [] as string[][] };
  const frames: (string | null)[] = [];
  let traps = 0;
  const host = new ModuleHost({
    rc: () => rc,
    code: {
      glue: (url) => fakeGlue(glues[url.replace(/\.js$/, "")] ?? (() => OUT), stats),
      core: () => {
        throw new Error("no core");
      },
    },
    onFrame: (m) => frames.push(m),
    onRenderCoreTrap: () => {
      traps += 1;
    },
    ...(returnLimit === undefined ? {} : { returnLimit }),
  });
  const call = (): Call => ({ instance: "e1", stack: [], diagnostics: [], instances: [], numbers: null, returned: 0 });
  return { host, log, pending, stats, frames, call, traps: () => traps };
}

const parentRender = (i: Imports, inst: WitInstance): WitOutput =>
  (i["site:module/parent"]?.["render"] as (x: WitInstance) => WitOutput)(inst);

describe("ModuleHost", () => {
  it("dec10_frames_bracket_every_module_parents_included", () => {
    const s = setup({ "t.child": parentRender, "t.base": () => OUT });
    const c = s.call();
    const out = s.host.frame(c, loaded("t.child", loaded("t.base", null)), (r) => r.render(INST));
    expect(out).toBe(OUT);
    expect(s.log).toEqual(["enter t.child e1", "enter t.base e1", "exit", "exit"]);
    expect(s.frames).toEqual(["t.child", "t.base", null, null]);
    expect(c.stack).toEqual([]);
  });

  it("01 §7.3: a fresh module instance for every call, the parent's too", () => {
    const s = setup({ "t.child": parentRender });
    const m = loaded("t.child", loaded("t.base", null));
    s.host.frame(s.call(), m, (r) => r.render(INST));
    s.host.frame(s.call(), m, (r) => r.render(INST));
    expect(s.stats.instances).toBe(4);
  });

  it("dec20_d2_frame_diagnostics_are_attributed", () => {
    const s = setup({
      "t.child": (i) => {
        (i["site:module/diagnostics"]?.["report"] as (d: WitDiagnostic) => void)(warn("W-CHILD"));
        s.pending.push(warn("W-TX-MISSING"), warn("E-MODULE-DIAGNOSTIC"));
        return OUT;
      },
    });
    const c = s.call();
    s.host.frame(c, loaded("t.child", null, ["site:module/diagnostics"]), (r) => r.render(INST));
    expect(c.diagnostics.map((d) => [d.code, d.origin])).toEqual([
      ["W-CHILD", "module:t.child"],
      ["W-TX-MISSING", "render-core"],
      ["E-MODULE-DIAGNOSTIC", "render-core"],
    ]);
    expect(attributeFrame([warn("W-X")], "t.a")[0]).toMatchObject({ origin: "module:t.a", entry: null });
  });

  it("m9_chain_is_at_most_8_deep", () => {
    // Nine modules, each calling its parent: the ninth call is refused,
    // returned as data and kept as a host error.
    let m: Loaded | null = null;
    const glues: Record<string, Behaviour> = {};
    for (let k = 9; k >= 1; k -= 1) {
      m = loaded(`t.d${String(k)}`, m);
      glues[`t.d${String(k)}`] = (i, inst) => {
        try {
          return parentRender(i, inst);
        } catch (e) {
          return { page: { main: JSON.stringify((e as { payload: unknown }).payload) }, auxFiles: [] };
        }
      };
    }
    const s = setup(glues);
    const c = s.call();
    if (m === null) {
      throw new Error("no chain");
    }
    const out = s.host.frame(c, m, (r) => r.render(INST));
    expect(out.page?.main).toContain("E-MODULE-DEPTH");
    expect(c.diagnostics).toEqual([
      expect.objectContaining({
        code: "E-MODULE-DEPTH",
        origin: "host",
        entry: "e1",
        message: "calling t.d9 would make the chain 9 deep; at most 8 are allowed",
      }),
    ]);
    expect(s.stats.instances).toBe(8);
  });

  it("01 §4.2: a root's parent.* is refused as data and not kept", () => {
    let refused: unknown = null;
    const s = setup({
      "t.root": (i, inst) => {
        try {
          parentRender(i, inst);
        } catch (e) {
          refused = (e as { payload: unknown }).payload;
        }
        return OUT;
      },
    });
    const c = s.call();
    s.host.frame(c, loaded("t.root", null), (r) => r.render(INST));
    expect(refused).toEqual([
      { severity: "error", code: "E-MODULE-NO-PARENT", message: "t.root called parent.* but has no parent", entry: "e1" },
    ]);
    expect(c.diagnostics).toEqual([]);
  });

  it("t3_6: a trap stops the call and names the innermost module", () => {
    const s = setup({
      "t.child": parentRender,
      "t.base": () => {
        throw new WebAssembly.RuntimeError("unreachable");
      },
    });
    const c = s.call();
    let stopped: unknown;
    try {
      s.host.frame(c, loaded("t.child", loaded("t.base", null)), (r) => r.render(INST));
    } catch (e) {
      stopped = e;
    }
    expect(stopped).toBeInstanceOf(Stopped);
    expect((stopped as Stopped).diagnostic).toMatchObject({
      code: "E-MODULE-TRAP",
      origin: "host",
      message: "module t.base stopped while rendering e1: unreachable",
    });
    // Both frames were closed.
    expect(s.log).toEqual(["enter t.child e1", "enter t.base e1", "exit", "exit"]);
  });

  it("dec10: invalid UTF-8 from a module fails that render only, as in wasmtime", () => {
    // The glue's decoders are fatal (phase 15 CONFLICT C), so a module
    // that sends invalid UTF-8 throws a TypeError inside its glue.
    const decoder = new TextDecoder("utf-8", { ignoreBOM: true, fatal: true });
    let invalid = true;
    const s = setup({
      "t.child": () => {
        if (invalid) {
          decoder.decode(new Uint8Array([0x61, 0xff]));
        }
        return OUT;
      },
    });
    let stopped: unknown;
    try {
      s.host.frame(s.call(), loaded("t.child", null), (r) => r.render(INST));
    } catch (e) {
      stopped = e;
    }
    expect(stopped).toBeInstanceOf(Stopped);
    expect((stopped as Stopped).diagnostic).toMatchObject({ code: "E-MODULE-TRAP", origin: "host" });
    expect((stopped as Stopped).diagnostic.message).toMatch(/^module t\.child stopped while rendering e1: /);
    // render-core isn't marked for a rebuild, and the module renders again.
    expect(s.traps()).toBe(0);
    invalid = false;
    expect(s.host.frame(s.call(), loaded("t.child", null), (r) => r.render(INST))).toEqual(OUT);
  });

  it("a module's err passes through as data", () => {
    const s = setup({
      "t.child": () => {
        throw Object.defineProperty(new Error("x"), "payload", { value: [warn("E-MINE")] });
      },
    });
    expect(() => s.host.frame(s.call(), loaded("t.child", null), (r) => r.render(INST))).toThrow(
      expect.objectContaining({ payload: [warn("E-MINE")] }) as Error,
    );
  });

  it("a trap inside render-core marks it for a rebuild", () => {
    const s = setup({
      "t.child": (i) => {
        (i["site:module/content"]?.["boom"] as () => void)();
        return OUT;
      },
    });
    expect(() =>
      s.host.frame(s.call(), loaded("t.child", null, ["site:module/content"]), (r) => r.render(INST)),
    ).toThrow(Stopped);
    expect(s.traps()).toBe(1);
  });

  it("01 §4.2: a module gets only the imports its manifest lists", () => {
    const s = setup({});
    s.host.frame(s.call(), loaded("t.child", null, ["site:module/site", "site:module/assets"]), (r) =>
      r.render(INST),
    );
    expect(s.stats.keys[0]).toEqual(["site:module/assets", "site:module/site", "site:module/types"]);
  });

  it("01 §4.2: render-core's own interfaces and inherited names are never imports", () => {
    const s = setup({});
    const asked = ["snapshot", "build", "editor", "constructor", "toString", "__proto__"].map((n) => `site:module/${n}`);
    s.host.frame(s.call(), loaded("t.child", null, asked), (r) => r.render(INST));
    expect(s.stats.keys[0]).toEqual(["site:module/types"]);
  });

  it("spec §4.2: content.annotated's numbers are kept for the margin UI", () => {
    const s = setup({
      "t.child": (i) => {
        (i["site:module/content"]?.["annotated"] as () => unknown)();
        return OUT;
      },
    });
    const c = s.call();
    s.host.frame(c, loaded("t.child", null, ["site:module/content"]), (r) => r.render(INST));
    expect(c.numbers).toBe('{"n":1}');
  });

  it("module-host's merge: at most 100 returned errors, the rest counted", () => {
    const c: Call = { instance: "e1", stack: [], diagnostics: [], instances: [], numbers: null, returned: 0 };
    ModuleHost.mergeModuleErrors(c, Array.from({ length: 103 }, (_, k) => warn(`W-${String(k)}`)), "t.a");
    expect(c.diagnostics).toHaveLength(101);
    expect(c.diagnostics.at(-1)).toMatchObject({
      code: "E-MODULE-DIAGNOSTIC",
      origin: "host",
      message: "module t.a returned 3 more diagnostics than the 100 allowed; they were dropped",
    });
  });
});

describe("load", () => {
  const mod = (id: string, parent: string | null, glue: boolean): BundleModule => ({
    id,
    version: "1.0.0",
    sha256: "0".repeat(64),
    parent: parent === null ? null : { id: parent, version: "1.0.0" },
    imports: [`imp-${id}`],
    "deadline-ms": id === "t.kid" ? 500 : 2000,
    glue: glue ? { js: `${id}.js`, core: {} } : null,
    libraries: [],
    editor: null,
  });

  it("01 §2.4: a module without a renderer runs its nearest ancestor's", () => {
    const ms = new Map(
      [mod("t.kid", "t.mid", false), mod("t.mid", "t.base", true), mod("t.base", null, true)].map((m) => [m.id, m]),
    );
    const l = load(ms, "t.kid");
    expect(l).toMatchObject({
      id: "t.kid",
      deadlineMs: 500,
      glue: { js: "t.mid.js" },
      imports: ["imp-t.mid"],
      parent: { id: "t.base", glue: { js: "t.base.js" }, parent: null },
    });
  });

  it("refuses what it can't resolve, as the server says it", () => {
    const ms = new Map(
      [mod("t.a", "t.b", true), mod("t.b", "t.a", true), mod("t.c", "t.gone", true)].map((m) => [m.id, m]),
    );
    expect(load(ms, "t.x")).toEqual({ code: "E-MODULE-LOCK", message: "t.x isn't in the site lock" });
    expect(load(ms, "t.a")).toEqual({ code: "E-MODULE-CHAIN", message: "t.a's chain loops at t.a" });
    expect(load(ms, "t.c")).toEqual({ code: "E-MODULE-LOCK", message: "t.gone 1.0.0 isn't in the site lock" });
    const none = new Map([mod("t.n", null, false)].map((m) => [m.id, m]));
    expect(load(none, "t.n")).toEqual({ code: "E-MODULE-CHAIN", message: "no module in t.n's chain has a renderer" });
  });
});

describe("output checks", () => {
  it("m8_aux_names", () => {
    for (const ok of ["feed.xml", "data.json", "robots.txt", "a.b.json"]) {
      expect(auxNameProblem(ok), ok).toBeNull();
    }
    for (const bad of ["", "..", "sub/feed.xml", "a\\b.xml", "index.json", "Fragments.JSON", "x.html", ".xml", "c:x.xml"]) {
      expect(auxNameProblem(bad), bad).not.toBeNull();
    }
  });

  it("m9_output_caps", () => {
    const big = new Uint8Array(16 * 1024 * 1024 + 1);
    const ds = outputProblems({ page: { main: "x" }, auxFiles: [["a.json", big]] }, "t.a", "e1");
    expect(ds).toEqual([
      expect.objectContaining({
        code: "E-BUDGET",
        message: 't.a (e1) returned the aux file "a.json" of 16777217 bytes; the limit is 16 MiB',
      }),
    ]);
    expect(outputProblems({ page: null, auxFiles: [["index.html", new Uint8Array()]] }, "t.a", "e1")[0]?.code).toBe(
      "E-AUX-NAME",
    );
  });
});

describe("the return cap (04 M9, E-BUDGET-RETURN)", () => {
  const CONTENT = "site:module/content";
  const fn = (i: Imports, name: string) => i[CONTENT]?.[name] as (...a: unknown[]) => unknown;
  const stoppedCode = (f: () => unknown): string => {
    try {
      f();
    } catch (e) {
      if (e instanceof Stopped) {
        return e.diagnostic.code;
      }
      throw e;
    }
    return "none";
  };

  it("m9_returned_bytes_count_utf8_and_byte_lists", () => {
    expect(returnedBytes("a")).toBe(1);
    expect(returnedBytes("é")).toBe(2);
    expect(returnedBytes("€")).toBe(3);
    expect(returnedBytes("😀")).toBe(4);
    expect(returnedBytes("\ud800x")).toBe(4);
    expect(returnedBytes(new Uint8Array(5))).toBe(5);
    expect(returnedBytes({ a: "ab", b: ["c", { tag: "some", val: 7 }], n: 3n, o: undefined })).toBe(7);
  });

  it("m9_return_cap_stops_a_module_that_takes_too_much", () => {
    const s = setup(
      {
        "t.big": (i) => {
          fn(i, "markdown")("x".repeat(40));
          fn(i, "markdown")("x".repeat(40));
          return OUT;
        },
      },
      64,
    );
    const c = s.call();
    const m = loaded("t.big", null, [CONTENT]);
    expect(stoppedCode(() => s.host.frame(c, m, (r) => r.render(INST)))).toBe("E-BUDGET-RETURN");
    expect(c.returned).toBe(94);
    expect(s.traps()).toBe(0);
  });

  it("m9_return_cap_counts_err_payloads_and_parent_results", () => {
    const refusing = setup(
      {
        "t.big": (i) => {
          try {
            fn(i, "refuse")();
          } catch (e) {
            // A guest gets the err as data, but can't catch a trap.
            if (e instanceof Stopped) {
              throw e;
            }
          }
          return OUT;
        },
      },
      64,
    );
    const m = loaded("t.big", null, [CONTENT]);
    expect(stoppedCode(() => refusing.host.frame(refusing.call(), m, (r) => r.render(INST)))).toBe("E-BUDGET-RETURN");

    const big: WitOutput = { page: { main: "y".repeat(100) }, auxFiles: [] };
    const parents = setup({ "t.child": parentRender, "t.base": () => big }, 64);
    const c = parents.call();
    const chain = loaded("t.child", loaded("t.base", null));
    expect(stoppedCode(() => parents.host.frame(c, chain, (r) => r.render(INST)))).toBe("E-BUDGET-RETURN");
    expect(c.stack).toEqual([]);

    const under = setup({ "t.child": parentRender, "t.base": () => big }, 128);
    expect(under.host.frame(under.call(), chain, (r) => r.render(INST))).toBe(big);
  });
});
