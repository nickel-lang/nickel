[
  # two arguments: bare enum tags
  fun 'Foo 'Bar => null,
  # one argument: a parenthesized enum variant pattern
  fun ('Foo 'Bar) => null,
  # three arguments, `or` being a regular identifier
  fun x or y => or,
  fun ('A x or 'B x) => x,
  fun { a, b | Number ? 1, c = { d } } [e, ..] f @ [g, ..rest] => null,
  fun 1 "str" null true -2.5 => null,
]
