use std::ffi::c_void;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct Env__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_env`](https://nodejs.org/api/n-api.html#napi_env)
pub type Env = *mut Env__;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct Value__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_value`](https://nodejs.org/api/n-api.html#napi_value)
pub type Value = *mut Value__;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct CallbackInfo__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_callback_info`](https://nodejs.org/api/n-api.html#napi_callback_info)
pub type CallbackInfo = *mut CallbackInfo__;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct EscapableHandleScope__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_escapable_handle_scope`](https://nodejs.org/api/n-api.html#napi_escapable_handle_scope)
pub type EscapableHandleScope = *mut EscapableHandleScope__;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct HandleScope__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_handle_scope`](https://nodejs.org/api/n-api.html#napi_handle_scope)
pub type HandleScope = *mut HandleScope__;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct Ref__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_ref`](https://nodejs.org/api/n-api.html#napi_ref)
pub type Ref = *mut Ref__;

#[cfg(feature = "napi-4")]
#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct ThreadsafeFunction__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-4")))]
#[cfg(feature = "napi-4")]
/// [`napi_threadsafe_function`](https://nodejs.org/api/n-api.html#napi_threadsafe_function)
pub type ThreadsafeFunction = *mut ThreadsafeFunction__;

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_callback`](https://nodejs.org/api/n-api.html#napi_callback)
pub type Callback = Option<unsafe extern "C" fn(env: Env, info: CallbackInfo) -> Value>;

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_finalize`](https://nodejs.org/api/n-api.html#napi_finalize)
pub type Finalize =
    Option<unsafe extern "C" fn(env: Env, finalize_data: *mut c_void, finalize_hint: *mut c_void)>;

#[cfg_attr(docsrs, doc(cfg(feature = "napi-4")))]
#[cfg(feature = "napi-4")]
/// [`napi_threadsafe_function_call_js`](https://nodejs.org/api/n-api.html#napi_threadsafe_function_call_js)
pub type ThreadsafeFunctionCallJs = Option<
    unsafe extern "C" fn(env: Env, js_callback: Value, context: *mut c_void, data: *mut c_void),
>;

#[repr(transparent)]
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_status`](https://nodejs.org/api/n-api.html#napi_status)
///
/// Node-API may return a status that is not one of the associated constants.
pub struct Status(u32);

#[allow(dead_code)]
impl Status {
    pub const OK: Self = Self(0);
    pub const INVALID_ARG: Self = Self(1);
    pub const OBJECT_EXPECTED: Self = Self(2);
    pub const STRING_EXPECTED: Self = Self(3);
    pub const NAME_EXPECTED: Self = Self(4);
    pub const FUNCTION_EXPECTED: Self = Self(5);
    pub const NUMBER_EXPECTED: Self = Self(6);
    pub const BOOLEAN_EXPECTED: Self = Self(7);
    pub const ARRAY_EXPECTED: Self = Self(8);
    pub const GENERIC_FAILURE: Self = Self(9);
    pub const PENDING_EXCEPTION: Self = Self(10);
    pub const CANCELLED: Self = Self(11);
    pub const ESCAPE_CALLED_TWICE: Self = Self(12);
    pub const HANDLE_SCOPE_MISMATCH: Self = Self(13);
    pub const CALLBACK_SCOPE_MISMATCH: Self = Self(14);
    pub const QUEUE_FULL: Self = Self(15);
    pub const CLOSING: Self = Self(16);
    pub const BIGINT_EXPECTED: Self = Self(17);
    pub const DATE_EXPECTED: Self = Self(18);
    pub const ARRAYBUFFER_EXPECTED: Self = Self(19);
    pub const DETACHABLE_ARRAYBUFFER_EXPECTED: Self = Self(20);
    pub const WOULD_DEADLOCK: Self = Self(21);
    pub const NO_EXTERNAL_BUFFERS_ALLOWED: Self = Self(22);
    pub const CANNOT_RUN_JS: Self = Self(23);
}

// `Status` was previously an `enum`. These aliases keep the variant names
// working as paths and patterns.
#[doc(hidden)]
#[allow(dead_code, non_upper_case_globals)]
impl Status {
    #[deprecated(since = "1.2.0", note = "Use `Status::OK` instead.")]
    pub const Ok: Self = Self::OK;
    #[deprecated(since = "1.2.0", note = "Use `Status::INVALID_ARG` instead.")]
    pub const InvalidArg: Self = Self::INVALID_ARG;
    #[deprecated(since = "1.2.0", note = "Use `Status::OBJECT_EXPECTED` instead.")]
    pub const ObjectExpected: Self = Self::OBJECT_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::STRING_EXPECTED` instead.")]
    pub const StringExpected: Self = Self::STRING_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::NAME_EXPECTED` instead.")]
    pub const NameExpected: Self = Self::NAME_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::FUNCTION_EXPECTED` instead.")]
    pub const FunctionExpected: Self = Self::FUNCTION_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::NUMBER_EXPECTED` instead.")]
    pub const NumberExpected: Self = Self::NUMBER_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::BOOLEAN_EXPECTED` instead.")]
    pub const BooleanExpected: Self = Self::BOOLEAN_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::ARRAY_EXPECTED` instead.")]
    pub const ArrayExpected: Self = Self::ARRAY_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::GENERIC_FAILURE` instead.")]
    pub const GenericFailure: Self = Self::GENERIC_FAILURE;
    #[deprecated(since = "1.2.0", note = "Use `Status::PENDING_EXCEPTION` instead.")]
    pub const PendingException: Self = Self::PENDING_EXCEPTION;
    #[deprecated(since = "1.2.0", note = "Use `Status::CANCELLED` instead.")]
    pub const Cancelled: Self = Self::CANCELLED;
    #[deprecated(since = "1.2.0", note = "Use `Status::ESCAPE_CALLED_TWICE` instead.")]
    pub const EscapeCalledTwice: Self = Self::ESCAPE_CALLED_TWICE;
    #[deprecated(since = "1.2.0", note = "Use `Status::HANDLE_SCOPE_MISMATCH` instead.")]
    pub const HandleScopeMismatch: Self = Self::HANDLE_SCOPE_MISMATCH;
    #[deprecated(
        since = "1.2.0",
        note = "Use `Status::CALLBACK_SCOPE_MISMATCH` instead."
    )]
    pub const CallbackScopeMismatch: Self = Self::CALLBACK_SCOPE_MISMATCH;
    #[deprecated(since = "1.2.0", note = "Use `Status::QUEUE_FULL` instead.")]
    pub const QueueFull: Self = Self::QUEUE_FULL;
    #[deprecated(since = "1.2.0", note = "Use `Status::CLOSING` instead.")]
    pub const Closing: Self = Self::CLOSING;
    #[deprecated(since = "1.2.0", note = "Use `Status::BIGINT_EXPECTED` instead.")]
    pub const BigintExpected: Self = Self::BIGINT_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::DATE_EXPECTED` instead.")]
    pub const DateExpected: Self = Self::DATE_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::ARRAYBUFFER_EXPECTED` instead.")]
    pub const ArraybufferExpected: Self = Self::ARRAYBUFFER_EXPECTED;
    #[deprecated(
        since = "1.2.0",
        note = "Use `Status::DETACHABLE_ARRAYBUFFER_EXPECTED` instead."
    )]
    pub const DetachableArraybufferExpected: Self = Self::DETACHABLE_ARRAYBUFFER_EXPECTED;
    #[deprecated(since = "1.2.0", note = "Use `Status::WOULD_DEADLOCK` instead.")]
    pub const WouldDeadlock: Self = Self::WOULD_DEADLOCK;
}

// Known statuses are formatted as they were when `Status` was an `enum`
impl std::fmt::Debug for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match *self {
            Self::OK => "Ok",
            Self::INVALID_ARG => "InvalidArg",
            Self::OBJECT_EXPECTED => "ObjectExpected",
            Self::STRING_EXPECTED => "StringExpected",
            Self::NAME_EXPECTED => "NameExpected",
            Self::FUNCTION_EXPECTED => "FunctionExpected",
            Self::NUMBER_EXPECTED => "NumberExpected",
            Self::BOOLEAN_EXPECTED => "BooleanExpected",
            Self::ARRAY_EXPECTED => "ArrayExpected",
            Self::GENERIC_FAILURE => "GenericFailure",
            Self::PENDING_EXCEPTION => "PendingException",
            Self::CANCELLED => "Cancelled",
            Self::ESCAPE_CALLED_TWICE => "EscapeCalledTwice",
            Self::HANDLE_SCOPE_MISMATCH => "HandleScopeMismatch",
            Self::CALLBACK_SCOPE_MISMATCH => "CallbackScopeMismatch",
            Self::QUEUE_FULL => "QueueFull",
            Self::CLOSING => "Closing",
            Self::BIGINT_EXPECTED => "BigintExpected",
            Self::DATE_EXPECTED => "DateExpected",
            Self::ARRAYBUFFER_EXPECTED => "ArraybufferExpected",
            Self::DETACHABLE_ARRAYBUFFER_EXPECTED => "DetachableArraybufferExpected",
            Self::WOULD_DEADLOCK => "WouldDeadlock",
            Self::NO_EXTERNAL_BUFFERS_ALLOWED => "NoExternalBuffersAllowed",
            Self::CANNOT_RUN_JS => "CannotRunJs",
            Self(status) => return f.debug_tuple("Status").field(&status).finish(),
        };

        f.write_str(name)
    }
}

#[allow(dead_code)]
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(docsrs, doc(cfg(feature = "napi-6")))]
/// [`napi_valuetype`](https://nodejs.org/api/n-api.html#napi_valuetype)
pub enum ValueType {
    Undefined = 0,
    Null = 1,
    Boolean = 2,
    Number = 3,
    String = 4,
    Symbol = 5,
    Object = 6,
    Function = 7,
    External = 8,
    BigInt = 9,
}

#[allow(dead_code)]
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_typedarray_type`](https://nodejs.org/api/n-api.html#napi_typedarray_type)
pub enum TypedArrayType {
    I8 = 0,
    U8 = 1,
    U8Clamped = 2,
    I16 = 3,
    U16 = 4,
    I32 = 5,
    U32 = 6,
    F32 = 7,
    F64 = 8,
    I64 = 9,
    U64 = 10,
}

#[allow(dead_code)]
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(docsrs, doc(cfg(feature = "napi-6")))]
#[cfg(feature = "napi-6")]
/// [`napi_key_collection_mode`](https://nodejs.org/api/n-api.html#napi_key_collection_mode)
pub enum KeyCollectionMode {
    IncludePrototypes = 0,
    OwnOnly = 1,
}

#[allow(dead_code)]
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(docsrs, doc(cfg(feature = "napi-6")))]
#[cfg(feature = "napi-6")]
/// [`napi_key_conversion`](https://nodejs.org/api/n-api.html#napi_key_conversion)
pub enum KeyConversion {
    KeepNumbers = 0,
    NumbersToStrings = 1,
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-4")))]
#[cfg(feature = "napi-4")]
#[allow(dead_code)]
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
/// [`napi_threadsafe_function_call_mode`](https://nodejs.org/api/n-api.html#napi_threadsafe_function_call_mode)
pub enum ThreadsafeFunctionCallMode {
    NonBlocking = 0,
    Blocking = 1,
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-4")))]
#[cfg(feature = "napi-4")]
#[allow(dead_code)]
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
/// [`napi_threadsafe_function_release_mode`](https://nodejs.org/api/n-api.html#napi_threadsafe_function_release_mode)
pub enum ThreadsafeFunctionReleaseMode {
    Release = 0,
    Abort = 1,
}

#[repr(transparent)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(docsrs, doc(cfg(feature = "napi-6")))]
#[cfg(feature = "napi-6")]
/// [`napi_key_filter`](https://nodejs.org/api/n-api.html#napi_key_filter)
pub struct KeyFilter(pub ::std::os::raw::c_uint);

#[allow(dead_code)]
#[cfg(feature = "napi-6")]
impl KeyFilter {
    pub const ALL_PROPERTIES: KeyFilter = KeyFilter(0);
    pub const WRITABLE: KeyFilter = KeyFilter(1);
    pub const CONFIGURABLE: KeyFilter = KeyFilter(4);
    pub const SKIP_STRINGS: KeyFilter = KeyFilter(8);
    pub const SKIP_SYMBOLS: KeyFilter = KeyFilter(16);
}

#[cfg(feature = "napi-6")]
impl std::ops::BitOr<KeyFilter> for KeyFilter {
    type Output = Self;
    #[inline]
    fn bitor(self, other: Self) -> Self {
        KeyFilter(self.0 | other.0)
    }
}

#[cfg(feature = "napi-6")]
impl std::ops::BitOrAssign for KeyFilter {
    #[inline]
    fn bitor_assign(&mut self, rhs: KeyFilter) {
        self.0 |= rhs.0;
    }
}

#[cfg(feature = "napi-6")]
impl std::ops::BitAnd<KeyFilter> for KeyFilter {
    type Output = Self;
    #[inline]
    fn bitand(self, other: Self) -> Self {
        KeyFilter(self.0 & other.0)
    }
}

#[cfg(feature = "napi-6")]
impl std::ops::BitAndAssign for KeyFilter {
    #[inline]
    fn bitand_assign(&mut self, rhs: KeyFilter) {
        self.0 &= rhs.0;
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct AsyncWork__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_async_work`](https://nodejs.org/api/n-api.html#napi_async_work)
pub type AsyncWork = *mut AsyncWork__;

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_async_execute_callback`](https://nodejs.org/api/n-api.html#napi_async_execute_callback)
pub type AsyncExecuteCallback = Option<unsafe extern "C" fn(env: Env, data: *mut c_void)>;

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_async_complete_callback`](https://nodejs.org/api/n-api.html#napi_async_complete_callback)
pub type AsyncCompleteCallback =
    Option<unsafe extern "C" fn(env: Env, status: Status, data: *mut c_void)>;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
#[doc(hidden)]
pub struct Deferred__ {
    _unused: [u8; 0],
}

#[cfg_attr(docsrs, doc(cfg(feature = "napi-1")))]
/// [`napi_deferred`](https://nodejs.org/api/n-api.html#napi_deferred)
pub type Deferred = *mut Deferred__;

#[cfg_attr(docsrs, doc(cfg(feature = "napi-8")))]
#[cfg(feature = "napi-8")]
#[repr(C)]
#[derive(Debug, Copy, Clone)]
/// [`napi_type_tag`](https://nodejs.org/api/n-api.html#napi_type_tag)
pub struct TypeTag {
    pub lower: u64,
    pub upper: u64,
}
