# test.type = 'pass'

# Dedicated test for enums, since they are special-cased for
# performance reasons, using a hashmap.

[
  'Foo |> match {
    'Foo => true,
    'Foo => false,
  },
  'Foo |> match {
    'Bar => false,
    'Foo => true,
    'Bar => false,
    'Foo => false,
    _ => false,
    'Foo => false,
  },
]
|> std.test.assert_all
