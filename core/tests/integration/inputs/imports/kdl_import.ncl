# test.type = 'pass'
let document = import "imported/document.kdl" in
let expected = [
  {
    name = "node",
    arguments = [{ value = 1 }, { value = "three" }],
    properties = {},
    children = [
      {
        type = "typed",
        name = "child",
        arguments = [
          { value = 1.5 },
          { value = null },
          { value = true },
          { value = 'MinusInfinity },
          { value = 'NotANumber },
          { type = "u8", value = 255 },
        ],
        # Of several properties with the same name, the rightmost wins.
        properties = { key.value = 2, other = { type = "i32", value = -3 } },
        children = [],
      }
    ],
  }
]
in
[
  document == expected,
  # Import produces the normal form of the `std.kdl.Document` contract.
  (document | std.kdl.Document) == document,
  std.deserialize 'Kdl (std.serialize 'Kdl document) == document,
]
|> std.test.assert_all
