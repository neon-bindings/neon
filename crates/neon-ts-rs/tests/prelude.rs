//! `use neon_ts_rs::prelude::*;` alone is enough: it brings in the `TS` and
//! `DTS` derives and selects the ts-rs provider.

// The `(&probe)` borrow mirrors the macro-emitted call shape.
#![allow(clippy::needless_borrow)]

use std::marker::PhantomData;

use neon_ts_rs::prelude::*;
use neon_typescript::{ProvidedJson as _, ProviderProbe, TsJsonProbe};

/// The probe for `T` at an export whose provider is `provider`.
fn probe_for<T: ?Sized, P>(_provider: PhantomData<P>) -> TsJsonProbe<T, P> {
    TsJsonProbe::new()
}

// Only `TS`, from the prelude.
#[derive(serde::Serialize, TS)]
struct OnlyTs {
    field: u32,
}

// Both derives, from the prelude.
#[derive(serde::Serialize, TS, DTS)]
struct Bridged {
    field: u32,
}

#[test]
fn prelude_selects_the_ts_rs_provider() {
    let provider = (&ProviderProbe).neon_ts_provider();
    let probe = probe_for::<OnlyTs, _>(provider);
    assert_eq!((&probe).neon_ts_type_of(), "OnlyTs");
    let probe = probe_for::<Vec<OnlyTs>, _>(provider);
    assert_eq!((&probe).neon_ts_type_of(), "Array<OnlyTs>");
}

#[test]
fn prelude_provides_the_bridge_derive() {
    assert_eq!(<Bridged as neon_typescript::TsJson>::ts_json(), "Bridged");
}
