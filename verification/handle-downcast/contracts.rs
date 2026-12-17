// Compiled together with the Rust items selected from Neon by src/main.rs.
use std::{marker::PhantomData, mem, ops::Deref};
use vstd::prelude::*;

verus! {
    pub struct Env(pub napi::Env);
    pub struct Cx { pub env: Env, pub type_matches: bool }
    impl Copy for Env {}
    impl Clone for Env { fn clone(&self) -> Self { *self } }
    impl Cx { fn env(&self) -> Env { self.env } }
    pub trait Context<'cx> {
        spec fn type_matches(&self) -> bool;
        fn cx_mut(&mut self) -> (out: &mut Cx)
            ensures out.type_matches == old(self).type_matches();
    }
    impl<'cx> Context<'cx> for Cx {
        open spec fn type_matches(&self) -> bool { self.type_matches }
        fn cx_mut(&mut self) -> &mut Cx { self }
    }

    pub trait Binary: Copy {}

    pub unsafe trait TransparentNoCopyWrapper: Sized {
        type Inner: Copy;
        spec fn packed(&self) -> Self::Inner;
        fn into_inner(self) -> (out: Self::Inner)
            ensures out == self.packed();
    }

    // Specialize to wrappers whose entire runtime representation is a Local.
    pub trait Value: TransparentNoCopyWrapper<Inner = raw::Local> + 'static {
        fn to_local(&self) -> (out: raw::Local)
            ensures out == self.packed();
        unsafe fn from_local(env: Env, local: raw::Local) -> (out: Self)
            ensures out.packed() == local;
    }

    pub trait Cast: Value {
        fn is_typeof<Other: Value>(cx: &mut Cx, _other: &Other) -> (out: bool)
            ensures out == old(cx).type_matches
        { cx.type_matches }

        DEFAULT_DOWNCAST
    }

    impl<'a, V: Value> Handle<'a, V> {
        pub closed spec fn local(&self) -> raw::Local {
            let Handle { value, phantom } = *self;
            let _: PhantomData<&'a V> = phantom;
            value
        }
    }

    pub open spec fn checked_cast<F: Value, T: Value>(
        input: &Handle<F>, result: Option<Handle<T>>, type_matches: bool,
    ) -> bool {
        match result {
            Some(h) => type_matches && h.local() == input.local(),
            None => !type_matches,
        }
    }

    // Instantiate live with the host's live locals at any instant during
    // the lifetime carried by the input handle.
    pub open spec fn cast_result<F: Value, T: Value>(
        input: &Handle<F>, result: DowncastResult<F, T>, type_matches: bool,
    ) -> bool {
        match result {
            Ok(h) => type_matches && h.local() == input.local()
                && forall|live: Set<raw::Local>|
                    #[trigger] live.contains(input.local()) ==> live.contains(h.local()),
            Err(_) => !type_matches,
        }
    }
}
