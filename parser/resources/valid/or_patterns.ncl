match {
  'Foo or 'Bar => 1,
  # an enum variant pattern whose argument is the identifier `or`
  'Baz or => or,
  # an or-pattern whose first branch is an enum tag
  'Qux or x => x,
  ('A x) or ('B x) or 'C x => x,
  { field = 'A or 'B } => 2,
  [x, 'Y or 'Z] if x > 0 => 3,
  all @ { a, b ? 1, ..rest } => 4,
  _ => 5,
}
