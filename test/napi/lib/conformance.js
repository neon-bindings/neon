// TypeScript conformance: checks that Neon's generated declarations match
// runtime behavior, for every TypeScript shape Neon itself owns (each bare
// conversion and each built-in JSON shape). The fixtures are in
// `src/js/conformance.rs`.
//
// The rule being checked is the one in `doc/typescript/00-typescript.md`
// ("How we check the design"):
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
// the same call type-checks. For every return export, it renders each
// returned value as a TypeScript expression and asks whether it's assignable
// to the export's return type. An echo export (for a `Handle` or `Root`,
// which can be returned as it came in) returns its argument, so it's checked
// both ways: as an argument, and every sample it accepts against its return
// type. All the TypeScript questions go into one file
// that imports the generated declarations, as a consumer would, so `tsc` runs
// once and the declarations are checked in context (a class that shadowed a
// global type would show up here).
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

// Every typed-array kind.
const TYPED_ARRAYS = [
  "Int8Array",
  "Uint8Array",
  "Uint8ClampedArray",
  "Int16Array",
  "Uint16Array",
  "Int32Array",
  "Uint32Array",
  "Float32Array",
  "Float64Array",
  "BigInt64Array",
  "BigUint64Array",
];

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
  ['{ Ok: 1, Err: "e" }', () => ({ Ok: 1, Err: "e" }), '{ Ok: 1, Err: "e" }'],
  ["() => {}", () => () => {}, "(() => {})"],
  ["[]", () => [], "[]"],
  ["[1]", () => [1], "[1]"],
  ['[1, "s"]', () => [1, "s"], '[1, "s"]'],
  ['[1, "s", true]', () => [1, "s", true], '[1, "s", true]'],
  // TypeScript types a frozen array `readonly number[]`.
  [
    "Object.freeze([1, 2])",
    () => Object.freeze([1, 2]),
    "Object.freeze([1, 2])",
  ],
  // Every typed-array kind, so each typed-array row has a value it accepts.
  ...TYPED_ARRAYS.map((kind) => [
    kind,
    () => new globalThis[kind](1),
    `new ${kind}(1)`,
  ]),
  ["Buffer", () => Buffer.from("x"), 'Buffer.from("x")'],
  [
    "DataView",
    () => new DataView(new ArrayBuffer(1)),
    "new DataView(new ArrayBuffer(1))",
  ],
  ["ArrayBuffer", () => new ArrayBuffer(1), "new ArrayBuffer(1)"],
  // Structurally like an `ArrayBufferView`, but not a view.
  [
    "view look-alike",
    () => ({ buffer: new ArrayBuffer(1), byteOffset: 0, byteLength: 1 }),
    "{ buffer: new ArrayBuffer(1), byteOffset: 0, byteLength: 1 }",
  ],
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
// explained in `doc/typescript/05-conversion-reference.md`.

// Declared wider than the runtime, because TypeScript can't express the
// exact set of values.
const OBJECT_ADMITS_FUNCTIONS =
  "TypeScript's `object` includes functions, which Neon's object downcast " +
  "rejects; TypeScript can't express 'an object but not a function'.";
// JSON arguments: declared narrower than the runtime (`06-decisions.md`,
// Alternatives considered section 9).
const JSON_STRINGIFY =
  "A JSON argument goes through `JSON.stringify` before it's deserialized, " +
  "so any value with the same JSON as a declared one is accepted (a Date " +
  "becomes its ISO string; a typed array, ArrayBuffer, Error, or Promise an " +
  "object; a function or symbol `undefined`).";

// A JSON shape describes both directions, so its arrays are `T[]`.
const JSON_MUTABLE_ARRAYS =
  "A JSON shape serves both directions, so its arrays are declared `T[]`, " +
  "which a readonly array isn't assignable to, though the runtime only " +
  "serializes it (doc/typescript/06-decisions.md, Alternatives considered " +
  "section 9).";

// Readonly is a compile-time promise about mutation.
const HANDLE_MAY_MUTATE =
  "A `Handle<JsArray>` is the caller's own array, which Rust may mutate, so " +
  "it's declared `unknown[]` (TypeScript's way of saying a function may " +
  "mutate an array), which a readonly array isn't assignable to. Taking " +
  "`Array<T>` instead promises not to mutate it (`readonly T[]`).";

// TypeScript has no integer or range types.
const JSON_INTEGER =
  "TypeScript has no integer or range types: serde_json rejects a JSON " +
  "integer argument that's fractional, negative (for an unsigned type), out " +
  "of the type's range, or NaN (which arrives as `null`), while it's " +
  "declared `number`.";

// JSON can't represent NaN (the non-finite floats decision).
const JSON_NAN =
  "JSON can't represent NaN: serde_json writes it as `null`, so a JSON " +
  "float argument rejects NaN and a returned NaN arrives as `null`, while " +
  "both are declared `number`.";

const EXCEPTIONS = [
  ...["conformEchoHandleObject", "conformEchoRootObject"].map((name) => ({
    name,
    sample: "() => {}",
    reason: OBJECT_ADMITS_FUNCTIONS,
  })),
  ...[
    // A typed array (other than a BigInt one, which `JSON.stringify` rejects),
    // DataView, ArrayBuffer, Error, or Promise becomes an object of numbers
    // (or an empty one).
    ...["conformArgJsonMap", "conformArgJsonBtreeMap"].flatMap((name) =>
      [
        ...TYPED_ARRAYS.filter((kind) => !kind.startsWith("Big")),
        "DataView",
        "ArrayBuffer",
        "Error",
        "Promise",
      ].map((sample) => [name, sample])
    ),
    // A function or symbol becomes `undefined`, which an `Option` reads as
    // `None`, however it's spelled.
    ...[
      "conformArgJsonOptionF64",
      "conformArgJsonMaybeAlias",
      "conformArgJsonOptionAlias",
    ].flatMap((name) => [
      [name, "() => {}"],
      [name, "symbol"],
    ]),
    // A Date becomes its ISO string.
    ...[
      "conformArgJsonString",
      "conformArgJsonBoxStr",
      "conformArgJsonArcStr",
    ].map((name) => [name, "Date"]),
    ["conformArgJsonUnit", "NaN"],
    ["conformArgJsonUnit", "undefined"],
    ["conformArgJsonUnit", "() => {}"],
    ["conformArgJsonUnit", "symbol"],
    ["conformArgJsonUnit", OMITTED],
  ].map(([name, sample]) => ({ name, sample, reason: JSON_STRINGIFY })),
  ...[
    ["conformArgJsonI8", ["1.5", "2 ** 32", "NaN"]],
    ["conformArgJsonU8", ["1.5", "-1", "2 ** 32", "NaN"]],
    ["conformArgJsonI32", ["1.5", "2 ** 32", "NaN"]],
    ["conformArgJsonU32", ["1.5", "-1", "2 ** 32", "NaN"]],
    ["conformArgJsonI64", ["1.5", "NaN"]],
    ["conformArgJsonU64", ["1.5", "-1", "NaN"]],
  ].flatMap(([name, samples]) =>
    samples.map((sample) => ({ name, sample, reason: JSON_INTEGER }))
  ),
  // JSON floats, including through serde's transparent wrappers.
  ...[
    "conformArgJsonF64",
    "conformArgJsonF32",
    "conformArgJsonBox",
    "conformArgJsonArc",
    "conformArgJsonRc",
    "conformArgJsonRefCell",
  ].map((name) => ({ name, sample: "NaN", reason: JSON_NAN })),
  ...[
    "conformArgJsonVecF64",
    "conformArgJsonBoxSlice",
    "conformArgJsonVecAlias",
    "conformArgJsonOptionVecAlias",
  ].map((name) => ({
    name,
    sample: "Object.freeze([1, 2])",
    reason: JSON_MUTABLE_ARRAYS,
  })),
  ...["Object.freeze([1, 2])", "returned Object.freeze([1, 2])"].map(
    (sample) => ({
      name: "conformEchoHandleArray",
      sample,
      reason: HANDLE_MAY_MUTATE,
    })
  ),
  ...["conformRetJsonF64", "conformRetJsonF32"].map((name) => ({
    name,
    sample: "null",
    reason: JSON_NAN,
  })),
];

// The declared parameter or return type of each conformance export.
function declaredTypes(declarations) {
  const args = new Map();
  const rets = new Map();
  for (const line of declarations.split("\n")) {
    let m = line.match(
      /^export declare function (conform(?:Arg|Echo)\w+)\(\w+(\??): (.*?)\): (.*);$/
    );
    if (m) {
      const [, name, optional, type, ret] = m;
      args.set(name, { type, optional: optional === "?" });
      if (name.startsWith("conformEcho")) {
        rets.set(name, ret);
      }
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

// Which of the given TypeScript statements type-check, each against the
// generated declarations, imported as `addon`.
function typecheck(declarations, statements) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "neon-conformance-"));
  try {
    fs.writeFileSync(path.join(dir, "index.d.ts"), declarations);
    // One statement per line, after a two-line header, so line `n + 3` is
    // statement `n`.
    fs.writeFileSync(
      path.join(dir, "checks.ts"),
      [
        '/// <reference types="node" />',
        'import * as addon from "./index";',
        ...statements,
        "",
      ].join("\n")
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
    for (const line of output.split("\n")) {
      if (line.trim() === "") continue;
      const m = line.match(/(?:^|[\\/])checks\.ts\((\d+),\d+\): error/);
      if (m && Number(m[1]) >= 3) {
        failing.add(Number(m[1]) - 3);
      } else if (!/^\s/.test(line)) {
        // An error in the declarations themselves, or in the header.
        throw new Error(`tsc failed unexpectedly:\n${output}`);
      }
    }
    return statements.map((_, i) => !failing.has(i));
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
  const declarations = addon[Symbol.for("neon:types")];
  const { args, rets } = declaredTypes(declarations);

  // Every conformance export must have been recognized, or its row would be
  // silently skipped.
  for (const name of Object.keys(addon)) {
    if (/^conform(Arg|Echo)/.test(name)) {
      assert.ok(args.has(name), `Unrecognized declaration for ${name}`);
    } else if (/^conformRet/.test(name) && name !== "conformRetVariants") {
      assert.ok(rets.has(name), `Unrecognized declaration for ${name}`);
    }
  }

  const cases = [];
  const statements = [];

  for (const [name, { type, optional }] of args) {
    const param = `x${optional ? "?" : ""}: ${type}`;
    for (const [label, value, expr] of [...SAMPLES, [OMITTED, null, null]]) {
      const runtime = accepts(addon[name], value ? [value()] : []);
      cases.push({ kind: "argument", name, param, sample: label, runtime });
      statements.push(`addon.${name}(${expr ?? ""});`);
      // An echo export returns what it accepted (an omitted argument as
      // `undefined`).
      if (runtime && name.startsWith("conformEcho")) {
        cases.push({
          kind: "echo",
          name,
          type: rets.get(name),
          sample: `returned ${label}`,
        });
        statements.push(
          `const __echo${
            statements.length
          }: ReturnType<typeof addon.${name}> = ${expr ?? "undefined"};`
        );
      }
    }
    // A row the runtime never accepts would pass with any declaration, even
    // `never`.
    assert.ok(
      cases.some((c) => c.name === name && c.runtime),
      `${name} accepts none of the samples; add one it accepts`
    );
  }

  const variants = new Map(addon.conformRetVariants());
  for (const [name, type] of rets) {
    if (name.startsWith("conformEcho")) continue;
    assert.ok(variants.has(name), `No variant count for ${name}`);
    for (let i = 0; i < variants.get(name); i++) {
      const value = addon[name](i);
      const expr = toTs(value);
      assert.ok(expr !== null, `Can't write ${name}(${i}) as TypeScript`);
      cases.push({ kind: "return", name, type, sample: expr });
      statements.push(
        `const __check${i}_${name}: ReturnType<typeof addon.${name}> = ${expr};`
      );
    }
  }

  const results = typecheck(declarations, statements);
  cases.forEach((c, i) => {
    c.typescript = results[i];
  });

  return cases.filter((c) =>
    c.kind === "argument" ? c.runtime !== c.typescript : !c.typescript
  );
}

function describeCase(c) {
  if (c.kind === "return") {
    return `${c.name}: returned ${c.sample}, not assignable to ${c.type}`;
  }
  if (c.kind === "echo") {
    return `${c.name}: ${c.sample} as it came in, not assignable to ${c.type}`;
  }
  return c.runtime
    ? `${c.name}(${c.param}): runtime accepts ${c.sample}, but TypeScript doesn't`
    : `${c.name}(${c.param}): TypeScript allows ${c.sample}, but the runtime rejects it`;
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
