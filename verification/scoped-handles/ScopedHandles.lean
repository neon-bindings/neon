import Lean

namespace Neon

/-- Opaque locals with the same object identity may have different issuing scopes. -/
structure Local where
  owner : Nat
  object : Nat
  deriving DecidableEq, Repr

/-- The handle operations that preserve an existing local can copy it or
shorten its lifetime. A host call can also issue a new local at the top. -/
inductive HandleExpr : List Nat → Type where
  | issue (object : Nat) : HandleExpr (s :: ancestors)
  | copy : HandleExpr scopes → HandleExpr scopes
  | cast : HandleExpr scopes → HandleExpr scopes
  | weaken : HandleExpr scopes → HandleExpr (s :: scopes)
  | promote (child : Nat) : HandleExpr (child :: s :: ancestors) → HandleExpr (s :: ancestors)

def HandleExpr.local : HandleExpr scopes → Local
  | @HandleExpr.issue s _ obj => ⟨s, obj⟩
  | .copy h | .cast h | .weaken h => h.local
  | @HandleExpr.promote s _ _ h => ⟨s, h.local.object⟩

theorem handle_live (h : HandleExpr scopes) : h.local.owner ∈ scopes := by
  induction h with
  | issue | promote => exact List.Mem.head _
  | copy _ ih | cast _ ih => exact ih
  | weaken _ ih => exact List.Mem.tail _ ih

theorem parent_slot_excludes_child (h : HandleExpr scopes) (fresh : child ∉ scopes) :
    h.local.owner ≠ child := fun eq => fresh (eq ▸ handle_live h)

def AllLive (scopes : List Nat) (locals : List Local) : Prop :=
  ∀ h ∈ locals, h.owner ∈ scopes

/-- Flatten the safe handles in an ordinary Rust result, or in a captured
slot with the same lifetime. Other data, including a durable Root, contributes
no scoped locals. The result type T is fixed outside the callback binder. -/
theorem contents_live (hs : List (HandleExpr scopes)) : AllLive scopes (hs.map HandleExpr.local) := by
  intro l hl
  obtain ⟨h, _, rfl⟩ := List.mem_map.mp hl
  exact handle_live h

inductive Kind | plain | escapable deriving DecidableEq
inductive Tail | forward | rebuild | close (next : Tail) | escape (next : Tail)
structure Driver where
  kind : Kind
  tail : Tail

def execute : Driver := ⟨.plain, .close .forward⟩
def compute : Driver := ⟨.escapable, .escape (.close .rebuild)⟩

inductive Callback | ok | threw | panicked deriving DecidableEq
structure Input where
  parent : Nat
  ancestors : List Nat
  child : Nat
  fresh : child ∉ parent :: ancestors
  plainResult : List (HandleExpr (parent :: ancestors))
  selected : HandleExpr (child :: parent :: ancestors)
  /-- Object identities of any secondary locals issued during reconstruction. -/
  auxiliaries : List Nat
  opened : Bool
  callback : Callback
  escapeOK : Bool
  rebuildOK : Bool

inductive Exit | returned (locals : List Local) | threw | unwound | invalid
  deriving DecidableEq
structure Outcome where
  exit : Exit
  closes : Nat
  deriving DecidableEq

/-- A guard is acquired only on successful open. Moving/dropping it closes
once. Rust drops a still-owned guard on ordinary return, '?' and unwind. -/
inductive Guard | held | dropped deriving DecidableEq

def finish (g : Guard) (result : Exit) : Outcome :=
  ⟨result, if g == .held then 1 else 0⟩

def pack (current : Nat) (primary : Local) (extra : List Nat) :=
  primary :: extra.map (fun obj => Local.mk current obj)

def evalTail (i : Input) (kind : Kind) : Tail → Guard → Option Local → Outcome
  | .close rest, .held, promoted =>
    let out := evalTail i kind rest .dropped promoted
    { out with closes := out.closes + 1 }
  | .escape rest, .held, none =>
    if kind != .escapable || !(decide (i.selected.local.owner ∈ i.child :: i.parent :: i.ancestors)) then ⟨.invalid, 0⟩
    else if i.escapeOK then evalTail i kind rest .held (some ⟨i.parent, i.selected.local.object⟩)
    else finish .held .unwound
  | .forward, guard, _ =>
    if kind == .plain then finish guard (.returned (i.plainResult.map HandleExpr.local)) else ⟨.invalid, 0⟩
  | .rebuild, guard, some primary =>
    if i.rebuildOK then
      let current := if guard == .held then i.child else i.parent
      finish guard (.returned (pack current primary i.auxiliaries))
    else finish guard .unwound
  | _, _, _ => ⟨.invalid, 0⟩

def run (d : Driver) (i : Input) : Outcome :=
  if !i.opened then ⟨.unwound, 0⟩
  else match i.callback with
    | .panicked => finish .held .unwound
    | .threw =>
      if d.kind == .escapable then finish .held .threw
      else evalTail i d.kind d.tail .held none
    | .ok => evalTail i d.kind d.tail .held none

def successfulParent (i : Input) :=
  pack i.parent ⟨i.parent, i.selected.local.object⟩ i.auxiliaries

/-- Exact outcomes rule out a vacuous proof by always reporting failure. A
plain callback's Rust return type T may itself contain Err(Throw). -/
theorem execute_outcome (i : Input) :
    run execute i =
      if !i.opened then ⟨.unwound, 0⟩
      else if i.callback == .panicked then ⟨.unwound, 1⟩
      else ⟨.returned (i.plainResult.map HandleExpr.local), 1⟩ := by
  cases h : i.callback <;> simp_all [run, execute, evalTail, finish]

theorem compute_outcome (i : Input) :
    run compute i =
      if !i.opened then ⟨.unwound, 0⟩
      else if i.callback == .panicked then ⟨.unwound, 1⟩
      else if i.callback == .threw then ⟨.threw, 1⟩
      else if i.escapeOK && i.rebuildOK then ⟨.returned (successfulParent i), 1⟩
      else ⟨.unwound, 1⟩ := by
  have hv := handle_live i.selected
  cases hc : i.callback <;> cases he : i.escapeOK <;> cases hr : i.rebuildOK <;>
    simp_all [run, compute, evalTail, finish, successfulParent]

def Satisfies (P : List Local → Prop) : Exit → Prop
  | .returned hs => P hs
  | .threw | .unwound => True
  | .invalid => False

theorem execute_scoped_safe (i : Input) :
    Satisfies (AllLive (i.parent :: i.ancestors)) (run execute i).exit := by
  rw [execute_outcome]
  repeat' split
  all_goals first | exact True.intro | exact contents_live i.plainResult

theorem compute_scoped_safe (i : Input) :
    Satisfies (AllLive (i.parent :: i.ancestors)) (run compute i).exit := by
  rw [compute_outcome]
  repeat' split
  all_goals simp [Satisfies, AllLive, successfulParent, pack]

/-- The previous ordering can return a live object with an expired secondary
local. This is a statement about the model; it never uses an expired C handle. -/
theorem premature_rebuild (i : Input) (aux : Nat) (more : List Nat)
    (ha : i.auxiliaries = aux :: more) (ho : i.opened = true)
    (hc : i.callback = .ok) (he : i.escapeOK = true) (hr : i.rebuildOK = true) :
    ¬ Satisfies (AllLive (i.parent :: i.ancestors))
        (run ⟨.escapable, .escape .rebuild⟩ i).exit := by
  have hv := handle_live i.selected
  have fresh := i.fresh
  simp only [List.mem_cons] at fresh
  simp [run, evalTail, finish, pack, Satisfies, AllLive, hv, ho, hc, he, hr, ha, fresh]

/- Each instruction carries the same operand names as the corresponding Rust
statement. Compare the entire signatures and bodies, including '?' and the
value passed to escape/reconstruction. This check rejects unknown statements.
The interpretation of each primitive is the refinement boundary. -/

private def Tail.rust : Tail → List String
  | .forward => ["result"]
  | .rebuild => ["Ok(Handle::new_internal(unsafe { V::from_local(env, local) }))"]
  | .close next => "drop(scope);" :: next.rust
  | .escape next => "let local = unsafe { scope.escape(result.to_local()) };" :: next.rust

private def Driver.rust (d : Driver) : List String :=
  let (signature, guard, call) := match d.kind with
    | .plain =>
      (["fn execute_scoped<T, F>(&mut self, f: F) -> T", "where",
        "F: for<'b> FnOnce(ScopedCx<'a, 'b>) -> T,"], "HandleScope",
       "let result = f(unsafe { ScopedCx::new(env, &scope) });")
    | .escapable =>
      (["fn compute_scoped<V, F>(&mut self, f: F) -> JsResult<'a, V>", "where", "V: Value,",
        "F: for<'b> FnOnce(ScopedCx<'a, 'b>) -> JsResult<'b, V>,"], "EscapableHandleScope",
       "let result = f(unsafe { ScopedCx::new(env, &scope) })?;")
  signature ++ ["{", "let env = self.env();",
    "let scope = unsafe { " ++ guard ++ "::new(env.to_raw()) };", call] ++ d.tail.rust

private def matchesRust (source name : String) (driver : Driver) : Bool := Id.run do
  let [_, rest] := source.splitOn ("\n    fn " ++ name ++ "<") | return false
  let body :: _ :: _ := rest.splitOn "\n    }\n" | return false
  let lines := (("fn " ++ name ++ "<" ++ body).splitOn "\n").map (·.trimAscii.toString)
  return (lines.filter fun l => !l.isEmpty && !l.startsWith "//") == driver.rust

private def contextSource := include_str "../../crates/neon/src/context/mod.rs"

#guard matchesRust contextSource "execute_scoped" execute
#guard matchesRust contextSource "compute_scoped" compute

end Neon
