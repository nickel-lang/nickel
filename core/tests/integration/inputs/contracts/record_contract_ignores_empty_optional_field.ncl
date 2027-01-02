# test.type = 'pass'

# An optional field without a definition isn't an extra field (see #2803).
[
  ({ a = 1 } | { a, b | optional } | { a }) == { a = 1 },
  ({ a = 1 } | { a } | { a, b | optional }) == { a = 1 },
  ({ a.b = 1 } | { a | { b, c | optional } } | { a | { b } }) == { a.b = 1 },
]
|> std.test.assert_all
