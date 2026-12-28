# test.type = 'pass'
# eval = 'typecheck'
[
  # Regression test for https://github.com/nickel-lang/nickel/issues/2023
  (
    let x = "hi" in
    let a = {
      y = x,
      x = 1 + y,
    }
    in 1
  ) : _,

  # The outer variable is used deeper in the field
  (let x = "foo" in { y = std.function.id x, z = y + 1, x = 1 }) : _,

  # The order of the fields doesn't matter
  (let x = "hi" in { x = 1, y = x, z = y + 1 }) : _,
  (let x = "hi" in { z = y + 1, y = x, x = 1 }) : _,

  # The annotation of an included field shadows the outer type
  (let x = "hi" in { include x | Number, y = x, z = y + 1 }) : _,

  # Fields can refer to each other when the record is checked against a dictionary type
  { x = 1, y = x + 1 } : { _ : Number },
  (let x = 1 in { include x, y = x + 1 }) : { _ : Number },

  # The same with an outer variable that has the name of a field
  (
    let x = "hi" in
    {
      x = 1,
      y = x + 1,
    }
  ) : { _ : Number },

  # Unshadowed polymorphic outer variables stay polymorphic
  (
    let id : forall a. a -> a = fun x => x in
    {
      f = id,
      a = f 1,
      b = f "hi",
    }
  ) : _,

  # Record-to-dict subtyping with an unshadowed outer variable
  (
    let r = { a = 1 } in
    { y = r }
  ) : { y : { _ : Number } },
]
