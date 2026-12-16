---
applyTo: "crates/neon/src/typescript.rs,crates/neon/src/macro_internal/**,crates/neon-macros/src/ts.rs,crates/neon-macros/src/name.rs,crates/neon-macros/src/class/**,crates/neon-macros/src/export/**,crates/neon-typescript/**,crates/neon-ts-rs/**,crates/neon-ts-rs-macros/**,test/napi/lib/conformance.js,test/napi/src/js/conformance.rs,test/napi/lib/typescript.js,test/napi/src/js/typescript.rs,doc/typescript/**"
excludeAgent: "coding-agent"
---

# Reviewing Neon's TypeScript declaration generation

Neon generates `.d.ts` declarations for an addon's exports. The declarations
must describe what happens at runtime. The precise rule is in
`doc/typescript/00-typescript.md` ("How we check the design"):

- A **return type** includes every value the function can produce.
- An **argument type** matches what the runtime accepts. It's wider only where
  TypeScript can't express the exact set or Neon can't know it. It's narrower
  only in three documented cases:
  - JSON arguments, declared with the serialized shape
    (`doc/typescript/06-decisions.md`, Alternatives considered §9);
  - a `Handle<JsArray>`, declared mutable because Rust may mutate it, so it
    rejects readonly arrays (`doc/typescript/05-conversion-reference.md`,
    "Ordinary arrays");
  - receivers (`this`), declared idiomatically, though the runtime also accepts
    a wrapper object for a primitive type, a boxed primitive for an object
    type, and a nullish receiver where it arrives as `globalThis`
    (`doc/typescript/05-conversion-reference.md`, "What Node passes to a
    native function").

## The conformance test

`test/napi/lib/conformance.js` (fixtures in `test/napi/src/js/conformance.rs`)
checks that rule for every TypeScript shape Neon owns: each bare conversion and
each built-in JSON shape. For each conversion and each of a few dozen sample
values (including every typed-array kind), it checks whether the runtime
accepts the value and whether `tsc` allows the call against the generated
declarations, imported as a consumer would. It also checks that every returned
value is assignable to its declared type, and, for a `Handle` or `Root` (an
"echo" row, which returns its argument), that every value it accepts is. It
requires each argument row to accept at least one sample. It fails on any
difference not listed in its `EXCEPTIONS` table, where each entry carries a
documented reason.

## When reviewing

For any suspected divergence between the generated declarations and runtime
behavior (a call TypeScript allows that throws, a valid call TypeScript
rejects, or a returned value that doesn't match its declared type):

1. **If a conformance row covers it and the test passes,** cite the row (the
   export name and sample) instead of raising the concern.
2. **If it's listed in `EXCEPTIONS`,** it's a documented decision. Raise it only
   if the documented reason is wrong.
3. **If no row covers it,** report it as a finding, even at lower confidence,
   with a concrete reproduction (the Rust signature, and the JavaScript call or
   the generated declaration) and the conformance row that would cover it.
   Don't withhold it.

A change that adds a conversion (a new `TsFromJs`, `TsIntoJs`, or `TsJson`
impl) should add conformance rows; flag it if it doesn't.

If, after checking against the conformance test, no concerns about
declarations diverging from runtime behavior remain, say so explicitly in the
review summary.

Out of scope: the fidelity of types described by ts-rs (that's ts-rs's
responsibility), and positions declared `unknown` because Neon has no type for
them.
