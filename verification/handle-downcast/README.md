# Local identity across a handle downcast

An addon can downcast an ancestor's handle while a child scope is open, then use the result after the child closes. Why is that safe? For the 25 single-local value implementations in Neon with `napi-latest`, a successful `Handle::downcast` retains exactly the input `napi_value`. The public return type carries the input handle's lifetime. At any instant during that lifetime, membership of the input pointer in the host's set of live locals implies membership of the output pointer. The theorem also checks that a negative type test returns an error. [Verus postcondition](contracts.rs) · [Scoped handle theorem](../scoped-handles/README.md)

## Run the proof

Install Rust 1.100.0 and put the `verus` executable from release `0.2026.11.29.f823b28` on your path. From the repository root, run the following command. CI uses the Linux release and its bundled Z3 4.16.0. [Verus release](https://github.com/verus-lang/verus/releases/tag/release/0.2026.11.29.f823b28)

```sh
verification/handle-downcast/check.sh
```

The script lists the concrete types before running Verus. They include all ten typed-array element types, buffers, and the primitive and object wrappers. Both the input and output must belong to this group. `JsBox<T>` has a custom downcast and stores a native payload pointer alongside the local. Its payload and finalization require a separate argument. [Value implementations](../../crates/neon/src/types_impl) · [Box representation](../../crates/neon/src/types_impl/boxed.rs)

## What Verus checks

The runner asks the pinned Rust compiler to expand the Neon crate, including the typed-array macro. A Rust program selects the public and default downcast methods, `Handle::new_internal`, and each wrapper's `from_local`, `into_inner`, and `to_local`. It adds contracts to those executable bodies and checks them together in a standalone Verus crate. The representation check counts every field. Each covered wrapper must have one raw local and may also carry `PhantomData`. A new stored field or custom downcast requires review. [Source selection](src/main.rs) · [Downcast implementation](../../crates/neon/src/types_impl/private.rs)

For a negative control, change the `from_local` in `impl_typed_array!` to construct `Self(std::ptr::null_mut(), PhantomData)` in a scratch checkout. Rust accepts the constructor. Verus rejects the inherited requirement that its stored pointer equal the supplied local. [Typed-array constructor](../../crates/neon/src/types_impl/buffer/types.rs)

## Trusted boundary

- **Rust layout.** Verus has no specification for the reference transmute in `Handle::deref`. Its sole trusted method contract says the borrowed wrapper exposes the handle's stored local. The source selector checks the transmute operand, the transparent representations, and the result lifetime on the public method. Rust's layout and reference rules justify this conversion. [Handle implementation](../../crates/neon/src/handle/mod.rs) · [Transparent representation](https://doc.rust-lang.org/reference/type-layout.html#the-transparent-representation)
- **Node-API.** The type check supplies an arbitrary Boolean. For a typed result, a positive answer must classify the value correctly. For liveness, the input must already be valid for its brand, and the query must preserve its owning scope and its live locals. The result on success preserves pointer identity for every possible environment pointer. [Node-API handle scopes](https://nodejs.org/api/n-api.html#making-handle-lifespan-shorter-than-that-of-the-native-method)
- **Source correspondence.** The selector and the mapping of names from Neon into the proof crate are reviewed code. The proof splits the internal value trait into its representation and cast operations. It supplies a context containing an environment and the type-test result. Verus checks the selected Rust bodies under those bindings. The Rust compiler, Verus, its standard specifications, and Z3 form the toolchain boundary. [Proof contracts](contracts.rs) · [Verus trusted components](https://verus-lang.github.io/verus/guide/tcb.html)
