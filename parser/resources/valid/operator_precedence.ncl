# Infix operator precedence, from tightest to loosest binding:
# application, unary minus, ++ @, * / %, + -, !, & |>, < <= > >=, == !=, &&, ||, ->
[
  -f x,
  - 1 + 2,
  a ++ b @ c * d,
  1 + 2 * 3 - 4 / 5 % 6,
  # `!` binds looser than `+`: this is `!(a + b)`
  !a + b,
  # ...but tighter than `&`: this is `(!a) & b`
  !a & b,
  x |> f & g,
  a < b == c <= d,
  a != b && c == d || e,
  1 - -1,
]
