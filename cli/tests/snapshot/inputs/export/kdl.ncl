# capture = 'stdout'
# command = ['export']
# extra_args = ['--format', 'kdl']
[
  {
    name = "package",
    children = [
      { name = "name", arguments = ["my-pkg"] },
      { name = "version", arguments = ["1.2.3"] },
      { name = "workspace", children = [] },
      {
        name = "dependencies",
        properties = { platform = "windows" },
        children = [
          {
            name = "winapi",
            arguments = ["1.0.0"],
            properties = { path = "./crates/my-winapi-fork" },
          },
        ],
      },
    ],
  },
  {
    type = "author",
    name = "contributor",
    arguments = [
      "node with spaces",
      42,
      1.5,
      null,
      true,
      'PlusInfinity,
      'MinusInfinity,
      'NotANumber,
      { type = "u8", value = 255 },
    ],
  },
]
| std.kdl.Document
