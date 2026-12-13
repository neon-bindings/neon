// TypeScript conformance: checks that Neon's generated declarations match
// runtime behavior, for every TypeScript shape Neon itself owns (each bare
// conversion and each built-in JSON shape). The fixtures are in
// `src/js/conformance.rs`.
//
// The rule being checked is the one in `doc/typescript.md` ("Design
// overview"):
//
// - Arguments: every value the runtime accepts must be allowed by the
//   declared type (or TypeScript rejects a valid call). A declared type may be
//   wider than the runtime, letting through a value the runtime rejects, only
//   where that's documented: those cases are listed in `EXCEPTIONS` below,
//   each with its reason.
// - Returns: every value an export actually returns must be assignable to its
//   declared type. Any exception is listed in `EXCEPTIONS` too.
//
// How it works: each sample below is a JavaScript value with an equivalent
// TypeScript expression. For every argument export and sample, the test calls
// the export (does the runtime accept the value?) and asks TypeScript whether
// the expression is assignable to the declared parameter type. For every
// return export, it renders each returned value as a TypeScript expression and
// asks whether it's assignable to the declared return type. All the
// TypeScript questions go into one generated file, so `tsc` runs once.
//
// Rows whose values can't be written as TypeScript expressions (boxed values,
// class instances) aren't covered here; their nominal brands are tested in
// `typescript.js`.

const assert = require("assert");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { execFileSync } = require("child_process");

const addon = require("..");

// [label, JavaScript value factory, TypeScript expression]
const SAMPLES = [
  ["42", () => 42, "42"],
  ["1.5", () => 1.5, "1.5"],
  ["-1", () => -1, "-1"],
  ["2 ** 32", () => 2 ** 32, "4294967296"],
  ["NaN", () => NaN, "NaN"],
  ['"s"', () => "s", '"s"'],
  ["true", () => true, "true"],
  ["null", () => null, "null"],
  ["undefined", () => undefined, "undefined"],
  ["10n", () => 10n, "10n"],
  ["{}", () => ({}), "{}"],
  ["{ a: 1 }", () => ({ a: 1 }), "{ a: 1 }"],
  ["{ Ok: 1 }", () => ({ Ok: 1 }), "{ Ok: 1 }"],
  ["() => {}", () => () => {}, "(() => {})"],
  ["[]", () => [], "[]"],
  ["[1]", () => [1], "[1]"],
  ['[1, "s"]', () => [1, "s"], '[1, "s"]'],
  ["Uint8Array", () => new Uint8Array(1), "new Uint8Array(1)"],
  ["Float64Array", () => new Float64Array(1), "new Float64Array(1)"],
  ["BigInt64Array", () => new BigInt64Array(1), "new BigInt64Array(1)"],
  ["Buffer", () => Buffer.from("x"), 'Buffer.from("x")'],
  [
    "DataView",
    () => new DataView(new ArrayBuffer(1)),
    "new DataView(new ArrayBuffer(1))",
  ],
  ["ArrayBuffer", () => new ArrayBuffer(1), "new ArrayBuffer(1)"],
  ["Date", () => new Date(0), "new Date(0)"],
  ["Error", () => new Error("e"), 'new Error("e")'],
  ["Promise", () => Promise.resolve(1), "Promise.resolve(1)"],
  ["symbol", () => Symbol("s"), 'Symbol("s")'],
];

// The argument omitted entirely: TypeScript allows it only for an optional
// parameter (`x?:`), and the runtime sees `undefined`.
const OMITTED = "(omitted)";

// Documented differences between the declarations and the runtime. Each entry
// names the export, the sample (for arguments) or the returned value (for
// returns), and why it's allowed. The test fails on any difference not listed
// here, and on any entry that no longer matches a difference. Each reason is
// explained in `doc/typescript.md`.

// Declared wider than the runtime, because TypeScript can't express the
// exact set of values.
const OBJECT_ADMITS_FUNCTIONS =
  "TypeScript's `object` includes functions, which Neon's object downcast " +
  "rejects; TypeScript can't express 'an object but not a function'.";
// JSON arguments: declared narrower than the runtime (Alternatives considered
// section 9).
const JSON_STRINGIFY =
  "A JSON argument goes through `JSON.stringify` before it's deserialized, " +
  "so any value with the same JSON as a declared one is accepted (a Date " +
  "becomes its ISO string; a typed array, ArrayBuffer, Error, or Promise an " +
  "object; a function or symbol `undefined`).";

// JSON can't represent NaN (the non-finite floats decision).
const JSON_NAN =
  "JSON can't represent NaN: serde_json writes it as `null`, so a JSON " +
  "float argument rejects NaN and a returned NaN arrives as `null`, while " +
  "both are declared `number`.";

const EXCEPTIONS = [
  ...["conformArgHandleObject", "conformArgRootObject"].map((name) => ({
    name,
    sample: "() => {}",
    reason: OBJECT_ADMITS_FUNCTIONS,
  })),
  ...[
    ["conformArgJsonMap", "Uint8Array"],
    ["conformArgJsonMap", "Float64Array"],
    ["conformArgJsonMap", "DataView"],
    ["conformArgJsonMap", "ArrayBuffer"],
    ["conformArgJsonMap", "Error"],
    ["conformArgJsonMap", "Promise"],
    ["conformArgJsonOptionF64", "() => {}"],
    ["conformArgJsonOptionF64", "symbol"],
    ["conformArgJsonString", "Date"],
    ["conformArgJsonUnit", "NaN"],
    ["conformArgJsonUnit", "undefined"],
    ["conformArgJsonUnit", "() => {}"],
    ["conformArgJsonUnit", "symbol"],
    ["conformArgJsonUnit", OMITTED],
  ].map(([name, sample]) => ({ name, sample, reason: JSON_STRINGIFY })),
  { name: "conformArgJsonF64", sample: "NaN", reason: JSON_NAN },
  { name: "conformRetJsonF64", sample: "null", reason: JSON_NAN },
];

// The declared parameter or return type of each conformance export.
function declaredTypes(declarations) {
  const args = new Map();
  const rets = new Map();
  for (const line of declarations.split("\n")) {
    let m = line.match(
      /^export declare function (conformArg\w+)\(\w+(\??): (.*)\): boolean;$/
    );
    if (m) {
      const [, name, optional, type] = m;
      args.set(name, { type, optional: optional === "?" });
      continue;
    }
    m = line.match(
      /^export declare function (conformRet\w+)\(i: number\): (.*);$/
    );
    if (m) {
      rets.set(m[1], m[2]);
    }
  }
  return { args, rets };
}

// A TypeScript expression for a value an export returned, or `null` if it
// can't be written as one.
function toTs(v) {
  if (v === undefined) return "undefined";
  if (v === null) return "null";
  switch (typeof v) {
    case "boolean":
      return String(v);
    case "number":
      if (Number.isNaN(v)) return "NaN";
      if (v === Infinity) return "Infinity";
      if (v === -Infinity) return "-Infinity";
      return JSON.stringify(v);
    case "bigint":
      return `${v}n`;
    case "string":
      return JSON.stringify(v);
    case "function":
      return "(() => {})";
  }
  if (Buffer.isBuffer(v)) return `Buffer.from(${JSON.stringify([...v])})`;
  if (ArrayBuffer.isView(v) && !(v instanceof DataView)) {
    const items = [...v].map((x) => (typeof x === "bigint" ? `${x}n` : x));
    return `new ${v.constructor.name}([${items.join(", ")}])`;
  }
  if (v instanceof ArrayBuffer) return `new ArrayBuffer(${v.byteLength})`;
  if (v instanceof Date) return `new Date(${v.getTime()})`;
  if (v instanceof Error) return `new Error(${JSON.stringify(v.message)})`;
  if (v instanceof Promise) return "Promise.resolve()";
  if (Array.isArray(v)) {
    const items = v.map(toTs);
    return items.includes(null) ? null : `[${items.join(", ")}]`;
  }
  const proto = Object.getPrototypeOf(v);
  if (proto === Object.prototype) {
    const entries = Object.entries(v).map(([k, x]) => [k, toTs(x)]);
    if (entries.some(([, x]) => x === null)) return null;
    return `{ ${entries
      .map(([k, x]) => `${JSON.stringify(k)}: ${x}`)
      .join(", ")} }`;
  }
  return null;
}

// Which of the given `[type, expression]` checks TypeScript accepts.
function typecheck(checks) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "neon-conformance-"));
  try {
    const lines = checks.map(
      ([type, expr], i) => `const __check${i}: ${type} = ${expr};`
    );
    // One check per line, after a one-line header, so line `n + 2` is check `n`.
    fs.writeFileSync(
      path.join(dir, "checks.ts"),
      `/// <reference types="node" />\n${lines.join("\n")}\n`
    );
    const typeRoots = path.dirname(
      path.dirname(require.resolve("@types/node/package.json"))
    );
    fs.writeFileSync(
      path.join(dir, "tsconfig.json"),
      JSON.stringify({
        compilerOptions: {
          strict: true,
          noEmit: true,
          target: "es2020",
          module: "commonjs",
          types: [],
          typeRoots: [typeRoots],
        },
        files: ["checks.ts"],
      })
    );
    const tsc = require.resolve("typescript/bin/tsc");
    let output = "";
    try {
      execFileSync(process.execPath, [tsc, "-p", dir], { encoding: "utf8" });
    } catch (e) {
      output = `${e.stdout}${e.stderr}`;
    }
    const failing = new Set();
    for (const m of output.matchAll(/checks\.ts\((\d+),\d+\): error/g)) {
      failing.add(Number(m[1]) - 2);
    }
    if (failing.size === 0 && output.trim() !== "") {
      throw new Error(`tsc failed unexpectedly:\n${output}`);
    }
    return checks.map((_, i) => !failing.has(i));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function accepts(fn, args) {
  try {
    fn(...args);
    return true;
  } catch {
    return false;
  }
}

// Every difference between the declarations and the runtime.
function differences() {
  const { args, rets } = declaredTypes(addon[Symbol.for("neon:types")]);
  assert.ok(args.size > 0 && rets.size > 0, "Expected conformance exports");

  const cases = [];
  const checks = [];

  for (const [name, { type, optional }] of args) {
    const declared = optional ? `${type} | undefined` : type;
    for (const [label, value, expr] of SAMPLES) {
      cases.push({
        kind: "argument",
        name,
        type: declared,
        sample: label,
        runtime: accepts(addon[name], [value()]),
      });
      checks.push([declared, expr]);
    }
    cases.push({
      kind: "argument",
      name,
      type,
      sample: OMITTED,
      runtime: accepts(addon[name], []),
      // Not a TypeScript expression: decided by whether the parameter is optional.
      typescript: optional,
    });
  }

  const variants = new Map(addon.conformRetVariants());
  for (const [name, type] of rets) {
    assert.ok(variants.has(name), `No variant count for ${name}`);
    for (let i = 0; i < variants.get(name); i++) {
      const value = addon[name](i);
      const expr = toTs(value);
      assert.ok(expr !== null, `Can't write ${name}(${i}) as TypeScript`);
      cases.push({ kind: "return", name, type, sample: expr });
      checks.push([type, expr]);
    }
  }

  const results = typecheck(checks);
  let next = 0;
  for (const c of cases) {
    if (c.typescript === undefined) {
      c.typescript = results[next++];
    }
  }

  return cases.filter((c) =>
    c.kind === "argument" ? c.runtime !== c.typescript : !c.typescript
  );
}

function describeCase(c) {
  if (c.kind === "return") {
    return `${c.name}: returned ${c.sample}, not assignable to ${c.type}`;
  }
  return c.runtime
    ? `${c.name}: runtime accepts ${c.sample}, but ${c.type} doesn't allow it`
    : `${c.name}: ${c.type} allows ${c.sample}, but the runtime rejects it`;
}

describe("TypeScript conformance", function () {
  this.timeout(120000);

  // The checks depend on the TypeScript version: before 5.9, for example,
  // TypeScript compared `ArrayBuffer` structurally, so typed arrays were
  // assignable to it. The expectations here are for the version this repo
  // pins in its lockfile.
  before(() => {
    const { version } = require("typescript");
    const [major, minor] = version.split(".").map(Number);
    assert.ok(
      major > 5 || (major === 5 && minor >= 9),
      `TypeScript conformance expects TypeScript 5.9 or later, found ${version}; run \`npm ci\``
    );
  });

  it("declarations match runtime behavior, except where documented", () => {
    const found = differences();
    const key = (c) => `${c.name} ${c.sample}`;
    const documented = new Map(EXCEPTIONS.map((e) => [key(e), e]));

    const undocumented = found.filter((c) => !documented.has(key(c)));
    const stale = EXCEPTIONS.filter(
      (e) => !found.some((c) => key(c) === key(e))
    );

    assert.deepStrictEqual(
      { undocumented: undocumented.map(describeCase), stale: stale.map(key) },
      { undocumented: [], stale: [] },
      "Declarations and runtime disagree (or EXCEPTIONS is out of date)"
    );
  });
});
