# 3 · Classes, boxes and names

[Overview](00-typescript.md) · [Function signatures](01-signatures.md) · [Reference](05-conversion-reference.md)

## Summary

A JavaScript object with the right fields can serve as a
[`SearchHit`](02-json.md) because the addon reads the serialized data. A
Neon class instance carries a Rust value. When a method runs, Neon
must be able to retrieve that value from the object.

We propose to express this requirement in TypeScript by giving every
Neon class a private member. We also make the receiver of each method
explicit and give each class the same constructor visibility it has in
JavaScript.

## A method that needs two instances

Consider a geometry addon that exports a `Point` class. The operation
we're interested in is `point.distance(other)`. The Rust implementation
needs the coordinates of both points.

```rust
#[derive(Clone)]
pub struct Point { x: f64, y: f64 }

#[neon::export(class)]
impl Point {
    #[neon(name = "maxCoordinate")]
    const MAX_COORD: f64 = 1000.0;

    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(&self, other: &Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
    }

    #[neon(task)]
    pub fn distance_from_origin(self) -> f64 {
        self.x.hypot(self.y)
    }
}
```

The two Rust parameters of `distance` correspond to the two objects
in the JavaScript call. Neon borrows a Rust `Point` from the receiver
`point` and another from the argument `other`. For example,
`new Point(3, 4).distance(new Point(0, 0))` returns `5`.

### Why Neon classes have a private `__neon_tag`

Suppose a program imports `Point` from the addon and passes an object
with the same three public methods in place of `other`.

```js
const point = new Point(3, 4);
const imitation = {
  distance() { return 0; },
  translate() {},
  async distanceFromOrigin() { return 0; }
};

point.distance(imitation);
```

The call throws `class instance expected`. The implementation tries to
borrow a Rust `Point` from `imitation`. It never calls any of
`imitation`'s methods.

By default TypeScript compares instance types **structurally**. If the
declaration of `Point` listed only its public members, the compiler
would accept `imitation`. It could even accept an instance of another
Neon class whose public methods happened to match.

Neon includes an extra member in the declaration to make TypeScript
check where the instance type came from. This technique is called
**branding**. The extra member is the first line inside the class.

```typescript
declare const __neon_tag: unique symbol;

export declare class Point {
  private readonly [__neon_tag]: unknown;
  constructor(x: number, y: number);
  static readonly maxCoordinate: number;
  distance(this: Point, other: Point): number;
  translate(this: Point, dx: number, dy: number): void;
  distanceFromOrigin(this: Point): Promise<number>;
}
```

There are two things to observe about `private readonly [__neon_tag]: unknown`.

First, TypeScript requires a private member in two compatible instance
types to come from the *same class declaration*. The object literal
has no such member. TypeScript reports TS2345 because `imitation` lacks
`[__neon_tag]`. A second Neon class has its own private member, so it
also fails the check. This is the sense in which the class type is
**nominal**.

Second, `__neon_tag` is a local `unique symbol`. It provides a property
key that can't collide with a method name chosen by the addon. Every
class in the file can share this key because the private member's
origin is what distinguishes the classes.

The member exists only in the declaration file. `unknown` gives it a
type without exposing the Rust state. Neon doesn't install a property
on the object, and the module doesn't export the symbol. At runtime
the native check still decides whether the object is usable.

A parameter that accepts a `Point` and a function that produces a
`Point` both refer to this same class declaration. This remains true
when the function is defined in another Rust module.

## Why the receiver appears in the declaration

The two arguments to the Rust `distance` method are `&self` and `other`.
The JavaScript call `point.distance(origin)` supplies both values even
though only `origin` appears inside the parentheses.

The distinction becomes visible when the program takes the method off
the object. The following calls preserve the receiver.

```typescript
const origin = new Point(0, 0);
const point = new Point(3, 4);
const distance = point.distance;

distance.call(point, origin);
const fromPoint = distance.bind(point);
fromPoint(origin);
```

Calling `distance(origin)` directly would fail. A JavaScript method can
sometimes work without its receiver if its body never uses `this`. A
Neon instance method always unwraps the receiver before calling Rust.
The non-positional parameter `this: Point` makes that requirement visible
to TypeScript without changing ordinary call syntax. The runtime requires
a `Point` even when the method is accessed through a subclass, so the
declaration names the class directly. Constructors and static properties
have no receiver parameter.

Free functions can also extract a receiver. For example, a function that
appends text to a string held in a Rust box might be declared
`concat(this: BoxedString, rhs: string): string`. The call
`addon.concat.call(box, "!")` supplies that box. In `addon.concat("!")`
the module object itself would become the receiver. This conversion is
bare even for a `json` export.

The [receiver conversion rules](05-conversion-reference.md#what-node-passes-to-a-native-function)
describe a further issue for free functions. Node boxes primitive
receivers before the native callback runs.

## Construction is a separate question

The brand prevents an object literal from passing for an instance. It
doesn't say whether JavaScript can create an instance with `new`.

`Point` has a public constructor because `fn new` appears inside the
annotated block. The arguments to that function have to be extractable
from JavaScript. A public constructor with no arguments can be expressed
as `pub fn new() -> Self { Self::default() }`.

Now consider a searcher tied to an existing index. Rust might create one
only as the result of `index.searcher()`. JavaScript can receive a
`Searcher` and check `instanceof Searcher`, but `new Searcher()` would
bypass the index that makes it valid.

For this case the annotated block has no `new`. The generated declaration
includes `private constructor();`. TypeScript rejects `new Searcher()`
with TS2673 and a JavaScript attempt throws a `TypeError`.

Rust can still use a struct literal or a constructor in an ordinary `impl`.
Such a function can take Rust-only values and receives the normal Rust
lints. When Rust returns an existing value, Neon wraps it using a separate
internal constructor. It doesn't run public initialization a second time.

### Compatibility

In `1.2.0-alpha.0` a missing `new`
caused Neon to generate a public constructor calling `Default::default()`.
The same Rust code can still compile but now throws on JavaScript
construction. Preserving the previous behavior requires an explicit
public default constructor. The earlier declaration-only controls
`ts_no_constructor` and `ts_skip` on `new` are compile errors. They could
hide a constructor that JavaScript was still free to call.

## How boxes use the same symbol

A box lets JavaScript keep a Rust value and pass it back without exposing
its contents. Two boxes are interchangeable precisely when the native
conversion can extract the same Rust payload from both.

Unlike a class, a box is declared as an interface. There's no private
class member whose origin TypeScript could check. Instead Neon gives the
property a different *string literal type* for each kind of payload.
The key is the same unexported symbol used by the classes.

```typescript
declare const __neon_tag: unique symbol;
export interface BoxedArcDatabase { readonly [__neon_tag]: 'Arc<Database>' }
```

For example, a direct `Arc<Database>` conversion stores the pointer itself.
So does `Boxed<Arc<Database>>`. A `Boxed<Database>` stores the database
directly. Those choices determine which declarations are shared.

| Rust conversion | Stored in JavaScript | Declaration |
|---|---|---|
| `Boxed<Database>` | `JsBox<Database>` | `BoxedDatabase` |
| `Arc<Database>` | `JsBox<Arc<Database>>` | `BoxedArcDatabase` |
| `Boxed<Arc<Database>>` | `JsBox<Arc<Database>>` | `BoxedArcDatabase` |

`Rc<T>` likewise stores the pointer itself. A returned `RefCell<T>` and borrows via `&RefCell<T>`,
`Ref<T>` or `RefMut<T>` all use `JsBox<RefCell<T>>`. The payload needs
no TypeScript implementation of its own.

For a box holding a Rust value of type `P`, the displayed brand is `std::any::type_name::<P>()` stripped of module paths.
The interface name is `Boxed` followed by a sanitized identifier derived from
that string. Rust doesn't guarantee a unique or stable `type_name`.
Neon also records the actual payload `TypeId`,
matching the runtime downcast. Two distinct payloads such as `a::Database`
and `b::Database` that would share a brand cause a generation error.

## How a class name becomes a module export

A class can have a local name that other declarations use and a different
name by which callers import it. It can even have no export at all.
This follows the runtime distinction introduced by
[#1117](https://github.com/neon-bindings/neon/pull/1117).

| Rust | Meaning |
|---|---|
| `#[neon::export(class)]` on `Point` | Declare and export `Point`. |
| `#[neon::export(class, name = "X")]` or `#[neon::export(class(name = "X"))]` | Name the class and its export `X`. |
| `#[neon::export(class(name = "X"), name = "Y")]` | Declare `X` locally and write `export { X as Y };`. Consumers import `Y`. |
| `#[neon::class]` | Declare the class locally so other signatures can name it. There is no generated export. |

In the last case the addon might export the class manually with
`cx.export_value`. The macro has no way to know whether that happens or
which binding the author chooses. A local `declare class Point` still lets
a function declare that it returns `Point`. The caller can use that result
without being able to import the constructor.

The output is a flat module for the raw CommonJS addon. It uses named
`export declare` statements for runtime values and `export type` or
`export interface` for collected types. A `declare module "…"` wrapper
depends on how a particular package loads the binary and belongs to that
package's build.

The file always ends with `export {};`. Without an explicit export
statement, ambient declarations could make local classes, helper bindings
and even the brand symbol available for import.

The `Point` example also illustrates some of the rules shared with
functions. Associated constants become `static readonly` properties.
Parameters marked `#[neon(context)]` or `#[neon(this)]` add no positional
arguments. Methods marked `#[neon(json)]` use JSON for ordinary value
parameters and successful results. Borrowed class arguments and the
receiver remain bare. A fallible constructor returning `Result<Self, E>`
throws on failure. Tasks and async methods return promises.

## Overrides and omissions

An **override** is a TypeScript type written by the addon author in an
attribute. It replaces an inferred type at one position in the generated
file. A separate attribute, `ts_skip`, omits a declaration. The macros
accept these attributes even when generation is disabled. None changes
how the native call runs.

| Intent | Syntax |
|---|---|
| Omit a function or exported class | `#[neon::export(ts_skip)]` or `#[neon::export(class, ts_skip)]` |
| Omit a local class, method or static property | `#[neon::class(ts_skip)]` on the class, `#[neon(ts_skip)]` on the member |
| Specify a whole return type | `#[neon::export(ts_returns = "Promise<bigint>")]` or `#[neon(ts_returns = "…")]` on a method |
| Specify a parameter type | `#[neon(ts_type = "…")]` on the parameter, including a constructor parameter |

A return override supplies the whole expression, including `Promise` for
an asynchronous operation. Even an explicit `"undefined"` bypasses the
usual normalization to `void`. A parameter override still goes through
the [optional parameter rule](01-signatures.md#positional-arguments).

A deliberate `ts_returns = "unknown"` looks the same in the file as a
missing description, but the source distinguishes the two. The author
is responsible for the validity of an override. Neon can't collect
declarations for names mentioned only in a string.

Skipping a class makes references to it `unknown`. The only class-level
TypeScript option accepted on a bare `#[neon::class]` is `ts_skip`.
Constructor visibility follows the construction rule above.

## Which names are legal?

A function, class or property has to appear under its runtime name,
including changes made with `name = "…"`. A JSON data type has no
runtime binding of its own, so a provider can rename it independently
with an attribute such as `#[ts(rename = "…")]`.

| Situation | What Neon does |
|---|---|
| Rust raw identifier | Drops `r#` for defaults. For example, `fn r#match` exports `match`. A reserved parameter gets a trailing underscore, as in `r#in` → `in_`. Generated parameter names are disambiguated. |
| Function or constant exported as a reserved word, `eval` or `arguments` | Uses a legal local binding and re-exports it, e.g. `export { __neon_export_delete as delete };`. |
| Class named like a predefined type or protected global, e.g. `number`, `Date` or `Promise` | Uses an internal name throughout and re-exports it, e.g. `export { __neon_class_Date as Date };`. |
| Member name such as `"two words"` | Quotes the property. Escapes quotes, backslashes, controls and line separators. `\uXXXX` avoids forbidden strict-mode octal escapes. |
| Export key that isn't an identifier | Omits the binding with a comment. String export names would require TypeScript 5.6. |

Some names are rejected at compile time. A class name must be a valid
strict-mode binding, ruling out `eval` and `arguments`. An export named
`__proto__` can change the exports object's prototype. Methods can't be
named `constructor` or `__proto__`.
A static `prototype` can't replace the class prototype. A static `constructor`
can't be declared in TypeScript (TS18006). Static `name` and `length` are
allowed and replace the function's own properties.

### A local type hides a global

A JSON type named `Date` can obscure the built-in `Date` everywhere in the
file. Neon starts its own references with `globalThis.` and shortens each
when no local type shadows it. It can't infer what an unqualified `Record`
in a provider's output or a `ts_type`, `ts_returns` or `#[ts(type = "…")]`
override was meant to denote. An explicit `globalThis.Record<string, unknown>`
or a different JSON type name resolves the ambiguity. Provider-generated
`Array<T>` is vulnerable to the same issue if the file declares `Array`.

### Two declarations claim one name

Generation checks both the **exports** (what callers import) and the
**locals** (including helper bindings and `__neon_tag`). A type alias or
interface occupies the type space, a function or constant the value space,
and a class both. A `type Config` and a `function Config` can coexist.
Two incompatible types or two values can't. Identical collected declarations
are shared. Distinct box owners are checked even when their text matches.

Duplicate functions can't serve as overloads because one replaces the other at runtime
([#1152](https://github.com/neon-bindings/neon/issues/1152)).
A class and a conflicting data type can also make a file invalid (TS2300).
The Rust function `neon::typescript::generate()` reports all collisions
in a `GenerateError`. Reading `addon[Symbol.for("neon:types")]` throws
the report. The diagnostic identifies the runtime binding, class name
or provider type name that needs to change. All references to the conflicting name
must agree before Neon can emit the file.

[Next · Implementation →](04-generation.md)
