//! Probe-ladder tests for the ts-rs provider (rung 2 of the JSON probe).
//!
//! Rung 2 lets a JSON payload type that only implements `ts_rs::TS` resolve
//! through ts-rs instead of degrading to `"unknown"`. These tests exercise the
//! probes directly, with the same calls the macros emit
//! (`(&ProviderProbe).neon_ts_provider()`, then `(&probe).neon_ts_type_of()`),
//! with `use neon_ts_rs::UseTsRs as _;` in scope so the ts-rs provider is
//! selected.

// The `(&probe)` borrow mirrors the macro-emitted call shape; it's what makes
// the fallback rung reachable, even where it's redundant for a given type.
#![allow(clippy::needless_borrow)]

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::marker::PhantomData;

use neon_ts_rs::{TsRs, UseTsRs as _};
use neon_typescript::{ProvidedJson as _, ProviderProbe, TsJson, TsJsonFallback as _, TsJsonProbe};

/// The probe for `T` at an export whose provider is `provider`.
fn probe_for<T: ?Sized, P>(_provider: PhantomData<P>) -> TsJsonProbe<T, P> {
    TsJsonProbe::new()
}

// A ts-rs-only type: implements `ts_rs::TS` but NOT `neon_typescript::TsJson`.
// It must resolve via rung 2 (through ts-rs), not fall to `"unknown"`.
#[derive(serde::Serialize, serde::Deserialize, ts_rs::TS)]
struct TsRsOnly {
    field: String,
}

// A type implementing *both* `TsJson` and `ts_rs::TS`, rendered differently by
// each, so the result shows which rung won.
#[derive(serde::Serialize, serde::Deserialize, ts_rs::TS)]
struct Both {
    field: String,
}

impl TsJson for Both {
    fn ts_json() -> Cow<'static, str> {
        "BothFromRung1".into()
    }
}

// Neither trait: falls through to rung 3.
struct Neither;

#[test]
fn the_import_selects_the_ts_rs_provider() {
    let provider: PhantomData<TsRs> = (&ProviderProbe).neon_ts_provider();
    let probe = probe_for::<TsRsOnly, _>(provider);
    assert_eq!((&probe).neon_ts_type_of(), "TsRsOnly");
}

#[test]
fn rung2_resolves_ts_rs_type_through_ts_rs() {
    let probe = probe_for::<TsRsOnly, TsRs>(PhantomData);
    // ts-rs renders the type by its name.
    assert_eq!((&probe).neon_ts_type_of(), "TsRsOnly");

    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    (&probe).neon_ts_collect_of(&mut decls);
    // The referenced declaration must not vanish.
    assert!(
        decls.contains_key("TsRsOnly"),
        "expected TsRsOnly decl, got: {decls:?}"
    );
}

#[test]
fn rung1_outranks_rung2() {
    // `Both` implements both traits; rung 1 (inherent) must win over rung 2.
    let probe = probe_for::<Both, TsRs>(PhantomData);
    assert_eq!((&probe).neon_ts_type_of(), "BothFromRung1");

    // Same for a std type both crates describe: `TsJson` renders `string[]`,
    // while ts-rs would render `Array<string>`.
    let probe = probe_for::<Vec<String>, TsRs>(PhantomData);
    assert_eq!((&probe).neon_ts_type_of(), "string[]");
}

#[test]
fn rung3_falls_back_to_unknown() {
    let probe = probe_for::<Neither, TsRs>(PhantomData);
    assert_eq!((&probe).neon_ts_type_of(), "unknown");
}
